//! Shared native account journal and strict PQ application transport.
//!
//! Callers own durable device-key storage. Every returned journal
//! transition must be committed against its observed revision before calling the
//! next step. Prepared Finish requests are replayed exactly until the server
//! returns a bound outcome; a transient error never clears credential state.
//!
//! The synchronous entry points belong on worker threads, outside a Tokio
//! runtime. Network budgets, framing limits, connection ownership and retry
//! classification are implemented here, so platform adapters cannot accidentally
//! substitute an HTTP bearer path.

use serde_json::{Value, json};
use url::Url;

mod mesh_approval_return;
mod mesh_browser;
mod mesh_connection;

/// Use the same per-device transport owner as ordinary client requests.
/// Storage opens a dedicated service connection and never leases account state.
pub async fn storage_exchange(
    identity: &crate::native::DeviceIdentity,
    policy: &crate::native::RelayPolicy,
    host: crate::device_link::Peer,
    offer: &crate::native::peer_storage::Offer,
    operation: crate::native::peer_storage::Operation,
    alias: [u8; 32],
    block: &[u8],
) -> std::result::Result<Vec<u8>, String> {
    use crate::native::peer_storage;
    offer.validate(host).map_err(|error| error.to_string())?;
    let mut lease = mesh_connection::pool::acquire(
        identity,
        policy,
        &offer.address,
        "peer-storage",
        mesh_connection::pool::generation(),
        false,
    )
    .await
    .map_err(|error| error.message())?;
    let bytes = peer_storage::exchange_channel(lease.channel(), offer, operation, alias, block)
        .await
        .map_err(|error| error.to_string())?;
    lease.channel().close().await;
    Ok(bytes)
}
mod mesh_native;
mod mesh_onboarding;
mod mesh_proxy;

/// Maximum accepted JSON request size for the native account adapter.
pub const INPUT_MAX: usize = 65_536;
/// Maximum buffered application response size.
pub const RESPONSE_MAX: usize = 8 * 1024 * 1024;
/// A bounded native account failure suitable for an application status message.
pub type Result<T> = std::result::Result<T, String>;

fn err(message: &str) -> String {
    message.to_owned()
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    let text = value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("Missing or invalid {key}"))?;
    if text.is_empty() || text.len() > 4096 || text.chars().any(char::is_control) {
        return Err(format!("Invalid {key}"));
    }
    Ok(text)
}

/// Stable message used when the owner requires enrollment before issuing a code.
pub const MESH_PASSKEY_REQUIRED: &str = "Add a passkey before creating a connection code.";

/// Recognize the server's bounded, specific enrollment requirement.
pub fn mesh_passkey_required(status: u16, bytes: &[u8]) -> bool {
    status == 409
        && bytes.len() <= 4096
        && serde_json::from_slice::<Value>(bytes)
            .ok()
            .is_some_and(|value| {
                value["error"].as_str()
                    == Some("conflict: Add a passkey before creating a connection code.")
            })
}

/// Native account JSON interface, shared by Windows, Linux, Apple and Android.
///
/// The operation field selects the existing meshNative, invitation, passkey,
/// session, image or lifecycle operation. meshRequest takes method, url, optional
/// JSON body, a protected mesh session and the configured relayAllowlist.
/// meshMediaProxyStart returns an in-process id and literal-loopback base;
/// its owner must call meshMediaProxyStop with that id when playback ends.
///
/// Passwords are passed only to the current Options call. They never enter a
/// returned journal, a retry receipt or a durable connection profile.
pub fn call(value: &Value) -> Result<Value> {
    if serde_json::to_vec(value)
        .map_err(|_| err("Invalid account request."))?
        .len()
        > INPUT_MAX
    {
        return Err(err("This account request exceeds the app limit."));
    }
    let operation = text(value, "operation")?;
    let result = match operation {
        "meshNativeCreate"
        | "meshNativeInspect"
        | "meshNativeRequestAccess"
        | "meshNativeApprovalStatus"
        | "meshNativeStep"
        | "meshNativeCallback"
        | "meshNativePasskeyOptions"
        | "meshNativeCredential"
        | "meshNativeSession" => mesh_native::call(value, operation),
        "meshApprovalReturnPrepare"
        | "meshApprovalReturnListen"
        | "meshApprovalReturnStatus"
        | "meshApprovalReturnPersisted"
        | "meshApprovalReturnDeliver"
        | "meshApprovalReturnCancel" => mesh_approval_return::call(value, operation),
        "meshInviteDecode" | "meshInviteQr" | "meshApprovalRequestCreate" => {
            mesh_onboarding::call(value, operation)
        }
        "bluefinQr" => mesh_onboarding::qr(value),
        "meshBrowserValidate" | "meshBrowserCallback" => mesh_browser::call(value, operation),
        "meshRequest" => {
            let target = Url::parse(text(value, "url")?)
                .map_err(|_| err("The requested resource is invalid."))?;
            let method = text(value, "method")?;
            if !matches!(method, "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE") {
                return Err(err("Unsupported account request method."));
            }
            request(
                value,
                method,
                &target,
                value.get("body").filter(|body| !body.is_null()).cloned(),
            )
        }
        "meshMediaProxyStart" => {
            let (id, base) = start_media_proxy(value)?;
            Ok(json!({"id": id, "base": base}))
        }
        "meshMediaProxyStop" => {
            let id = value["id"]
                .as_u64()
                .filter(|id| *id != 0)
                .ok_or_else(|| err("Invalid media owner."))?;
            stop_media_proxy(id)?;
            Ok(Value::Null)
        }
        "meshSessionAdmit"
        | "meshSessionOwner"
        | "meshRequestIdCreate"
        | "meshServerIdentity"
        | "meshRevoke"
        | "meshIdentityCreate"
        | "meshDeviceEnroll"
        | "meshDeviceEnrollResolve"
        | "meshDeviceEnrollRejectionValidate"
        | "meshBegin"
        | "meshPasskeyOptions"
        | "meshPasskeyRequestValidate"
        | "meshPasskeyCredentialValidate"
        | "meshFinishPrepare"
        | "meshFinish"
        | "meshFinishRejectionValidate"
        | "meshStatus"
        | "meshImage"
        | "meshCloseResources"
        | "meshSuspendResources"
        | "meshNetworkChanged"
        | "meshWarmConnection" => mesh_connection::call(value, operation),
        _ => Err(err("Unsupported native account operation.")),
    }?;
    let response_limit = if operation == "meshRequest" {
        value
            .get("url")
            .and_then(Value::as_str)
            .and_then(|url| Url::parse(url).ok())
            .filter(|url| url.query().is_none())
            .map(|url| {
                mesh_connection::response_limit(value["method"].as_str().unwrap_or(""), url.path())
            })
            .unwrap_or(RESPONSE_MAX)
    } else {
        RESPONSE_MAX
    };
    if serde_json::to_vec(&result)
        .map_err(|_| err("Invalid account response."))?
        .len()
        > response_limit
    {
        return Err(err("This account response exceeds the app limit."));
    }
    Ok(result)
}

/// Decode exactly one currently valid Bluefin invitation from a bounded QR image.
pub fn decode_image(bytes: &[u8]) -> Result<Value> {
    mesh_onboarding::image(bytes)
}

/// Fence existing request generations, stop media owners and close PQ endpoints.
pub use mesh_connection::close_resources;
/// Send a JSON API request through the protected session's pinned PQ channel.
pub use mesh_connection::request;
/// Send a JSON API request with bounded conditional headers and return its ETag.
pub use mesh_connection::request_with_headers;

/// Notify existing endpoint owners that OS connectivity or foreground state changed.
pub fn network_changed() -> Result<usize> {
    Ok(mesh_connection::runtime()?.block_on(mesh_connection::pool::network_changed()))
}

/// Start a bounded literal-loopback decoder bridge for one protected PQ session.
///
/// The returned address contains a fresh random process capability. The bridge
/// accepts only admitted media paths, exact Host, and GET/HEAD without browser
/// credentials. Remote bytes always come from the captured pinned PQ connection.
pub fn start_media_proxy(value: &Value) -> Result<(u64, String)> {
    mesh_proxy::start(mesh_connection::Config::from_request(value)?)
}

/// Stop a decoder bridge, cancel pending readers and release its local listener.
pub fn stop_media_proxy(id: u64) -> Result<()> {
    mesh_proxy::stop(id)
}

/// One validated account owner with a captured process generation.
///
/// Keep this with the application's active session. Queued API, image, health and
/// media work cannot capture a newer generation after sign-out closes resources.
#[derive(Clone)]
pub struct SessionConnection {
    config: mesh_connection::Config,
    access: SessionAccess,
}
#[derive(Clone)]
enum SessionAccess {
    Account,
    PlaybackCleanup {
        encoding: Option<Url>,
        live: Option<Url>,
    },
}
impl SessionConnection {
    /// Admit a validated active credential during explicit restore or adoption.
    /// A retired grant cannot be admitted again until a new app process starts.
    pub fn new(value: &Value) -> Result<Self> {
        Ok(Self::captured(mesh_connection::Config::admit(value)?))
    }
    /// Restore only the process owner captured before deferred request dispatch.
    /// Missing, substituted or retired stamps never admit a credential implicitly.
    pub fn from_request(value: &Value) -> Result<Self> {
        Ok(Self::captured(mesh_connection::Config::from_request(
            value,
        )?))
    }
    fn captured(config: mesh_connection::Config) -> Self {
        Self {
            config,
            access: SessionAccess::Account,
        }
    }
    /// The pinned session's logical origin; it is never a remote HTTP transport.
    pub fn origin(&self) -> &Url {
        &self.config.origin
    }
    fn require_account(&self) -> Result<()> {
        if matches!(self.access, SessionAccess::Account) {
            Ok(())
        } else {
            Err(err(
                "Playback cleanup cannot open an account or media resource.",
            ))
        }
    }
    /// An internal adapter capability for the exact persisted playback receipt.
    /// It can only stop that encoding or close that live stream. No JSON flag or
    /// caller-supplied generation can turn this into ordinary account authority.
    #[doc(hidden)]
    pub fn for_playback_cleanup(value: &Value) -> Result<Self> {
        fn identifier(value: &Value, key: &str) -> Result<String> {
            let text = text(value, key)?;
            if text.len() > 128
                || !text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            {
                return Err(err("Invalid playback cleanup identity."));
            }
            Ok(text.to_owned())
        }
        let config = mesh_connection::Config::for_retirement(value)?;
        let device = identifier(value, "deviceId")?;
        let session = identifier(value, "playSessionId")?;
        let method = text(value, "playMethod")?;
        if !matches!(method, "DirectPlay" | "DirectStream" | "Transcode") {
            return Err(err("Invalid playback cleanup method."));
        }
        let encoding = if method == "Transcode" {
            let mut url = config
                .origin
                .join("Videos/ActiveEncodings")
                .map_err(|_| err("Invalid cleanup route."))?;
            url.query_pairs_mut()
                .append_pair("deviceId", &device)
                .append_pair("playSessionId", &session);
            Some(url)
        } else {
            None
        };
        let live = if value["liveStreamId"].is_null() || value["liveStreamId"] == "" {
            None
        } else {
            let mut url = config
                .origin
                .join("LiveStreams/Close")
                .map_err(|_| err("Invalid cleanup route."))?;
            url.query_pairs_mut()
                .append_pair("liveStreamId", &identifier(value, "liveStreamId")?);
            Some(url)
        };
        Ok(Self {
            config,
            access: SessionAccess::PlaybackCleanup { encoding, live },
        })
    }
    /// Send one bounded JSON request using this original account generation.
    pub fn request(&self, method: &str, target: &Url, body: Option<Value>) -> Result<Value> {
        self.request_with_headers("", method, target, body, Vec::new())
            .map(|(value, _)| value)
    }
    /// Send conditional headers without reconstructing the owner or its generation.
    /// The operation name only selects the existing bounded invitation error.
    pub fn request_with_headers(
        &self,
        operation: &str,
        method: &str,
        target: &Url,
        body: Option<Value>,
        headers: Vec<(String, String)>,
    ) -> Result<(Value, Option<String>)> {
        if let SessionAccess::PlaybackCleanup { encoding, live } = &self.access {
            let exact = method == "DELETE" && encoding.as_ref() == Some(target)
                || method == "POST" && live.as_ref() == Some(target);
            if !exact || body.is_some() || !headers.is_empty() {
                return Err(err("Playback cleanup cannot perform this account request."));
            }
        }
        mesh_connection::request_captured(
            &json!({"operation":operation}),
            &self.config,
            method,
            target,
            body,
            headers,
        )
    }
    /// Fetch bounded image bytes using the same protected account owner.
    pub fn image(&self, target: &Url) -> Result<Vec<u8>> {
        let (status, bytes) = self.image_with_status(target)?;
        if status != 200 {
            return Err(err("The mesh image is unavailable."));
        }
        Ok(bytes)
    }
    /// Preserve authoritative status for bounded artwork cache decisions.
    pub fn image_with_status(&self, target: &Url) -> Result<(u16, Vec<u8>)> {
        self.require_account()?;
        let path = self.config.path(target)?;
        if !mesh_proxy::media_path(&path) {
            return Err(err("Unsupported mesh image route."));
        }
        let response = mesh_connection::runtime()?.block_on(mesh_connection::fetch(
            &Value::Null,
            &self.config,
            "GET",
            &path,
            &[],
            None,
            true,
        ))?;
        if response.status != 200 {
            return Ok((response.status, Vec::new()));
        }
        if response.bytes.len() > 5 * 1024 * 1024 {
            return Ok((413, Vec::new()));
        }
        if !response.mime.starts_with("image/") {
            return Ok((415, Vec::new()));
        }
        Ok((200, response.bytes))
    }
    /// Probe this account's pinned channel without replaying a mutation.
    pub fn health(&self) -> Result<Value> {
        self.require_account()?;
        let result = mesh_connection::runtime()?.block_on(mesh_connection::fetch_bounded(
            &self.config,
            "GET",
            "/System/Ping",
            &[],
            None,
            false,
            std::time::Duration::from_secs(10),
        ));
        Ok(match result {
            Ok(response) if response.status == 200 => {
                json!({"connected":true,"retryable":false,"reason":"ready"})
            }
            Ok(response) => json!({"connected":false,"retryable":response.status>=500,
                "reason":if response.status==401||response.status==403{"authorization"}else{"server"}}),
            Err(failure) => {
                json!({"connected":false,"retryable":failure.retryable(),"reason":failure.reason()})
            }
        })
    }
    /// Create a decoder route that retains this original owner generation.
    pub fn media_proxy(&self) -> Result<MediaProxy> {
        self.require_account()?;
        MediaProxy::from_config(self.config.clone())
    }
    /// An exact TV-lease decoder. A bounded response uses chunked local HTTP
    /// and fails without its terminator if the pinned server exceeds the bound.
    pub fn tv_media_proxy(
        &self,
        resource: &Url,
        response_limit: Option<usize>,
    ) -> Result<MediaProxy> {
        self.require_account()?;
        let path = self.config.path(resource)?;
        let prefix = mesh_proxy::tv_prefix(&path)?;
        let (id, base) = mesh_proxy::start_tv(self.config.clone(), &path, response_limit)?;
        Ok(MediaProxy {
            id,
            base,
            config: self.config.clone(),
            prefix: Some(prefix),
        })
    }
}

/// An application-owned local decoder route. Drop stops its listener and readers.
///
/// This guard never stores a bearer credential or grants a remote HTTP fallback.
pub struct MediaProxy {
    prefix: Option<String>,
    id: u64,
    base: String,
    config: mesh_connection::Config,
}

impl MediaProxy {
    /// Start one bridge tied to the current session and endpoint generation.
    pub fn start(value: &Value) -> Result<Self> {
        Self::from_config(mesh_connection::Config::from_request(value)?)
    }
    fn from_config(config: mesh_connection::Config) -> Result<Self> {
        let (id, base) = mesh_proxy::start(config.clone())?;
        Ok(Self {
            id,
            base,
            config,
            prefix: None,
        })
    }

    /// Literal-loopback capability prefix, valid only while this guard is alive.
    /// Decoder adapters may use it behind their own item and manifest checks.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Map an admitted same-session media resource to the owned decoder route.
    pub fn url(&self, resource: &Url) -> Result<Url> {
        let path = self.config.path(resource)?;
        if !mesh_proxy::media_path(&path)
            || self
                .prefix
                .as_ref()
                .is_some_and(|prefix| !path.starts_with(prefix))
        {
            return Err(err("Unsupported mesh media route."));
        }
        Url::parse(&format!("{}{path}", self.base))
            .map_err(|_| err("The local media route is invalid."))
    }

    /// Stop the bridge explicitly and report cleanup failures.
    pub fn close(mut self) -> Result<()> {
        let result = stop_media_proxy(self.id);
        if result.is_ok() {
            self.id = 0;
        }
        result
    }
}

impl Drop for MediaProxy {
    fn drop(&mut self) {
        if self.id != 0 {
            let _ = stop_media_proxy(self.id);
        }
    }
}

/// Compatibility exports for existing native app modules during shared-core adoption.
///
/// New adapters use call, request and MediaProxy. These exports retain the
/// existing Apple/Android composition points without copying their state machine.
#[doc(hidden)]
pub mod compat {
    pub use super::mesh_browser::call as browser_call;
    pub use super::mesh_connection::{
        Config, address, bytes32, call as connection_call, hex, identity, policy, runtime,
        server_identity,
    };
    pub use super::mesh_native::call as native_call;
    pub use super::mesh_onboarding::{call as invite_call, image as invite_image, qr as invite_qr};
    pub use super::mesh_proxy::{start as proxy_start, stop as proxy_stop};
}
