//! Native WebAuthn options travel over the existing authenticated PQ mesh.
//! A QR chooses a peer, never the distribution RP or trusted app signing keys.
use super::{Ceremony, Pending, Service, credential_state, digest, failed, hex, now, storage, web};
use crate::{error::ApiError, state::AppState};
use base64_022::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use bluefin_mesh_connect::protocol::Envelope;
use ferrofin_db::store::guid_to_db;
use ferrofin_model::secret::Secret;
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;
use uuid::Uuid;
use webauthn_rs::prelude::{Passkey, Webauthn, WebauthnBuilder};

/// Distribution-owned platform passkey identity, independent of NAS routing.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativePasskeyConfig {
    /// Domain included in the signed app's associated-domain configuration.
    pub rp_id: String,
    /// Exact canonical HTTPS origin for this distribution RP.
    pub origin: String,
    /// Explicit Android signing-certificate origins, never supplied by a client.
    #[serde(default)]
    pub android_origins: Vec<String>,
}
impl NativePasskeyConfig {
    /// Reject an invalid profile before replacing a live issuer epoch.
    ///
    /// # Errors
    /// Returns an error for an invalid relying-party identity or Android origin,
    /// or if the WebAuthn verifier cannot be initialized.
    pub fn validate(&self) -> Result<(), ApiError> {
        Profile::new(self).map(|_| ())
    }
}

pub(super) struct Profile {
    pub(super) rp_id: String,
    pub(super) origin: String,
    pub(super) webauthn: Webauthn,
}
// Keep server admission identical to the signed distribution profile. URL
// parsing alone accepts aliases (case, dots, IP literals) that are not valid
// identifiers for the app's associated-domain configuration.
fn canonical_rp_id(value: &str) -> bool {
    if value.len() > 253 || !value.is_ascii() {
        return false;
    }
    let labels: Vec<_> = value.split('.').collect();
    labels.len() >= 2
        && labels
            .last()
            .is_some_and(|label| !label.is_empty() && label.bytes().any(|b| b.is_ascii_lowercase()))
        && labels.iter().all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && label
                    .as_bytes()
                    .last()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}
impl Profile {
    pub(super) fn new(config: &NativePasskeyConfig) -> Result<Self, ApiError> {
        let origin = Url::parse(&config.origin).map_err(|_| failed())?;
        if !canonical_rp_id(&config.rp_id)
            || origin.domain() != Some(config.rp_id.as_str())
            || config.origin != format!("https://{}", config.rp_id)
            || origin.port().is_some()
            || config.android_origins.len() > 8
        {
            return Err(failed());
        }
        let mut builder = WebauthnBuilder::new(&config.rp_id, &origin)
            .map_err(|_| failed())?
            .rp_name("Bluefin");
        let mut seen = std::collections::BTreeSet::new();
        for value in &config.android_origins {
            let hash = value
                .strip_prefix("android:apk-key-hash:")
                .ok_or_else(failed)?;
            let bytes = URL_SAFE_NO_PAD.decode(hash).map_err(|_| failed())?;
            if bytes.len() != 32
                || bytes.iter().all(|byte| *byte == 0)
                || URL_SAFE_NO_PAD.encode(&bytes) != hash
                || !seen.insert(value)
            {
                return Err(failed());
            }
            let app_origin = Url::parse(value).map_err(|_| failed())?;
            builder = builder.append_allowed_origin(&app_origin);
        }
        Ok(Self {
            rp_id: config.rp_id.clone(),
            origin: config.origin.clone(),
            webauthn: builder.build().map_err(|_| failed())?,
        })
    }
}

impl Service {
    pub(super) fn ceremony_owner(&self, native: bool) -> Result<&Webauthn, ApiError> {
        if native {
            Ok(&self
                .native_passkeys
                .as_ref()
                .ok_or_else(unavailable)?
                .webauthn)
        } else {
            self.webauthn
                .as_ref()
                .ok_or_else(super::configuration::unavailable)
        }
    }
    pub(super) fn relying_party(&self, native: bool) -> Result<&str, ApiError> {
        if native {
            Ok(&self.native_passkeys.as_ref().ok_or_else(unavailable)?.rp_id)
        } else {
            self.ceremony_owner(false)?;
            Ok(&self.rp_id)
        }
    }
    pub(super) fn native_user_handle(&self, binding: &str) -> Result<Uuid, ApiError> {
        Ok(Uuid::from_bytes(
            self.address
                .native_passkey_user_handle(binding)
                .map_err(|_| failed())?,
        ))
    }
    pub(super) async fn native_account_binding(&self, user: Uuid) -> Result<String, ApiError> {
        let bindings: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT NativeAccountBinding FROM BluefinPasskeys WHERE UserId=? AND RelyingPartyId=? AND NativeServerIdentity=? AND NativeAccountBinding IS NOT NULL LIMIT 2",
        ).bind(guid_to_db(user)).bind(self.relying_party(true)?).bind(self.address.identity())
            .fetch_all(self.db.pool()).await.map_err(storage)?;
        let binding = match bindings.as_slice() {
            [] => user.simple().to_string(),
            [binding] => binding.clone(),
            _ => return Err(failed()),
        };
        self.native_user_handle(&binding)?;
        Ok(binding)
    }
}
fn unavailable() -> ApiError {
    ApiError::NotFound(
        "Update this Bluefin server's native passkey configuration to connect in the app.".into(),
    )
}

type Options = bluefin_mesh_connect::protocol::PasskeyOptionsRequest<Secret>;
fn live_peer(request: &Pending, peer: &[u8]) -> bool {
    request.expires > now() && request.peer == peer
}
fn reply(profile: &Profile, input: &Options, request: &Pending, options: Value) -> Value {
    let mut options = options;
    options["rpId"] = json!(profile.rp_id);
    options["origin"] = json!(profile.origin);
    options["accountBindingId"] = json!(request.native_account_binding);
    json!({"version":1,"body":{"type":"passkey_options_result",
        "request_id":input.request_id,"challenge_id":input.challenge_id,
        "passkey_options":options}})
}
fn registration_options(public: impl serde::Serialize) -> Result<Value, ApiError> {
    let mut options = serde_json::to_value(public).map_err(storage)?;
    // Assertions must return the credential's NAS-bound user handle. Require a
    // discoverable platform credential rather than an optional legacy handle.
    options["publicKey"]["authenticatorSelection"]["residentKey"] = json!("required");
    options["publicKey"]["authenticatorSelection"]["requireResidentKey"] = json!(true);
    Ok(options)
}
fn assertion(
    profile: &Profile,
    request: &mut Pending,
    user: Uuid,
    keys: &[Passkey],
    binding: String,
) -> Result<(), ApiError> {
    let (public, state) = profile
        .webauthn
        .start_passkey_authentication(keys)
        .map_err(|_| failed())?;
    request.native_account_binding = Some(binding);
    request.replace_ceremony(
        Ceremony::Login { user, state },
        "assertion",
        &serde_json::to_value(public).map_err(storage)?,
    );
    Ok(())
}
async fn select_native(
    service: &Service,
    state: &AppState,
    request: &mut Pending,
    profile: &Profile,
) -> Result<(), ApiError> {
    if request.native {
        return Ok(());
    }
    if request.finish_attempt.is_some() {
        return Err(failed());
    }
    match &request.ceremony {
        Ceremony::VerifyAccount { user }
        | Ceremony::EnrollLogin { user, .. }
        | Ceremony::Login { user, .. } => {
            let user = *user;
            service.account_allowed(state, user).await?;
            let keys = service.credentials_for(user, true).await?;
            request.native_account_binding = Some(service.native_account_binding(user).await?);
            if keys.is_empty() {
                request.replace_ceremony(
                    Ceremony::VerifyAccount { user },
                    "account_verification",
                    &json!({"publicKey":null}),
                );
            } else {
                assertion(
                    profile,
                    request,
                    user,
                    &keys,
                    service.native_account_binding(user).await?,
                )?;
            }
        }
        Ceremony::Signup { username, .. } => {
            if !service.policy(state).await?.allow_signups {
                return Err(failed());
            }
            let username = username.clone();
            let binding = Uuid::new_v4().simple().to_string();
            let handle = service.native_user_handle(&binding)?;
            request.native_account_binding = Some(binding);
            let (public, private) = profile
                .webauthn
                .start_passkey_registration(handle, &username, &username, None)
                .map_err(|_| failed())?;
            request.replace_ceremony(
                Ceremony::Signup {
                    username,
                    state: private,
                },
                "registration",
                &registration_options(public)?,
            );
        }
    }
    request.native = true;
    Ok(())
}

pub(super) async fn options(
    service: &Service,
    state: &AppState,
    peer: &[u8],
    input: Value,
) -> Result<Value, ApiError> {
    let envelope: Envelope<Options> = serde_json::from_value(input).map_err(|_| failed())?;
    envelope.require_version().map_err(|_| failed())?;
    let mut input = envelope.body;
    input.validate().map_err(|_| failed())?;
    if input
        .password
        .as_ref()
        .is_some_and(|p| p.expose().is_empty() || p.expose().len() > 512)
    {
        return Err(failed());
    }
    let profile = service.native_passkeys.as_ref().ok_or_else(unavailable)?;
    let (user, account) = {
        let _gate = service.gate.lock().await;
        service.live().await?;
        let mut pending = service.pending.lock().await;
        let request = pending
            .get_mut(&input.challenge_id)
            .filter(|p| live_peer(p, peer))
            .ok_or_else(failed)?;
        web::live_browser_claim(service, request).await?;
        select_native(service, state, request, profile).await?;
        match &request.ceremony {
            Ceremony::VerifyAccount { user }
            | Ceremony::Login { user, .. }
            | Ceremony::EnrollLogin { user, .. } => service.account_allowed(state, *user).await?,
            Ceremony::Signup { .. } if !service.policy(state).await?.allow_signups => {
                return Err(failed());
            }
            Ceremony::Signup { .. } => {}
        }
        // Commit the native selection before any platform options can leave
        // this owner. Expiry recovery never infers it from a credential body.
        service.mark_native_claim(request).await?;
        let Ceremony::VerifyAccount { user } = request.ceremony else {
            return Ok(reply(
                profile,
                &input,
                request,
                request.browser_options.clone(),
            ));
        };
        service.account_allowed(state, user).await?;
        let keys = service.credentials_for(user, true).await?;
        if !keys.is_empty() {
            assertion(
                profile,
                request,
                user,
                &keys,
                service.native_account_binding(user).await?,
            )?;
            return Ok(reply(
                profile,
                &input,
                request,
                request.browser_options.clone(),
            ));
        }
        let account = state.users.get_user_by_id(user).await?.ok_or_else(failed)?;
        if input.password.is_none() {
            return Ok(reply(
                profile,
                &input,
                request,
                json!({"kind":"account_verification","username":account.username,"publicKey":null,
                "message":"Enter this Bluefin account's password. If you only have a passkey from an earlier setup, recover the account or ask its administrator to reset the password."}),
            ));
        }
        (user, account)
    };
    let password = input.password.take().ok_or_else(failed)?;
    // This identity is constructed from the authenticated peer, never an
    // attacker-supplied forwarded IP. The account owner treats it as remote.
    let remote = format!("iroh:device:{}", hex(&digest(peer)));
    let verified = state
        .users
        .authenticate_user(&account.username, password.expose(), &remote, true)
        .await?
        .ok_or_else(failed)?;
    drop(password);
    if Uuid::parse_str(&verified.id).map_err(|_| failed())? != user {
        return Err(failed());
    }
    let verified_state = credential_state(
        &verified.username,
        &verified.authentication_provider_id,
        verified.password.as_deref(),
    );
    finish_account_verification(service, state, peer, profile, &input, user, verified_state).await
}

async fn finish_account_verification(
    service: &Service,
    state: &AppState,
    peer: &[u8],
    profile: &Profile,
    input: &Options,
    user: Uuid,
    verified_state: [u8; 32],
) -> Result<Value, ApiError> {
    let _gate = service.gate.lock().await;
    service.live().await?;
    let mut pending = service.pending.lock().await;
    let request = pending
        .get_mut(&input.challenge_id)
        .filter(|p| live_peer(p, peer) && p.native)
        .ok_or_else(failed)?;
    web::live_browser_claim(service, request).await?;
    if !matches!(request.ceremony, Ceremony::VerifyAccount { user: current } if current == user) {
        return Ok(reply(
            profile,
            input,
            request,
            request.browser_options.clone(),
        ));
    }
    service.account_allowed(state, user).await?;
    let current = state.users.get_user_by_id(user).await?.ok_or_else(failed)?;
    if credential_state(
        &current.username,
        &current.authentication_provider_id,
        current.password.as_deref(),
    ) != verified_state
    {
        return Err(failed());
    }
    let keys = service.credentials_for(user, true).await?;
    if keys.is_empty() {
        let (public, private) = profile
            .webauthn
            .start_passkey_registration(
                service.native_user_handle(
                    request
                        .native_account_binding
                        .as_deref()
                        .ok_or_else(failed)?,
                )?,
                &current.username,
                &current.username,
                None,
            )
            .map_err(|_| failed())?;
        request.replace_ceremony(
            Ceremony::EnrollLogin {
                user,
                credential_state: verified_state,
                state: private,
            },
            "registration",
            &registration_options(public)?,
        );
    } else {
        assertion(
            profile,
            request,
            user,
            &keys,
            service.native_account_binding(user).await?,
        )?;
    }
    Ok(reply(
        profile,
        input,
        request,
        request.browser_options.clone(),
    ))
}

pub(super) fn require_assertion_handle(
    response: &Value,
    expected: &[u8; 16],
) -> Result<(), ApiError> {
    let supplied = response["response"]["userHandle"]
        .as_str()
        .ok_or_else(failed)?;
    if supplied != URL_SAFE_NO_PAD.encode(expected) {
        return Err(failed());
    }
    Ok(())
}
