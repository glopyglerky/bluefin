//! Opt-in score delivery and followed-game Live Activities on iOS.
mod apns;
mod followed;
mod typed;

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use aws_lc_rs::hmac;
use axum::{
    Router,
    body::to_bytes,
    extract::{Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use bluefin_catalog::sports::{EventDetail, Feed};
use futures_util::{StreamExt, stream};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;
use uuid::Uuid;

use super::bluefin_public_read::{PublicReads, credentials, resolved_peer};

const PATH: &str = "/Bluefin/Public/v1/sports-activity";
const LEASE_SECONDS: u64 = 2 * 60 * 60;
const MAX_LEASES: usize = 48;
const PEER_LEASES: usize = 4;
const MAX_GAMES: usize = 8;
const MAX_REVISION: u8 = 8;
const MAX_ACTIVITY_BODY: usize = 4_096;
const SECRET_PROOF: &[u8] = b"Bluefin score activity lease v1";
const UPDATE_SECONDS: u64 = 30;
const RETAIN_FINAL_SECONDS: u64 = 90;

#[derive(Clone, Deserialize, Eq, Hash, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Game {
    league: String,
    id: String,
    home_id: String,
    away_id: String,
}

impl Game {
    fn request(&self) -> Value {
        json!({
            "operation": "publicSportsEvent",
            "league": self.league,
            "event": {"league": self.league, "id": self.id, "name": self.id,
                      "homeId": self.home_id, "awayId": self.away_id}
        })
    }
}

#[derive(Clone, Deserialize, Eq, Hash, PartialEq)]
#[serde(untagged)]
enum ActivityGame {
    Legacy(Game),
    Contest(typed::Registration),
}

impl ActivityGame {
    fn valid(&self) -> bool {
        match self {
            Self::Legacy(game) => bluefin_catalog::sports::prepare(&game.request()).is_ok(),
            Self::Contest(value) => value.valid(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Change {
    epoch: Uuid,
    id: Uuid,
    secret: String,
    activity_id: String,
    game: ActivityGame,
    expires_at: u64,
    revision: u8,
    token: Option<String>,
}

fn hex(value: &str) -> bool {
    value
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Change {
    fn valid(&self, epoch: Uuid, now: u64) -> bool {
        self.epoch == epoch
            && self.id.get_version_num() == 4
            && self.secret.len() == 64
            && hex(&self.secret)
            && (1..=128).contains(&self.activity_id.len())
            && self
                .activity_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && self.expires_at > now
            && self.expires_at - now <= LEASE_SECONDS
            && match &self.token {
                None => self.revision == 0,
                Some(token) => {
                    (1..=MAX_REVISION).contains(&self.revision)
                        && (32..=256).contains(&token.len())
                        && token.len().is_multiple_of(2)
                        && hex(token)
                }
            }
            && self.game.valid()
    }
}

struct Lease {
    secret: hmac::Tag,
    activity_id: String,
    game: ActivityGame,
    expires_at: u64,
    peer: IpAddr,
    revision: u8,
    sealed: bool,
    // A token replacement or revocation cancels the old worker generation.
    cancelled: watch::Sender<bool>,
    token: Option<String>,
}

impl Lease {
    fn matches(&self, change: &Change, secret: &hmac::Key) -> bool {
        hmac::verify(secret, SECRET_PROOF, self.secret.as_ref()).is_ok()
            && self.activity_id == change.activity_id
            && self.game == change.game
            && self.expires_at == change.expires_at
    }

    fn revoke(&mut self) {
        self.cancelled.send_replace(true);
        self.token = None;
    }
}

#[derive(Default)]
struct Registry {
    leases: HashMap<Uuid, Lease>,
    follows: HashMap<Uuid, followed::Lease>,
}

impl Registry {
    fn has_capacity(&self, peer: IpAddr) -> bool {
        self.leases.len() + self.follows.len() < MAX_LEASES
            && self
                .leases
                .values()
                .filter(|lease| lease.peer == peer)
                .count()
                + self
                    .follows
                    .values()
                    .filter(|lease| lease.peer == peer)
                    .count()
                < PEER_LEASES
    }

    fn expire(&mut self, now: u64) {
        self.follows.retain(|_, lease| lease.retain(now));
        self.leases.retain(|_, lease| {
            let current = match &lease.game {
                ActivityGame::Legacy(_) => true,
                ActivityGame::Contest(registration) => self
                    .follows
                    .values()
                    .any(|follow| follow.activity_targets(registration, now).is_some()),
            };
            if lease.expires_at > now && current {
                return true;
            }
            lease.revoke();
            false
        });
    }

    fn change(&mut self, change: Change, peer: IpAddr, now: u64) -> StatusCode {
        self.expire(now);
        let secret = hmac::Key::new(hmac::HMAC_SHA256, change.secret.as_bytes());
        if change.token.is_some()
            && let ActivityGame::Contest(ref registration) = change.game
            && !self
                .follows
                .values()
                .any(|follow| follow.authorizes(registration, &secret, now))
        {
            return StatusCode::NOT_FOUND;
        }
        if let Some(lease) = self.leases.get(&change.id) {
            if !lease.matches(&change, &secret) {
                return StatusCode::NOT_FOUND;
            }
            if change.token.is_some() {
                if lease.sealed || change.revision < lease.revision {
                    return StatusCode::CONFLICT;
                }
                if change.revision == lease.revision {
                    return if change.token == lease.token {
                        StatusCode::NO_CONTENT
                    } else {
                        StatusCode::CONFLICT
                    };
                }
            }
        } else if !self.has_capacity(peer) {
            return StatusCode::TOO_MANY_REQUESTS;
        }

        if let Some(token) = &change.token {
            let games: std::collections::HashSet<_> = self
                .leases
                .values()
                .filter(|lease| lease.token.is_some())
                .map(|lease| &lease.game)
                .collect();
            if games.len() >= MAX_GAMES && !games.contains(&change.game) {
                return StatusCode::TOO_MANY_REQUESTS;
            }
            if self.leases.iter().any(|(id, lease)| {
                *id != change.id
                    && (lease.token.as_ref() == Some(token)
                        || lease.activity_id == change.activity_id)
            }) || self.follows.values().any(|lease| lease.uses_token(token))
            {
                return StatusCode::CONFLICT;
            }
        }

        if let Some(lease) = self.leases.get_mut(&change.id) {
            lease.revoke();
            lease.revision = change.revision;
            lease.sealed = change.token.is_none();
            lease.cancelled = watch::channel(false).0;
            lease.token = change.token;
        } else {
            // A cancellation can arrive ahead of the original registration.
            // Its tombstone prevents that request reviving the activity.
            self.leases.insert(
                change.id,
                Lease {
                    secret: hmac::sign(&secret, SECRET_PROOF),
                    activity_id: change.activity_id,
                    game: change.game,
                    expires_at: change.expires_at,
                    peer,
                    revision: change.revision,
                    sealed: change.token.is_none(),
                    token: change.token,
                    cancelled: watch::channel(false).0,
                },
            );
        }
        StatusCode::NO_CONTENT
    }
}

struct Service {
    epoch: Uuid,
    registry: Mutex<Registry>,
    admission: PublicReads,
    sender: apns::Sender,
}

pub(crate) fn router() -> Router {
    let service = apns::Sender::configured()
        .zip(tokio::runtime::Handle::try_current().ok())
        .map(|(sender, runtime)| {
            let service = Arc::new(Service {
                epoch: Uuid::new_v4(),
                registry: Mutex::new(Registry::default()),
                admission: PublicReads::new(),
                sender,
            });
            let weak = Arc::downgrade(&service);
            runtime.spawn(async move {
                let mut ticks = tokio::time::interval(Duration::from_secs(UPDATE_SECONDS));
                ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let mut next_discovery = Instant::now();
                loop {
                    ticks.tick().await;
                    let Some(service) = weak.upgrade() else { break };
                    service.refresh().await;
                    if Instant::now() >= next_discovery {
                        next_discovery =
                            Instant::now() + Duration::from_secs(followed::DISCOVERY_SECONDS);
                        // Keep discovery within the shared worker's between-update budget.
                        let _ = tokio::time::timeout(
                            Duration::from_secs(20),
                            service.discover_followed(),
                        )
                        .await;
                    }
                }
            });
            service
        });
    routes(service)
}

fn routes(service: Option<Arc<Service>>) -> Router {
    Router::new()
        .route(PATH, get(availability).post(change))
        .route(followed::PATH, get(availability).post(change))
        .with_state(service)
}

fn reply(status: StatusCode) -> Response {
    (status, [(header::CACHE_CONTROL, "no-store")]).into_response()
}

async fn availability(State(service): State<Option<Arc<Service>>>, request: Request) -> Response {
    if request.uri().query().is_some() || credentials(request.headers()) {
        return reply(StatusCode::BAD_REQUEST);
    }
    let Some(service) = service else {
        return reply(StatusCode::SERVICE_UNAVAILABLE);
    };
    let Some(peer) = resolved_peer(&request) else {
        return reply(StatusCode::SERVICE_UNAVAILABLE);
    };
    if service.admission.admit(peer, Instant::now()).is_err() {
        return reply(StatusCode::TOO_MANY_REQUESTS);
    }
    let duration = if request.uri().path() == followed::PATH {
        followed::LEASE_SECONDS
    } else {
        LEASE_SECONDS
    };
    (
        [(header::CACHE_CONTROL, "no-store")],
        axum::Json(json!({
            "epoch": service.epoch, "leaseSeconds": duration, "serverTime": now()
        })),
    )
        .into_response()
}

async fn change(State(service): State<Option<Arc<Service>>>, request: Request) -> Response {
    if request.uri().query().is_some() || credentials(request.headers()) {
        return reply(StatusCode::BAD_REQUEST);
    }
    let Some(service) = service else {
        return reply(StatusCode::SERVICE_UNAVAILABLE);
    };
    let Some(peer) = resolved_peer(&request) else {
        return reply(StatusCode::SERVICE_UNAVAILABLE);
    };
    let headers = request.headers();
    if headers.contains_key(header::CONTENT_ENCODING)
        || headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            != Some("application/json")
    {
        return reply(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let Ok(_guard) = service.admission.active.try_acquire() else {
        return reply(StatusCode::TOO_MANY_REQUESTS);
    };
    if service.admission.admit(peer, Instant::now()).is_err() {
        return reply(StatusCode::TOO_MANY_REQUESTS);
    }
    let follow = request.uri().path() == followed::PATH;
    let body_limit = if follow {
        followed::MAX_ENROLLMENT_BODY
    } else {
        MAX_ACTIVITY_BODY
    };
    let Ok(Ok(bytes)) = tokio::time::timeout(
        Duration::from_secs(5),
        to_bytes(request.into_body(), body_limit),
    )
    .await
    else {
        return reply(StatusCode::BAD_REQUEST);
    };
    let now = now();
    if follow {
        let Ok(change) = serde_json::from_slice::<followed::Change>(&bytes) else {
            return reply(StatusCode::BAD_REQUEST);
        };
        if !change.valid(service.epoch, now) {
            return reply(StatusCode::BAD_REQUEST);
        }
        return reply(
            service
                .registry
                .lock()
                .map_or(StatusCode::SERVICE_UNAVAILABLE, |mut registry| {
                    registry.change_follow(change, peer, now)
                }),
        );
    }
    let Ok(change) = serde_json::from_slice::<Change>(&bytes) else {
        return reply(StatusCode::BAD_REQUEST);
    };
    if !change.valid(service.epoch, now) {
        return reply(StatusCode::BAD_REQUEST);
    }
    let Ok(mut registry) = service.registry.lock() else {
        return reply(StatusCode::SERVICE_UNAVAILABLE);
    };
    reply(registry.change(change, peer, now))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |value| value.as_secs())
}

#[derive(Clone, Serialize)]
#[serde(rename = "Score", rename_all = "camelCase")]
struct ActivitySnapshot {
    away: String,
    home: String,
    away_score: String,
    home_score: String,
    status: String,
    // Unix seconds in both Swift and Rust.
    observed_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    football_position: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    game_state: Option<ScoreGameState>,
    #[serde(rename = "final")]
    finished: bool,
}

impl ActivitySnapshot {
    fn from_feed(game: &Game, feed: Feed<EventDetail>, observed_at: u64) -> Option<Self> {
        fn label(value: &str, limit: usize) -> String {
            value
                .chars()
                .filter(|c| !c.is_control())
                .take(limit)
                .collect()
        }
        let game_state = ScoreGameState::from_feed(&feed, observed_at);
        let event = feed.data.event;
        if feed.stale
            || feed.schema != 1
            || feed.provider != "ESPN"
            || feed.league != game.league
            || event.league != game.league
            || event.id != game.id
            || event.home.team.id != game.home_id
            || event.away.team.id != game.away_id
        {
            return None;
        }
        let finished = match event.status.state.as_deref() {
            Some("in") => false,
            Some("post") => true,
            _ => return None,
        };
        let football_position = feed
            .data
            .progression
            .and_then(|progression| progression.football)
            .filter(|position| position.yards_to_endzone <= 100)
            .and_then(|position| {
                if position.possession_team_id == game.away_id {
                    Some(100 - position.yards_to_endzone)
                } else if position.possession_team_id == game.home_id {
                    Some(position.yards_to_endzone)
                } else {
                    None
                }
            });
        Some(Self {
            away: label(
                event
                    .away
                    .team
                    .abbreviation
                    .as_deref()
                    .unwrap_or(&event.away.team.name),
                8,
            ),
            home: label(
                event
                    .home
                    .team
                    .abbreviation
                    .as_deref()
                    .unwrap_or(&event.home.team.name),
                8,
            ),
            away_score: label(event.away.score.as_deref()?, 8),
            home_score: label(event.home.score.as_deref()?, 8),
            status: label(
                event
                    .status
                    .detail
                    .as_deref()
                    .or(event.status.clock.as_deref())
                    .unwrap_or(if finished { "Final" } else { "Score update" }),
                48,
            ),
            observed_at,
            football_position,
            game_state,
            finished,
        })
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScoreGameState {
    sport: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    period: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    clock: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    possession: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    latest_play: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    baseball: Option<ScoreBaseballState>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScoreBaseballState {
    #[serde(skip_serializing_if = "Option::is_none")]
    inning: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    half: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    balls: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    strikes: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    outs: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    on_first: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    on_second: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    on_third: Option<bool>,
}
impl ScoreGameState {
    fn from_feed(feed: &Feed<EventDetail>, now: u64) -> Option<Self> {
        fn label(value: &str, limit: usize) -> Option<String> {
            let text: String = value
                .chars()
                .filter(|value| !value.is_control())
                .take(limit)
                .collect();
            (!text.trim().is_empty()).then_some(text)
        }
        // Stale snapshots may explain a visible page; they cannot animate a
        // current Live Activity. Fetched time is independent of event start.
        let fetched = chrono::DateTime::parse_from_rfc3339(&feed.fetched_at)
            .ok()?
            .timestamp();
        let fetched = u64::try_from(fetched).ok()?;
        if feed.stale || fetched > now || now.saturating_sub(fetched) > 120 {
            return None;
        }
        let event = &feed.data.event;
        let state = feed.data.progression.as_ref()?.state.as_ref()?;
        let capability = bluefin_catalog::sports::competition_capability(&event.league)?;
        if state.sport != capability.sport
            || !matches!(state.phase.as_str(), "in" | "post")
            || event.status.state.as_deref() != Some(state.phase.as_str())
        {
            return None;
        }
        let latest = state
            .latest_play
            .as_ref()
            .filter(|play| event.plays.last() == Some(*play));
        let possession = state.possession_team_id.as_deref().and_then(|id| {
            if state.phase != "in" {
                return None;
            }
            let team = if id == event.home.team.id {
                &event.home.team
            } else if id == event.away.team.id {
                &event.away.team
            } else {
                return None;
            };
            label(team.abbreviation.as_deref()?, 8)
        });
        let baseball = state
            .baseball
            .as_ref()
            .filter(|value| {
                state.sport == "baseball" && latest.is_some_and(|play| play.id == value.play_id)
            })
            .map(|value| ScoreBaseballState {
                inning: value.inning.filter(|value| (1..=50).contains(value)),
                half: value
                    .half
                    .clone()
                    .filter(|value| matches!(value.as_str(), "top" | "bottom")),
                balls: value.balls.filter(|value| *value <= 4),
                strikes: value.strikes.filter(|value| *value <= 3),
                outs: value.outs.filter(|value| *value <= 3),
                on_first: value.on_first,
                on_second: value.on_second,
                on_third: value.on_third,
            });
        Some(Self {
            sport: state.sport.clone(),
            period: event.status.period.filter(|value| (0..=50).contains(value)),
            clock: event
                .status
                .clock
                .as_deref()
                .and_then(|value| label(value, 24)),
            possession,
            latest_play: latest.and_then(|value| label(&value.text, 140)),
            baseball,
        })
    }
}

struct Delivery {
    id: Uuid,
    revision: u8,
    expires_at: u64,
    token: String,
    cancelled: watch::Receiver<bool>,
}

impl Service {
    async fn refresh(&self) {
        let deliveries = self.deliveries();
        stream::iter(deliveries)
            .for_each_concurrent(4, |(game, deliveries)| async move {
                match game {
                    ActivityGame::Legacy(game) => {
                        let Ok(feed) = bluefin_catalog::sports_http::read(&game.request()).await
                        else {
                            return;
                        };
                        let Ok(feed) = serde_json::from_value(feed) else {
                            return;
                        };
                        let Some(score) = ActivitySnapshot::from_feed(&game, feed, now()) else {
                            return;
                        };
                        stream::iter(deliveries)
                            .for_each_concurrent(4, |delivery| {
                                self.deliver(
                                    delivery,
                                    score.observed_at,
                                    score.finished,
                                    apns::payload(&score, now()),
                                )
                            })
                            .await;
                    }
                    ActivityGame::Contest(registration) => {
                        let targets = {
                            let Ok(registry) = self.registry.lock() else {
                                return;
                            };
                            registry.follows.values().find_map(|lease| {
                                lease.activity_targets(&registration, now()).map(
                                    <[bluefin_catalog::sports::discovery::FollowTarget]>::to_vec,
                                )
                            })
                        };
                        let Some(targets) = targets else {
                            return;
                        };
                        let Ok(Some(report)) = tokio::time::timeout(
                            Duration::from_secs(8),
                            typed::read(&registration.contest, &targets),
                        )
                        .await
                        else {
                            return;
                        };
                        let Some(score) = report.score(&targets) else {
                            return;
                        };
                        stream::iter(deliveries)
                            .for_each_concurrent(4, |delivery| {
                                self.deliver(
                                    delivery,
                                    score.observed_at,
                                    score.finished,
                                    apns::activity_payload(
                                        &score,
                                        score.observed_at,
                                        score.finished,
                                        now(),
                                    ),
                                )
                            })
                            .await;
                    }
                }
            })
            .await;
    }

    fn deliveries(&self) -> HashMap<ActivityGame, Vec<Delivery>> {
        let Ok(mut registry) = self.registry.lock() else {
            return HashMap::new();
        };
        registry.expire(now());
        let mut by_game = HashMap::<ActivityGame, Vec<Delivery>>::new();
        for (id, lease) in &registry.leases {
            if let Some(token) = &lease.token {
                by_game
                    .entry(lease.game.clone())
                    .or_default()
                    .push(Delivery {
                        id: *id,
                        revision: lease.revision,
                        expires_at: lease.expires_at,
                        token: token.clone(),
                        cancelled: lease.cancelled.subscribe(),
                    });
            }
        }
        by_game
    }

    async fn deliver(
        &self,
        mut delivery: Delivery,
        observed_at: u64,
        finished: bool,
        payload: Value,
    ) {
        let time = now();
        if *delivery.cancelled.borrow()
            || delivery.expires_at <= time
            || time.saturating_sub(observed_at) >= RETAIN_FINAL_SECONDS
        {
            return;
        }
        let result = tokio::select! {
            biased;
            _ = delivery.cancelled.changed() => return,
            result = self.sender.send_payload(&delivery.token, payload, finished, time, delivery.expires_at) => result,
        };
        if !matches!(result, apns::Outcome::Keep)
            && let Ok(mut registry) = self.registry.lock()
            && let Some(lease) = registry.leases.get_mut(&delivery.id)
            && lease.revision == delivery.revision
            && lease.token.as_ref() == Some(&delivery.token)
        {
            lease.sealed = matches!(result, apns::Outcome::Complete);
            lease.revoke();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use tower::ServiceExt;

    fn legacy_game() -> Game {
        Game {
            league: "nfl".into(),
            id: "123".into(),
            home_id: "11".into(),
            away_id: "12".into(),
        }
    }

    pub(super) fn change_for(epoch: Uuid, id: Uuid, revision: u8, value: Option<char>) -> Change {
        Change {
            epoch,
            id,
            secret: "a".repeat(64),
            activity_id: "activity-1".into(),
            game: ActivityGame::Legacy(legacy_game()),
            expires_at: 100 + LEASE_SECONDS,
            revision,
            token: value.map(|value| value.to_string().repeat(64)),
        }
    }

    #[test]
    fn exact_capability_rotates_and_revokes_queued_work() {
        let mut registry = Registry::default();
        let peer = "192.0.2.1".parse().unwrap();
        let epoch = Uuid::new_v4();
        let id = Uuid::new_v4();
        let initial = change_for(epoch, id, 1, Some('b'));
        assert!(initial.valid(epoch, 100));
        assert!(!initial.valid(Uuid::new_v4(), 100));
        assert_eq!(registry.change(initial, peer, 100), StatusCode::NO_CONTENT);
        let first = registry.leases[&id].cancelled.subscribe();
        assert_eq!(
            registry.change(change_for(epoch, id, 1, Some('b')), peer, 101),
            StatusCode::NO_CONTENT
        );
        assert!(!*first.borrow());

        for field in 0..4 {
            let mut wrong = change_for(epoch, id, 2, Some('c'));
            match field {
                0 => wrong.secret = "d".repeat(64),
                1 => {
                    if let ActivityGame::Legacy(game) = &mut wrong.game {
                        game.home_id = "13".into();
                    }
                }
                2 => wrong.activity_id = "activity-2".into(),
                _ => wrong.expires_at -= 1,
            }
            assert_eq!(registry.change(wrong, peer, 101), StatusCode::NOT_FOUND);
        }
        assert_eq!(
            registry.change(change_for(epoch, id, 2, Some('c')), peer, 101),
            StatusCode::NO_CONTENT
        );
        assert!(*first.borrow());
        let second = registry.leases[&id].cancelled.subscribe();
        assert_eq!(
            registry.change(change_for(epoch, id, 1, Some('b')), peer, 101),
            StatusCode::CONFLICT
        );
        assert_eq!(
            registry.change(change_for(epoch, id, 0, None), peer, 101),
            StatusCode::NO_CONTENT
        );
        assert!(*second.borrow());
        assert_eq!(
            registry.change(change_for(epoch, id, 3, Some('d')), peer, 101),
            StatusCode::CONFLICT
        );
    }

    #[test]
    fn inactive_apns_token_can_rotate_without_reviving_a_closed_lease() {
        let mut registry = Registry::default();
        let peer = "192.0.2.1".parse().unwrap();
        let epoch = Uuid::new_v4();
        let id = Uuid::new_v4();
        assert_eq!(
            registry.change(change_for(epoch, id, 1, Some('b')), peer, 100),
            StatusCode::NO_CONTENT
        );
        registry.leases.get_mut(&id).unwrap().revoke();
        assert_eq!(
            registry.change(change_for(epoch, id, 1, Some('b')), peer, 101),
            StatusCode::CONFLICT
        );
        assert_eq!(
            registry.change(change_for(epoch, id, 2, Some('c')), peer, 101),
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            registry.change(change_for(epoch, id, 0, None), peer, 101),
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            registry.change(change_for(epoch, id, 3, Some('d')), peer, 101),
            StatusCode::CONFLICT
        );
    }

    #[test]
    fn cancel_before_register_and_peer_quota_are_retained_until_expiry() {
        let mut registry = Registry::default();
        let peer = "192.0.2.1".parse().unwrap();
        let epoch = Uuid::new_v4();
        let id = Uuid::new_v4();
        assert_eq!(
            registry.change(change_for(epoch, id, 0, None), peer, 100),
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            registry.change(change_for(epoch, id, 1, Some('b')), peer, 100),
            StatusCode::CONFLICT
        );
        for n in 1..PEER_LEASES {
            let mut change = change_for(epoch, Uuid::new_v4(), 0, None);
            change.activity_id = format!("activity-{n}");
            assert_eq!(registry.change(change, peer, 100), StatusCode::NO_CONTENT);
        }
        let mut over = change_for(epoch, Uuid::new_v4(), 0, None);
        over.activity_id = "other".into();
        assert_eq!(
            registry.change(over, peer, 100),
            StatusCode::TOO_MANY_REQUESTS
        );
        registry.expire(100 + LEASE_SECONDS);
        assert!(registry.leases.is_empty());
        assert!(!change_for(epoch, id, 1, Some('b')).valid(epoch, 100 + LEASE_SECONDS));
    }

    #[test]
    fn registration_rejects_unknown_fields_and_duplicate_tokens() {
        let mut registry = Registry::default();
        let peer = "192.0.2.1".parse().unwrap();
        let epoch = Uuid::new_v4();
        let first = change_for(epoch, Uuid::new_v4(), 1, Some('b'));
        assert_eq!(registry.change(first, peer, 100), StatusCode::NO_CONTENT);
        let mut second = change_for(epoch, Uuid::new_v4(), 1, Some('b'));
        second.activity_id = "activity-2".into();
        assert_eq!(registry.change(second, peer, 100), StatusCode::CONFLICT);
        assert!(
            serde_json::from_value::<Change>(json!({
                "epoch":epoch,"id":Uuid::new_v4(),"secret":"a".repeat(64),"activityId":"activity-1",
                "game":{"league":"nfl","id":"123","homeId":"11","awayId":"12"},
                "expiresAt":100+LEASE_SECONDS,"revision":1,"token":"b".repeat(64),
                "apnsOrigin":"https://example.net"
            }))
            .is_err()
        );
    }

    fn enrollment(epoch: Uuid, issued_at: u64) -> Value {
        let competition_id = format!("espn:{}:{}", "s".repeat(64), "c".repeat(64));
        let targets = (0..48)
            .map(|index| {
                json!({
                    "competitionId": competition_id,
                    "participantKind": "athlete",
                    "participantId": format!("{}{index:02}", "a".repeat(62)),
                })
            })
            .collect::<Vec<_>>();
        json!({
            "epoch": epoch, "id": Uuid::new_v4(), "secret": "a".repeat(64),
            "issuedAt": issued_at, "expiresAt": issued_at + followed::LEASE_SECONDS,
            "revision": u32::MAX,
            "scope": { "id": Uuid::new_v4(), "teams": [], "targets": targets, "token": "b".repeat(256) },
        })
    }

    fn activity_test_router(epoch: Uuid) -> Router {
        routes(Some(Arc::new(Service {
            epoch,
            registry: Mutex::new(Registry::default()),
            admission: PublicReads::new(),
            sender: apns::test_sender(),
        })))
    }

    async fn post_activity(app: &Router, path: &str, bytes: Vec<u8>) -> StatusCode {
        let mut request = Request::builder()
            .method("POST")
            .uri(path)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(bytes))
            .unwrap();
        request.extensions_mut().insert(axum::extract::ConnectInfo(
            "192.0.2.1:3000".parse::<std::net::SocketAddr>().unwrap(),
        ));
        app.clone().oneshot(request).await.unwrap().status()
    }

    #[test]
    fn followed_enrollment_limit_covers_the_maximum_compact_wire_shape() {
        let epoch = Uuid::new_v4();
        let issued_at = u64::MAX - followed::LEASE_SECONDS;
        let body = serde_json::to_vec(&enrollment(epoch, issued_at)).unwrap();
        assert_eq!(body.len(), followed::MAX_ENROLLMENT_BODY);
        let change: followed::Change = serde_json::from_slice(&body).unwrap();
        assert!(change.valid(epoch, issued_at));
    }

    #[tokio::test]
    async fn followed_route_accepts_48_maximum_targets_and_rejects_extra_body_bytes() {
        let epoch = Uuid::new_v4();
        let app = activity_test_router(epoch);
        let mut body = serde_json::to_vec(&enrollment(epoch, now())).unwrap();
        assert!(body.len() > MAX_ACTIVITY_BODY);
        body.resize(followed::MAX_ENROLLMENT_BODY, b' ');
        assert_eq!(
            post_activity(&app, followed::PATH, body.clone()).await,
            StatusCode::NO_CONTENT
        );
        // An otherwise identical retry would succeed if it reached the registry.
        body.push(b' ');
        assert_eq!(
            post_activity(&app, followed::PATH, body).await,
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn followed_route_rejects_overcount_malformed_and_repeated_identities() {
        let epoch = Uuid::new_v4();
        let app = activity_test_router(epoch);
        let mut valid = enrollment(epoch, now());
        // Keep short IDs so the rejection cases exercise the scope checks,
        // including the mixed legacy/typed count, inside the body cap.
        valid["scope"]["targets"] = json!(
            (1..=48)
                .map(|i| json!({
                    "competitionId": "espn:football:college-football",
                    "participantKind": "team",
                    "participantId": i.to_string(),
                }))
                .collect::<Vec<_>>()
        );
        valid["scope"]["token"] = json!("b".repeat(64));
        for case in [
            "49 typed",
            "49 mixed",
            "invalid canonical identity",
            "repeated typed",
            "repeated legacy",
            "legacy and typed overlap",
        ] {
            let mut invalid = valid.clone();
            let scope = &mut invalid["scope"];
            match case {
                "49 typed" => scope["targets"].as_array_mut().unwrap().push(json!({
                    "competitionId": "espn:football:college-football",
                    "participantKind": "team", "participantId": "49",
                })),
                "49 mixed" => scope["teams"] = json!(["espn:nfl:49"]),
                "invalid canonical identity" => scope["targets"][0]["competitionId"] = json!("nfl"),
                "repeated typed" => {
                    let repeated = scope["targets"][0].clone();
                    scope["targets"][1] = repeated;
                }
                "repeated legacy" => {
                    scope["targets"].as_array_mut().unwrap().truncate(46);
                    scope["teams"] = json!(["espn:nfl:49", "espn:nfl:49"]);
                }
                "legacy and typed overlap" => {
                    scope["targets"].as_array_mut().unwrap().truncate(47);
                    scope["teams"] = json!(["espn:nfl:1"]);
                    scope["targets"][0]["competitionId"] = json!("espn:football:nfl");
                }
                _ => unreachable!(),
            }
            let body = serde_json::to_vec(&invalid).unwrap();
            assert!(body.len() < followed::MAX_ENROLLMENT_BODY, "{case}");
            assert_eq!(
                post_activity(&app, followed::PATH, body).await,
                StatusCode::BAD_REQUEST,
                "{case}"
            );
        }
        // The same capability still enrolls the original 48 targets.
        assert_eq!(
            post_activity(&app, followed::PATH, serde_json::to_vec(&valid).unwrap()).await,
            StatusCode::NO_CONTENT
        );
    }

    #[tokio::test]
    async fn individual_activity_route_retains_its_four_kib_inbound_limit() {
        let epoch = Uuid::new_v4();
        let app = activity_test_router(epoch);
        let value = json!({
            "epoch": epoch, "id": Uuid::new_v4(), "secret": "a".repeat(64), "activityId": "activity-1",
            "game": { "league": "nfl", "id": "123", "homeId": "11", "awayId": "12" },
            "expiresAt": now() + LEASE_SECONDS, "revision": 1, "token": "b".repeat(64),
        });
        let mut body = serde_json::to_vec(&value).unwrap();
        body.resize(4_096, b' ');
        assert_eq!(
            post_activity(&app, PATH, body.clone()).await,
            StatusCode::NO_CONTENT
        );
        body.push(b' ');
        assert_eq!(
            post_activity(&app, PATH, body).await,
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn disabled_public_route_rejects_registration_without_reading_a_token() {
        let router = routes(None);
        for (path, method) in [PATH, followed::PATH]
            .into_iter()
            .flat_map(|path| [(path, "GET"), (path, "POST")])
        {
            let response = router
                .clone()
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(path)
                        .body(Body::from("private token"))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
            assert!(
                to_bytes(response.into_body(), 1024)
                    .await
                    .unwrap()
                    .is_empty()
            );
        }
    }
    fn live_score_fixture() -> Feed<EventDetail> {
        serde_json::from_value(json!({
            "schema": 1, "provider": "ESPN", "fetchedAt": "2026-11-29T20:00:00Z",
            "stale": false, "league": "nfl",
            "event": {
                "id": "123", "league": "nfl", "name": "Away at Home",
                "status": {"state": "in", "detail": "1st 05:04"},
                "home": {"id": "11", "name": "Home", "abbreviation": "HOM", "score": "7"},
                "away": {"id": "12", "name": "Away", "abbreviation": "AWY", "score": "3"},
                "broadcasts": [], "stats": [], "plays": []
            },
            "progression": {
                "periods": [{"home": "7", "away": "3"}],
                "football": {"possessionTeamId": "12", "yardsToEndzone": 80,
                             "downAndDistance": "1st & 10"}
            }
        }))
        .unwrap()
    }

    #[test]
    fn live_activity_score_keeps_selected_teams_score_and_field_direction() {
        let game = legacy_game();
        let score = ActivitySnapshot::from_feed(&game, live_score_fixture(), 1000).unwrap();
        assert_eq!(
            serde_json::to_value(score).unwrap(),
            json!({"away":"AWY","home":"HOM","awayScore":"3","homeScore":"7",
                   "status":"1st 05:04","observedAt":1000,"footballPosition":20,"final":false})
        );

        let mut home_possession = live_score_fixture();
        home_possession
            .data
            .progression
            .as_mut()
            .unwrap()
            .football
            .as_mut()
            .unwrap()
            .possession_team_id = "11".into();
        assert_eq!(
            ActivitySnapshot::from_feed(&game, home_possession, 1001)
                .unwrap()
                .football_position,
            Some(80)
        );

        for invalid_position in ["unrelated_team", "outside_field"] {
            let mut feed = live_score_fixture();
            let position = feed
                .data
                .progression
                .as_mut()
                .unwrap()
                .football
                .as_mut()
                .unwrap();
            if invalid_position == "unrelated_team" {
                position.possession_team_id = "99".into();
            } else {
                position.yards_to_endzone = 101;
            }
            let score = ActivitySnapshot::from_feed(&game, feed, 1002).unwrap();
            assert_eq!(score.away_score, "3");
            assert_eq!(score.home_score, "7");
            assert!(score.football_position.is_none(), "{invalid_position}");
        }

        let mut final_feed = live_score_fixture();
        final_feed.data.event.status.state = Some("post".into());
        final_feed.data.progression = None;
        let final_score = ActivitySnapshot::from_feed(&game, final_feed, 1003).unwrap();
        assert!(final_score.finished);
        assert!(final_score.football_position.is_none());
        assert_eq!(final_score.away_score, "3");
        assert_eq!(final_score.home_score, "7");
    }

    #[test]
    fn live_activity_rejects_stale_or_substituted_game_updates_without_inventing_scores() {
        let game = legacy_game();
        for mismatch in [
            "schema",
            "provider",
            "feed_league",
            "event_league",
            "event_id",
            "home_team",
            "away_team",
            "stale",
            "scheduled",
            "missing_home_score",
            "missing_away_score",
        ] {
            let mut feed = live_score_fixture();
            match mismatch {
                "schema" => feed.schema = 2,
                "provider" => feed.provider = "Unselected provider".into(),
                "feed_league" => feed.league = "nba".into(),
                "event_league" => feed.data.event.league = "nba".into(),
                "event_id" => feed.data.event.id = "456".into(),
                "home_team" => feed.data.event.home.team.id = "99".into(),
                "away_team" => feed.data.event.away.team.id = "99".into(),
                "stale" => feed.stale = true,
                "scheduled" => feed.data.event.status.state = Some("pre".into()),
                "missing_home_score" => feed.data.event.home.score = None,
                "missing_away_score" => feed.data.event.away.score = None,
                _ => unreachable!(),
            }
            assert!(
                ActivitySnapshot::from_feed(&game, feed, 1000).is_none(),
                "{mismatch}"
            );
        }
    }

    #[test]
    fn live_activity_game_state_payload_uses_exact_fresh_provider_state_and_bounded_text() {
        let game = legacy_game();
        let mut feed = live_score_fixture();
        let time = u64::try_from(
            chrono::DateTime::parse_from_rfc3339(&feed.fetched_at)
                .unwrap()
                .timestamp(),
        )
        .unwrap();
        feed.data.event.status.period = Some(2);
        feed.data.event.status.clock = Some("05:04".into());
        let play = bluefin_catalog::sports::Play {
            id: "12301".into(),
            text: "é".repeat(150) + "\n",
            period: Some(2),
            clock: Some("05:04".into()),
            home_score: Some("7".into()),
            away_score: Some("3".into()),
            scoring: false,
            team_id: Some("12".into()),
        };
        feed.data.event.plays = vec![play.clone()];
        feed.data.progression.as_mut().unwrap().state = Some(bluefin_catalog::sports::SportState {
            sport: "football".into(),
            phase: "in".into(),
            possession_team_id: Some("12".into()),
            latest_play: Some(play),
            metrics: vec![],
            baseball: None,
        });
        let payload = serde_json::to_value(
            ActivitySnapshot::from_feed(&game, feed.clone(), time + 2).unwrap(),
        )
        .unwrap();
        assert_eq!(
            payload["gameState"],
            json!({"sport":"football","period":2,"clock":"05:04",
            "possession":"AWY","latestPlay":"é".repeat(140)})
        );
        assert_eq!(
            payload["gameState"]["latestPlay"]
                .as_str()
                .unwrap()
                .chars()
                .count(),
            140
        );
        assert!(payload.to_string().len() < 2048);
        assert!(
            ActivitySnapshot::from_feed(&game, feed.clone(), time + 121)
                .unwrap()
                .game_state
                .is_none()
        );
        assert!(
            ActivitySnapshot::from_feed(&game, feed.clone(), time - 1)
                .unwrap()
                .game_state
                .is_none()
        );
        feed.data
            .progression
            .as_mut()
            .unwrap()
            .state
            .as_mut()
            .unwrap()
            .latest_play
            .as_mut()
            .unwrap()
            .id = "999".into();
        let payload =
            serde_json::to_value(ActivitySnapshot::from_feed(&game, feed, time).unwrap()).unwrap();
        assert!(payload["gameState"].get("latestPlay").is_none());
    }

    #[test]
    fn live_activity_baseball_state_preserves_unknown_bases_and_rejects_invalid_counts() {
        let mut game = legacy_game();
        game.league = "mlb".into();
        let mut feed = live_score_fixture();
        feed.league = "mlb".into();
        feed.data.event.league = "mlb".into();
        let time = u64::try_from(
            chrono::DateTime::parse_from_rfc3339(&feed.fetched_at)
                .unwrap()
                .timestamp(),
        )
        .unwrap();
        let play = bluefin_catalog::sports::Play {
            id: "12301".into(),
            text: "Batter walked.".into(),
            period: Some(3),
            clock: None,
            home_score: Some("7".into()),
            away_score: Some("3".into()),
            scoring: false,
            team_id: Some("12".into()),
        };
        feed.data.event.plays = vec![play.clone()];
        feed.data.progression.as_mut().unwrap().state = Some(bluefin_catalog::sports::SportState {
            sport: "baseball".into(),
            phase: "in".into(),
            possession_team_id: None,
            latest_play: Some(play),
            metrics: vec![],
            baseball: Some(bluefin_catalog::sports::BaseballState {
                play_id: "12301".into(),
                inning: Some(3),
                half: Some("top".into()),
                balls: Some(4),
                strikes: Some(2),
                outs: Some(1),
                on_first: Some(true),
                on_second: None,
                on_third: None,
            }),
        });
        let payload =
            serde_json::to_value(ActivitySnapshot::from_feed(&game, feed.clone(), time).unwrap())
                .unwrap();
        assert_eq!(
            payload["gameState"]["baseball"],
            json!({"inning":3,"half":"top","balls":4,"strikes":2,"outs":1,"onFirst":true})
        );
        let value = feed
            .data
            .progression
            .as_mut()
            .unwrap()
            .state
            .as_mut()
            .unwrap()
            .baseball
            .as_mut()
            .unwrap();
        value.balls = Some(255);
        value.outs = Some(10);
        value.half = Some("invented".into());
        let payload =
            serde_json::to_value(ActivitySnapshot::from_feed(&game, feed, time).unwrap()).unwrap();
        for key in ["balls", "outs", "half", "onSecond", "onThird"] {
            assert!(payload["gameState"]["baseball"].get(key).is_none());
        }
    }
}
