//! Apple token authentication and APNs transport for a fixed Bluefin topic.
use std::{fs::File, io::Read, sync::Mutex, time::Duration};

use aws_lc_rs::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair},
};
use base64_022::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use reqwest::{StatusCode, header};
use serde_json::{Value, json};

use super::{ActivitySnapshot, Game, RETAIN_FINAL_SECONDS};
use uuid::Uuid;

const TOPIC: &str = "org.glopyglerky.bluefin.push-type.liveactivity";
const KEY_LIMIT: u64 = 4096;
const MAX_PAYLOAD_BYTES: usize = 4_096;
const JWT_SECONDS: u64 = 45 * 60;

pub(super) enum Outcome {
    Keep,
    InvalidToken,
    Complete,
}

struct SigningKey {
    team: String,
    key_id: String,
    key: EcdsaKeyPair,
}

impl SigningKey {
    fn parse(team: String, key_id: String, pem: &str) -> Option<Self> {
        fn identifier(value: &str) -> bool {
            value.len() == 10
                && value
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
        }
        if !identifier(&team) || !identifier(&key_id) {
            return None;
        }
        let base64: String = pem
            .trim()
            .strip_prefix("-----BEGIN PRIVATE KEY-----")?
            .strip_suffix("-----END PRIVATE KEY-----")?
            .chars()
            .filter(|value| !value.is_ascii_whitespace())
            .collect();
        let der = STANDARD.decode(base64).ok()?;
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der).ok()?;
        Some(Self { team, key_id, key })
    }

    fn sign(&self, now: u64) -> Option<header::HeaderValue> {
        let header =
            URL_SAFE_NO_PAD.encode(json!({"alg": "ES256", "kid": self.key_id}).to_string());
        let claims = URL_SAFE_NO_PAD.encode(json!({"iss": self.team, "iat": now}).to_string());
        let signed = format!("{header}.{claims}");
        let signature = self
            .key
            .sign(&SystemRandom::new(), signed.as_bytes())
            .ok()?;
        let mut value = header::HeaderValue::from_str(&format!(
            "bearer {signed}.{}",
            URL_SAFE_NO_PAD.encode(signature.as_ref())
        ))
        .ok()?;
        value.set_sensitive(true);
        Some(value)
    }
}

pub(super) struct Sender {
    origin: &'static str,
    signing: SigningKey,
    jwt: Mutex<Option<(u64, header::HeaderValue)>>,
    client: reqwest::Client,
}

impl Sender {
    pub(super) fn configured() -> Option<Self> {
        // The public score transport is separate from permission to poll and
        // redistribute the provider's feed. The operator must hold both.
        if std::env::var("BLUEFIN_SPORTS_ACTIVITY_ESPN_AUTHORIZED").as_deref() != Ok("1") {
            return None;
        }
        let origin = match std::env::var("BLUEFIN_SPORTS_ACTIVITY_APNS_ENV")
            .ok()?
            .as_str()
        {
            "sandbox" => "https://api.sandbox.push.apple.com",
            "production" => "https://api.push.apple.com",
            _ => return None,
        };
        let mut pem = String::new();
        File::open(std::env::var("BLUEFIN_SPORTS_ACTIVITY_APNS_KEY_FILE").ok()?)
            .ok()?
            .take(KEY_LIMIT + 1)
            .read_to_string(&mut pem)
            .ok()?;
        if pem.len() as u64 > KEY_LIMIT {
            return None;
        }
        let signing = SigningKey::parse(
            std::env::var("BLUEFIN_SPORTS_ACTIVITY_APNS_TEAM_ID").ok()?,
            std::env::var("BLUEFIN_SPORTS_ACTIVITY_APNS_KEY_ID").ok()?,
            &pem,
        )?;
        let client = reqwest::Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .http2_prior_knowledge()
            .timeout(Duration::from_secs(5))
            .build()
            .ok()?;
        Some(Self {
            signing,
            client,
            origin,
            jwt: Mutex::new(None),
        })
    }

    fn jwt(&self, now: u64) -> Option<header::HeaderValue> {
        let mut jwt = self.jwt.lock().ok()?;
        if let Some((issued, value)) = &*jwt
            && now.saturating_sub(*issued) < JWT_SECONDS
        {
            return Some(value.clone());
        }
        let value = self.signing.sign(now)?;
        *jwt = Some((now, value.clone()));
        Some(value)
    }

    pub(super) async fn send_payload(
        &self,
        token: &str,
        payload: Value,
        finished: bool,
        now: u64,
        expires: u64,
    ) -> Outcome {
        let Some(body) = payload_body(&payload) else {
            return Outcome::Keep;
        };
        let Some(authorization) = self.jwt(now) else {
            return Outcome::Keep;
        };
        // Never log or return the response/error. The APNs device path itself
        // contains a private token, including on transport failures.
        let result = self
            .client
            .post(format!("{}/3/device/{token}", self.origin))
            .header(header::AUTHORIZATION, authorization)
            .header("apns-push-type", "liveactivity")
            .header("apns-topic", TOPIC)
            .header(
                "apns-priority",
                if payload["aps"]["event"] == "start" {
                    "10"
                } else {
                    "5"
                },
            )
            .header("apns-expiration", expires.min(now + 60).to_string())
            .header(header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await;
        let Ok(mut response) = result else {
            return Outcome::Keep;
        };
        if response.status() == StatusCode::GONE {
            return Outcome::InvalidToken;
        }
        if finished && response.status().is_success() {
            return Outcome::Complete;
        }
        if response.status() == StatusCode::BAD_REQUEST
            && response
                .content_length()
                .is_none_or(|length| length <= 1024)
        {
            let mut body = Vec::new();
            while let Ok(Some(bytes)) = response.chunk().await {
                if body.len() + bytes.len() > 1024 {
                    return Outcome::Keep;
                }
                body.extend_from_slice(&bytes);
            }
            if let Ok(message) = serde_json::from_slice::<Value>(&body)
                && matches!(
                    message["reason"].as_str(),
                    Some("BadDeviceToken" | "DeviceTokenNotForTopic")
                )
            {
                return Outcome::InvalidToken;
            }
        }
        Outcome::Keep
    }
}

fn payload_body(payload: &Value) -> Option<Vec<u8>> {
    let body = serde_json::to_vec(payload).ok()?;
    (body.len() <= MAX_PAYLOAD_BYTES).then_some(body)
}

#[cfg(test)]
pub(super) fn test_sender() -> Sender {
    let der = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
        .unwrap();
    Sender {
        origin: "https://api.sandbox.push.apple.com",
        signing: SigningKey {
            team: "12345ABCDE".into(),
            key_id: "ABCDE12345".into(),
            key: EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, der.as_ref()).unwrap(),
        },
        jwt: Mutex::new(None),
        client: reqwest::Client::new(),
    }
}

pub(super) fn payload(score: &ActivitySnapshot, now: u64) -> Value {
    activity_payload(score, score.observed_at, score.finished, now)
}

pub(super) fn activity_payload(
    score: &impl serde::Serialize,
    observed_at: u64,
    finished: bool,
    now: u64,
) -> Value {
    let refresh_by = observed_at + RETAIN_FINAL_SECONDS;
    let mut aps = json!({
        "timestamp": now,
        "event": if finished { "end" } else { "update" },
        "content-state": score,
        "stale-date": refresh_by
    });
    if finished {
        aps["dismissal-date"] = json!(refresh_by);
    }
    json!({"aps": aps})
}

pub(super) fn contest_start_payload(
    contest: &super::typed::ContestAddress,
    scope: Uuid,
    targets: &[bluefin_catalog::sports::discovery::FollowTarget],
    snapshot: &super::typed::Content,
    now: u64,
) -> Value {
    json!({"aps": {
        "timestamp": now, "event": "start",
        "stale-date": snapshot.observed_at + RETAIN_FINAL_SECONDS,
        "input-push-token": 1, "attributes-type": "BluefinScoreActivity",
        "attributes": {"followed": {"scope": scope, "contest": contest, "targets": targets}},
        "content-state": snapshot,
        "alert": {"title": "Followed event is live", "body": snapshot.title()}
    }})
}

pub(super) fn start_payload(
    game: &Game,
    scope: Uuid,
    snapshot: &ActivitySnapshot,
    now: u64,
) -> Value {
    json!({"aps": {
        "timestamp": now,
        "event": "start",
        "stale-date": snapshot.observed_at + RETAIN_FINAL_SECONDS,
        "input-push-token": 1,
        "attributes-type": "BluefinScoreActivity",
        "attributes": {"followed": {"scope": scope, "game": {
            "league": game.league, "id": game.id, "homeId": game.home_id, "awayId": game.away_id
        }}},
        "content-state": snapshot,
        "alert": {"title": "Followed game is live", "body": format!("{} at {}", snapshot.away, snapshot.home)}
    }})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apns_payload_body_has_a_separate_four_kib_limit() {
        let mut payload = json!({"aps": {"alert": ""}});
        let overhead = serde_json::to_vec(&payload).unwrap().len();
        payload["aps"]["alert"] = json!("a".repeat(4_096 - overhead));
        assert_eq!(payload_body(&payload).unwrap().len(), 4_096);
        payload["aps"]["alert"] = json!("a".repeat(4_097 - overhead));
        assert_eq!(serde_json::to_vec(&payload).unwrap().len(), 4_097);
        assert!(payload_body(&payload).is_none());
    }

    #[test]
    fn activity_payload_carries_exact_content_and_expiration() {
        let mut score = ActivitySnapshot {
            away: "BOS".into(),
            home: "MTL".into(),
            away_score: "1".into(),
            home_score: "2".into(),
            status: "3rd 04:12".into(),
            observed_at: 1000,
            football_position: Some(42),
            game_state: None,
            finished: false,
        };
        assert_eq!(
            payload(&score, 1001),
            json!({"aps": {
                "timestamp": 1001, "event": "update", "stale-date": 1090,
                "content-state": {"away":"BOS","home":"MTL","awayScore":"1","homeScore":"2",
                    "status":"3rd 04:12","observedAt":1000,"footballPosition":42,"final":false}
            }})
        );
        score.finished = true;
        let final_score = payload(&score, 1002);
        assert_eq!(final_score["aps"]["event"], "end");
        assert_eq!(final_score["aps"]["dismissal-date"], 1090);
    }

    #[test]
    fn followed_start_has_exact_activity_attributes_and_ios18_token_request() {
        let game = Game {
            league: "nfl".into(),
            id: "123".into(),
            home_id: "11".into(),
            away_id: "12".into(),
        };
        let scope = Uuid::new_v4();
        let snapshot = ActivitySnapshot {
            away: "AWY".into(),
            home: "HOM".into(),
            away_score: "3".into(),
            home_score: "7".into(),
            status: "1st 04:12".into(),
            observed_at: 1000,
            football_position: None,
            game_state: None,
            finished: false,
        };
        assert_eq!(
            start_payload(&game, scope, &snapshot, 1001),
            json!({"aps": {
                "timestamp":1001, "event":"start", "stale-date":1090, "input-push-token":1,
                "attributes-type":"BluefinScoreActivity",
                "attributes":{"followed":{"scope":scope, "game":{"league":"nfl","id":"123","homeId":"11","awayId":"12"}}},
                "content-state":{"away":"AWY","home":"HOM","awayScore":"3","homeScore":"7",
                                 "status":"1st 04:12","observedAt":1000,"final":false},
                "alert":{"title":"Followed game is live","body":"AWY at HOM"}
            }})
        );
    }

    #[test]
    fn jwt_uses_es256_p1363_signature_and_private_header() {
        let der =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
                .unwrap();
        let pem = format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----",
            STANDARD.encode(der.as_ref())
        );
        let config = SigningKey::parse("ABCDE12345".into(), "12345ABCDE".into(), &pem).unwrap();
        let value = config.sign(123_456).unwrap();
        assert!(value.is_sensitive());
        let parts: Vec<_> = value
            .to_str()
            .unwrap()
            .strip_prefix("bearer ")
            .unwrap()
            .split('.')
            .collect();
        let decode =
            |part| serde_json::from_slice::<Value>(&URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap();
        assert_eq!(decode(parts[0]), json!({"alg":"ES256","kid":"12345ABCDE"}));
        assert_eq!(decode(parts[1]), json!({"iss":"ABCDE12345","iat":123_456}));
        assert_eq!(URL_SAFE_NO_PAD.decode(parts[2]).unwrap().len(), 64);
    }
}
