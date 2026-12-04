//! Bluefin native client core. Upstream attribution and GPL license remain at repository root.
use reqwest::{blocking::Client, Method};
use serde_json::{json, Value};
use std::{
    ffi::{c_char, CString},
    io::Read,
    sync::{
        atomic::{AtomicUsize, Ordering},
        OnceLock,
    },
    time::Duration,
};
use url::Url;
mod catalog_library;
mod client_platform;
mod connected_library_device;
mod discovery;
mod free_libraries;
mod home;
mod home_assistant;
mod iroh_transport;
mod karaoke;
mod local_assistance;
mod mesh_browser;
mod mesh_connection;
mod mesh_device_link;
mod mesh_discovery;
mod mesh_native;
mod mesh_onboarding;
mod mesh_protocols;
mod music_assistant;
mod music_library;
mod music_services;
mod native_server;
mod native_video;
mod offline;
mod owned_music;
mod peer_storage;
mod peer_storage_custody;
mod playback_resources;
mod premium;
#[cfg(feature = "iroh-probe")]
mod probe;
mod public_access;
mod public_catalog;
mod public_lyrics;
mod public_music;
mod public_progress;
mod room_projection;
mod room_requests;
mod search;
mod sports;
mod stream;
mod trailers;
mod youtube;
/// Portable scheduling seam for a future authenticated Apple room adapter.
/// These types carry no transport, credentials, or media authorization.
pub use bluefin_sync_play as sync_play;
const INPUT_MAX: usize = 65536;
const MUSIC_INPUT_MAX: usize = bluefin_contract::music_services::MAX_REQUEST_BYTES;
const LIBRARY_INPUT_MAX: usize = bluefin_contract::unified_music::MAX_REQUEST_BYTES;
const RESPONSE_MAX: usize = 8 * 1024 * 1024;
/// A full device snapshot can contain a 4 MiB verified file plus bounded grants.
/// Other native operations retain their existing response ceiling.
pub fn response_size_limit(operation: &str) -> usize {
    if operation == "connectedLibraryDevice" {
        16 * 1024 * 1024
    } else {
        RESPONSE_MAX
    }
}
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
static HTTP_CLIENT: OnceLock<Result<Client>> = OnceLock::new();
type Result<T> = std::result::Result<T, String>;
fn err(s: &str) -> String {
    s.to_owned()
}
fn text<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    let s = v
        .get(k)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("Missing or invalid {k}"))?;
    if s.is_empty() || s.len() > 4096 || s.chars().any(char::is_control) {
        return Err(format!("Invalid {k}"));
    }
    Ok(s)
}
fn local(host: &str) -> bool {
    host == "localhost"
        || host.ends_with(".local")
        || host.parse::<std::net::IpAddr>().is_ok_and(|ip| match ip {
            std::net::IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
            std::net::IpAddr::V6(ip) => {
                ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
            }
        })
}
fn server(v: &Value) -> Result<Url> {
    let s = text(v, "server")?;
    if s.contains('\\') {
        return Err(err("Invalid server URL"));
    }
    let mut u = Url::parse(s).map_err(|_| err("Invalid server URL"))?;
    let path = u.path().to_ascii_lowercase();
    if u.host_str().is_none()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
        || path.contains("%2e")
        || path.contains("%2f")
        || path.contains("%5c")
    {
        return Err(err(
            "Server URL must have no credentials, query, fragment or escaped path separators",
        ));
    }
    if u.scheme() != "https"
        && !(u.scheme() == "http"
            && v["allowLocalHttp"] == true
            && local(u.host_str().unwrap_or("").trim_matches(['[', ']'])))
    {
        return Err(err("HTTPS required; local HTTP requires allowLocalHttp"));
    }
    if !u.path().ends_with('/') {
        u.set_path(&format!("{}/", u.path()));
    }
    Ok(u)
}
struct Api<'a> {
    v: &'a Value,
    base: Url,
    client: Client,
    mesh: Option<bluefin_mesh_connect::account::SessionConnection>,
}
impl<'a> Api<'a> {
    fn new(v: &'a Value) -> Result<Self> {
        let mesh = v["mesh"]
            .is_object()
            .then(|| bluefin_mesh_connect::account::SessionConnection::from_request(v))
            .transpose()?;
        Self::with_mesh(v, mesh)
    }
    fn for_playback_cleanup(v: &'a Value) -> Result<Self> {
        let mesh = v["mesh"]
            .is_object()
            .then(|| bluefin_mesh_connect::account::SessionConnection::for_playback_cleanup(v))
            .transpose()?;
        Self::with_mesh(v, mesh)
    }
    fn with_mesh(
        v: &'a Value,
        mesh: Option<bluefin_mesh_connect::account::SessionConnection>,
    ) -> Result<Self> {
        client_platform::Platform::read(v)?;
        let base = if let Some(connection) = &mesh {
            connection.origin().clone()
        } else {
            server(v)?
        };
        let client = HTTP_CLIENT
            .get_or_init(|| {
                Client::builder()
                    .no_proxy()
                    .redirect(reqwest::redirect::Policy::none())
                    .connect_timeout(Duration::from_secs(5))
                    .timeout(Duration::from_secs(15))
                    .pool_idle_timeout(Duration::from_secs(30))
                    .pool_max_idle_per_host(3)
                    .build()
                    .map_err(|_| err("HTTP client unavailable"))
            })
            .as_ref()
            .map_err(Clone::clone)?
            .clone();
        Ok(Self {
            v,
            base,
            client,
            mesh,
        })
    }
    fn url(&self, parts: &[&str]) -> Result<Url> {
        let mut u = self.base.clone();
        {
            let mut p = u
                .path_segments_mut()
                .map_err(|_| err("Invalid server path"))?;
            p.pop_if_empty();
            for part in parts {
                if part.is_empty()
                    || *part == "."
                    || *part == ".."
                    || part.contains(['/', '\\', '%', '?', '#'])
                {
                    return Err(err("Invalid path identifier"));
                }
                p.push(part);
            }
        }
        Ok(u)
    }
    fn auth(&self, required: bool) -> Result<String> {
        let (client, platform, fallback) = client_platform::Platform::read(self.v)?.identity();
        let device = self
            .v
            .get("deviceId")
            .and_then(Value::as_str)
            .unwrap_or(fallback);
        if device.len() > 128
            || !device
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return Err(err("Invalid deviceId"));
        }
        let mut a = format!(
            "MediaBrowser Client=\"{client}\", Device=\"{platform}\", DeviceId=\"{device}\", Version=\"0.1.0\""
        );
        if required {
            let token = if self.v["mesh"].is_object() {
                "device-bound"
            } else {
                text(self.v, "token")?
            };
            if !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            {
                return Err(err("Invalid token"));
            }
            a.push_str(&format!(", Token=\"{token}\""));
        }
        Ok(a)
    }
    fn request(
        &self,
        method: Method,
        parts: &[&str],
        query: Vec<(&str, String)>,
        body: Option<Value>,
        auth: bool,
    ) -> Result<Value> {
        if let Some(connection) = &self.mesh {
            let mut target = self.url(parts)?;
            target.query_pairs_mut().extend_pairs(query);
            return connection
                .request_with_headers(
                    self.v["operation"].as_str().unwrap_or(""),
                    method.as_str(),
                    &target,
                    body,
                    Vec::new(),
                )
                .map(|(value, _)| value);
        }
        let invitation =
            method == Method::POST && parts == ["Bluefin", "Accounts", "Mesh", "Invite"];
        let mut r = self
            .client
            .request(method, self.url(parts)?)
            .header("Authorization", self.auth(auth)?)
            .query(&query);
        if let Some(b) = body {
            r = r.json(&b);
        }
        let response = r
            .send()
            .map_err(|_| err("Server request failed or timed out"))?;
        if invitation && response.status().as_u16() == 409 {
            // Only this documented legacy error may start enrollment. Never
            // display arbitrary server bodies or treat every conflict as setup.
            let mut bytes = Vec::new();
            if response.take(4097).read_to_end(&mut bytes).is_ok()
                && mesh_passkey_required(409, &bytes)
            {
                return Err(MESH_PASSKEY_REQUIRED.into());
            }
            return Err("Server returned HTTP 409".into());
        }
        response_json(response)
    }
    fn get(&self, p: &[&str], q: Vec<(&str, String)>) -> Result<Value> {
        self.request(Method::GET, p, q, None, true)
    }
    fn post(&self, p: &[&str], b: Value) -> Result<Value> {
        self.request(Method::POST, p, vec![], Some(b), true)
    }
    fn media_fetch(&self, target: Url) -> Result<(Url, Option<iroh_transport::Tunnel>)> {
        if !self.v["mesh"].is_object() {
            return Ok((target, None));
        }
        let tunnel = iroh_transport::Tunnel::from_request(self)?
            .ok_or_else(|| err("Mesh media is unavailable."))?;
        let local = tunnel.fetch_url(&target)?;
        Ok((local, Some(tunnel)))
    }
    fn cleanup_request(
        &self,
        method: Method,
        parts: &[&str],
        query: Vec<(&str, String)>,
    ) -> Result<()> {
        if let Some(connection) = &self.mesh {
            let mut target = self.url(parts)?;
            target.query_pairs_mut().extend_pairs(query);
            connection.request(method.as_str(), &target, None)?;
            return Ok(());
        }
        let response = self
            .client
            .request(method, self.url(parts)?)
            .header("Authorization", self.auth(true)?)
            .query(&query)
            .timeout(Duration::from_secs(3))
            .send()
            .map_err(|_| err("Playback cleanup request failed or timed out"))?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(format!(
                "Playback cleanup returned HTTP {}",
                response.status().as_u16()
            ))
        }
    }
}
use bluefin_mesh_connect::account::{mesh_passkey_required, MESH_PASSKEY_REQUIRED};
fn response_json(response: reqwest::blocking::Response) -> Result<Value> {
    if !response.status().is_success() {
        return Err(format!(
            "Server returned HTTP {}",
            response.status().as_u16()
        ));
    }
    if response
        .content_length()
        .is_some_and(|n| n > RESPONSE_MAX as u64)
    {
        return Err(err("Server response too large"));
    }
    let mut bytes = Vec::new();
    response
        .take(RESPONSE_MAX as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| err("Server response failed or timed out"))?;
    if bytes.len() > RESPONSE_MAX {
        return Err(err("Server response too large"));
    }
    if bytes.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&bytes).map_err(|_| err("Invalid server JSON"))
}
/// Account authority comes from the current authenticated session. A public
/// receiving-device request only selects the key that the issuer approves.
fn mesh_account_invite_body(v: &Value) -> Result<Value> {
    let lifetime = bluefin_mesh_connect::connect_window_seconds(v.get("lifetimeSeconds"))
        .map_err(|_| err("Choose a connection code duration between 30 seconds and 2 hours."))?;
    if let Some(code) = v.get("deviceRequest") {
        if v.get("deviceFingerprint").is_some() {
            return Err(err("Use one receiving-device request."));
        }
        let code = code
            .as_str()
            .ok_or_else(|| err("Invalid device request."))?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| err("The device clock is unavailable."))?
            .as_millis();
        let now = u64::try_from(now)
            .map_err(|_| err("The device clock is outside the supported range."))?;
        let request = bluefin_mesh_connect::DeviceApprovalRequest::parse_at(code, now)
            .map_err(|_| err("This device request is invalid or expired. Show a new code on the receiving device."))?;
        let code = request
            .to_code()
            .map_err(|_| err("Invalid device request."))?;
        let remaining = (request.expires_at_unix_ms - now)
            .div_ceil(1_000)
            .clamp(30, bluefin_mesh_connect::MAX_CONNECT_WINDOW_SECONDS);
        return Ok(json!({"intent":"device_approval","deviceRequest":code,
            "lifetimeSeconds":remaining,"includeImages":false}));
    }
    if let Some(fingerprint) = v.get("deviceFingerprint") {
        let fingerprint = fingerprint
            .as_str()
            .ok_or_else(|| err("Invalid device fingerprint."))?;
        if mesh_connection::bytes32(fingerprint)? == [0; 32] {
            return Err(err("Invalid device fingerprint."));
        }
        return Ok(
            json!({"intent":"device_approval","deviceFingerprint":fingerprint,
            "lifetimeSeconds":lifetime,"includeImages":false}),
        );
    }
    Ok(json!({"intent":"device_connect","lifetimeSeconds":lifetime,"includeImages":false}))
}

fn count(v: &Value, k: &str, default: u64, max: u64) -> Result<u64> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(default),
        Some(x) => x
            .as_u64()
            .filter(|n| *n <= max)
            .ok_or_else(|| format!("Invalid {k}")),
    }
}
fn index(v: &Value, k: &str) -> Result<Option<i64>> {
    v.get(k)
        .filter(|v| !v.is_null())
        .map(|x| {
            x.as_i64()
                .filter(|n| (-1..=128).contains(n))
                .ok_or_else(|| format!("Invalid {k}"))
        })
        .transpose()
}
fn profile() -> Value {
    json!({"Name":"Bluefin Apple conservative SDR", "MaxStreamingBitrate":20000000,
    "DirectPlayProfiles":[{"Container":"mp4,m4v","Type":"Video","VideoCodec":"h264","AudioCodec":"aac,ac3,eac3"},{"Container":"mp3,aac,m4a,mp4,flac,wav,aiff","Type":"Audio","AudioCodec":"mp3,aac,flac,alac,pcm_s16le,pcm_s24le,pcm_s32le,pcm_s16be,pcm_s24be,pcm_s32be"}],
    "TranscodingProfiles":[{"Container":"ts","Type":"Video","Protocol":"hls","VideoCodec":"h264","AudioCodec":"aac","MaxAudioChannels":"2","MinSegments":2,"BreakOnNonKeyFrames":false},{"Container":"ts","Type":"Audio","Protocol":"hls","AudioCodec":"aac","MaxAudioChannels":"2"}],
    "CodecProfiles":[{"Type":"Video","Codec":"h264","Conditions":[{"Condition":"EqualsAny","Property":"VideoProfile","Value":"high|main|baseline|constrained baseline","IsRequired":true},{"Condition":"LessThanEqual","Property":"VideoLevel","Value":"41","IsRequired":true},{"Condition":"EqualsAny","Property":"VideoRangeType","Value":"SDR","IsRequired":true},{"Condition":"LessThanEqual","Property":"VideoBitDepth","Value":"8","IsRequired":true},{"Condition":"LessThanEqual","Property":"Width","Value":"1920","IsRequired":true},{"Condition":"LessThanEqual","Property":"Height","Value":"1080","IsRequired":true}]}]})
}
fn playback_bitrate(v: &Value) -> Result<u64> {
    let quality = match v.get("quality").filter(|value| !value.is_null()) {
        None => "automatic",
        Some(value) => value
            .as_str()
            .ok_or_else(|| err("Invalid playback quality"))?,
    };
    match quality {
        "automatic" => Ok(80_000_000),
        "original" => Ok(200_000_000),
        "balanced" => Ok(12_000_000),
        "dataSaver" => Ok(3_000_000),
        _ => Err(err("Invalid playback quality")),
    }
}
fn selected_source(v: &Value) -> Result<Option<&str>> {
    v.get("mediaSourceId")
        .filter(|value| !value.is_null())
        .map(|_| text(v, "mediaSourceId"))
        .transpose()
}
fn native_audio(source: &Value) -> bool {
    source["SupportsDirectPlay"] == true
        && matches!(
            source["Container"].as_str(),
            Some("mp3" | "aac" | "m4a" | "mp4" | "flac" | "wav" | "aiff")
        )
        && source["MediaStreams"].as_array().is_some_and(|streams| {
            streams.iter().any(|s| s["Type"] == "Audio")
                && !streams.iter().any(|s| s["Type"] == "Video")
                && streams.iter().filter(|s| s["Type"] == "Audio").all(|s| {
                    matches!(
                        s["Codec"].as_str(),
                        Some(
                            "mp3"
                                | "aac"
                                | "flac"
                                | "alac"
                                | "pcm_s16le"
                                | "pcm_s24le"
                                | "pcm_s32le"
                                | "pcm_s16be"
                                | "pcm_s24be"
                                | "pcm_s32be"
                        )
                    )
                })
        })
}
fn playback_url(base: &Url, raw: &str) -> Result<Url> {
    if raw.len() > 16384 || raw.contains('\\') || raw.chars().any(char::is_control) {
        return Err(err("Invalid playback URL"));
    }
    let u = base.join(raw).map_err(|_| err("Invalid playback URL"))?;
    if u.origin() != base.origin()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.fragment().is_some()
    {
        return Err(err(
            "Playback URL must use server origin without credentials",
        ));
    }
    Ok(u)
}
fn playback(api: &Api<'_>) -> Result<Value> {
    let v = api.v;
    let item = text(v, "itemId")?;
    let user = text(v, "userId")?;
    let ticks = count(v, "startTicks", 0, i64::MAX as u64)?;
    let audio = index(v, "audioStreamIndex")?;
    let subtitle = index(v, "subtitleStreamIndex")?;
    let bitrate = playback_bitrate(v)?;
    let mut device_profile = client_platform::VideoCapabilities::read(v)?.profile();
    device_profile["MaxStreamingBitrate"] = json!(bitrate);
    let server_start_ticks = if v["fullVideoTimeline"] == true && v["mediaType"] == "Video" {
        0
    } else {
        ticks
    };
    let b = json!({"UserId":user,"MediaSourceId":selected_source(v)?,"MaxStreamingBitrate":bitrate,"StartTimeTicks":server_start_ticks,"AudioStreamIndex":audio,"SubtitleStreamIndex":subtitle,"IsPlayback":true,"AutoOpenLiveStream":true,"EnableDirectPlay":audio.is_none_or(|index| index < 0) && subtitle.is_none_or(|index| index < 0),"EnableDirectStream":false,"EnableTranscoding":true,"DeviceProfile":device_profile});
    let info = api.post(&["Items", item, "PlaybackInfo"], b)?;
    let result = plan_playback(api, &info);
    if let Err(error) = &result {
        if release_prepared(api, &info).is_err() {
            return Err(format!("{error}; playback cleanup could not be confirmed"));
        }
    }
    result
}
fn release_prepared(api: &Api<'_>, info: &Value) -> Result<()> {
    let mut failure = None;
    let mut closed = std::collections::HashSet::new();
    for source in info["MediaSources"].as_array().into_iter().flatten() {
        if let Some(id) = source["LiveStreamId"].as_str().filter(|id| !id.is_empty()) {
            if closed.insert(id) {
                if closed.len() > 16 {
                    failure.get_or_insert(err("Too many opened live sources; cleanup incomplete"));
                    break;
                }
                if let Err(error) = api.cleanup_request(
                    Method::POST,
                    &["LiveStreams", "Close"],
                    vec![("liveStreamId", id.into())],
                ) {
                    failure.get_or_insert(error);
                }
            }
        }
    }
    if info["MediaSources"]
        .as_array()
        .is_some_and(|sources| sources.iter().any(|s| s["TranscodingUrl"].is_string()))
    {
        if let Some(session) = info["PlaySessionId"].as_str() {
            let device = api.v["deviceId"].as_str().unwrap_or("bluefin-apple");
            if let Err(error) = api.cleanup_request(
                Method::DELETE,
                &["Videos", "ActiveEncodings"],
                vec![
                    ("deviceId", device.into()),
                    ("playSessionId", session.into()),
                ],
            ) {
                failure.get_or_insert(error);
            }
        }
    }
    failure.map_or(Ok(()), Err)
}
fn plan_playback(api: &Api<'_>, info: &Value) -> Result<Value> {
    let v = api.v;
    let capabilities = client_platform::VideoCapabilities::read(v)?;
    let item = text(v, "itemId")?;
    let ticks = count(v, "startTicks", 0, i64::MAX as u64)?;
    let audio = index(v, "audioStreamIndex")?;
    let subtitle = index(v, "subtitleStreamIndex")?;
    let is_audio = v["mediaType"] == "Audio";
    let selected_source = selected_source(v)?;
    let bitrate = playback_bitrate(v)?;
    if info.get("ErrorCode").is_some_and(|x| !x.is_null()) {
        return Err(err("Server could not prepare playback"));
    }
    text(info, "PlaySessionId")?;
    let mut sources = info["MediaSources"]
        .as_array()
        .ok_or_else(|| err("No playback sources"))?
        .iter()
        .collect::<Vec<_>>();
    if is_audio {
        sources.sort_by_key(|source| !client_platform::audio(v, source).unwrap_or(false));
    }
    for source in sources {
        let id = source["Id"]
            .as_str()
            .ok_or_else(|| err("Missing media source ID"))?;
        if selected_source.is_some_and(|selected| selected != id) {
            continue;
        }
        let transcode = source["TranscodingUrl"].as_str();
        let streams = source["MediaStreams"].as_array();
        let direct = source["SupportsDirectPlay"] == true
            && audio.is_none_or(|index| index < 0)
            && source["Bitrate"]
                .as_u64()
                .is_none_or(|value| value <= bitrate)
            && (!matches!(v["quality"].as_str(), Some("balanced" | "dataSaver"))
                || source["Bitrate"].is_u64())
            && matches!(source["Container"].as_str(), Some("mp4" | "m4v"))
            && streams.is_some_and(|s| {
                s.iter().any(|s| capabilities.accepts(s))
                    && s.iter()
                        .filter(|s| s["Type"] == "Audio")
                        .all(|s| capabilities.accepts_audio(s))
            })
            && subtitle.unwrap_or(-1) == -1;
        let audio_direct =
            is_audio && client_platform::audio(v, source)? && audio.is_none_or(|index| index < 0);
        let (mut url, uses_transcode) = if is_audio {
            if !streams.is_some_and(|ss| {
                ss.iter().any(|s| s["Type"] == "Audio") && !ss.iter().any(|s| s["Type"] == "Video")
            }) {
                continue;
            }
            if audio_direct {
                let extension = format!("stream.{}", source["Container"].as_str().unwrap_or("aac"));
                let mut u = api.url(&["Audio", item, &extension])?;
                u.query_pairs_mut()
                    .append_pair("Static", "true")
                    .append_pair("MediaSourceId", id);
                (u, false)
            } else if let Some(raw) = transcode {
                (playback_url(&api.base, raw)?, true)
            } else {
                continue; // No validated audio plan; do not create a second universal session.
            }
        } else if direct {
            let mut u = api.url(&["Videos", item, "stream.mp4"])?;
            u.query_pairs_mut()
                .append_pair("Static", "true")
                .append_pair("MediaSourceId", id);
            (u, false)
        } else if let Some(raw) = transcode {
            (playback_url(&api.base, raw)?, true)
        } else {
            continue;
        };
        // Credentials travel only in a header. Preserve other server-generated stream parameters.
        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .filter(|(k, _)| !stream::credential(k))
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        url.set_query(None);
        if !pairs.is_empty() {
            url.query_pairs_mut().extend_pairs(pairs);
        }
        let prefix = api
            .url(&[if is_audio { "Audio" } else { "Videos" }, item])?
            .path()
            .to_owned()
            + "/";
        let hls = uses_transcode && url.path().ends_with(".m3u8");
        let offset = if hls {
            url.query_pairs()
                .find(|(k, _)| k.eq_ignore_ascii_case("StartTimeTicks"))
                .map(|(_, v)| v.parse::<u64>().map_err(|_| err("Invalid HLS offset")))
                .transpose()?
                .unwrap_or(0)
        } else {
            0
        };
        let (proxy_id, local_url) = stream::start_with_transport(
            url.clone(),
            prefix,
            api.auth(true)?,
            iroh_transport::Tunnel::from_request(api)?,
        )?;
        let mut result = json!({"playbackInfo":info,"source":source,"url":local_url,"remoteUrl":url.as_str(),"headers":{},"proxyId":proxy_id,"playSessionId":info["PlaySessionId"],"mediaSourceId":id,"startTicks":ticks,"startOffsetTicks":offset,"playMethod":if uses_transcode {"Transcode"} else {"DirectPlay"},"audioStreamIndex":audio,"subtitleStreamIndex":subtitle});
        result["nativeProbeRequired"] = json!(
            !uses_transcode
                && !is_audio
                && streams.is_some_and(|ss| ss
                    .iter()
                    .any(|s| s["Type"] == "Video" && capabilities.requires_probe(s)))
        );
        if result.to_string().len() > RESPONSE_MAX - 64 {
            stream::stop(&proxy_id)?;
            return Err(err("Playback metadata too large"));
        }
        if let Err(error) = playback_resources::register(api, &result) {
            stream::stop(&proxy_id)?;
            return Err(error);
        }
        return Ok(result);
    }
    Err(err("No supported native playback source"))
}
/// JSON interface, also useful for non-FFI hosts. Synchronous and bounded.
pub fn call(v: &Value) -> Result<Value> {
    let op = text(v, "operation")?;
    if op == "connectedLibraryDevice" {
        return connected_library_device::call(v);
    }
    if matches!(
        op,
        "meshProtocolsStart"
            | "meshProtocolsPeers"
            | "meshProtocolsJoin"
            | "meshProtocolsLeave"
            | "meshProtocolsStatus"
            | "meshProtocolsEvents"
            | "meshProtocolsNotify"
            | "meshProtocolsImport"
            | "meshProtocolsGrant"
            | "meshProtocolsFetch"
            | "meshProtocolsRevoke"
            | "meshProtocolsRevokePeer"
            | "meshProtocolsNetworkChanged"
            | "meshProtocolsStop"
            | "meshProtocolsLanAdvertise"
            | "meshProtocolsLanProbe"
            | "meshProtocolsLanProbeDarwin"
    ) {
        return mesh_protocols::call(v, op);
    }
    if matches!(
        op,
        "youtubePublicPrepare"
            | "youtubePublicEligibility"
            | "youtubePublicSourcePrepare"
            | "youtubePublicBrowse"
    ) {
        return youtube::public_call(v, op);
    }
    if matches!(
        op,
        "freeLibrarySources"
            | "freeLibraryResource"
            | "externalSourceResource"
            | "freeLibraryBrowse"
            | "freeLibraryPlan"
            | "freeLibraryCancel"
            | "externalSourceInspect"
            | "externalSourceBrowse"
            | "externalSourcePlan"
            | "publicLiveGuide"
            | "publicLiveDirectoryBrowse"
            | "publicLiveDirectoryPlan"
    ) {
        return free_libraries::dispatch(v);
    }
    if matches!(op, "publicLiveChannels" | "publicLiveChannel") {
        return bluefin_catalog::public_live::dispatch(v).map_err(str::to_owned);
    }
    if matches!(
        op,
        "musicServicesMatch" | "musicServicesAdditions" | "musicServicesImport"
    ) {
        return music_services::call(v, op);
    }
    if matches!(
        op,
        "musicLibraryReplace"
            | "musicLibraryPage"
            | "musicLibrarySearch"
            | "musicLibraryRecommend"
            | "musicLibraryClear"
    ) {
        return music_library::call(v, op);
    }
    if op == "syncPlay" {
        return room_requests::call(v);
    }
    if op == "syncPlayProjection" {
        return room_projection::call(v);
    }
    if op == "publicTvSearch" {
        return public_catalog::public_tv_search(v);
    }
    if op == "publicFilmSearch" {
        return public_catalog::public_film_search(v);
    }
    if matches!(
        op,
        "publicSportsScoreboard"
            | "publicSportsTeams"
            | "publicSportsEvent"
            | "publicSportsStandings"
            | "publicSportsDirectory"
            | "publicSportsCompetitionInfo"
            | "publicSportsCompetition"
            | "publicSportsEventContests"
            | "publicSportsContest"
    ) {
        return sports::public_read(v);
    }
    if op == "publicSportsFollowedForeground" {
        return sports::foreground_followed(v);
    }
    if op == "publicAppleMusicChart" {
        return public_catalog::apple_music_chart(v);
    }
    if op == "publicCatalogOffers" {
        return public_access::offers(v);
    }
    if op == "publicCatalogCountries" {
        return public_access::countries(v);
    }
    if op == "publicMusicSearch" {
        return public_music::search(v);
    }
    if op == "publicMusicDetail" {
        return public_music::detail(v);
    }
    if op == "publicLyrics" {
        return public_lyrics::lookup(v);
    }
    if op == "publicTitleSources" {
        return public_catalog::public_title_sources(v);
    }
    if op == "publicHostedCatalogSearch" {
        return public_catalog::hosted_search(v);
    }
    if matches!(
        op,
        "publicHostedCatalogOffers" | "publicHostedCatalogProviders"
    ) {
        return public_catalog::regional_access(v, op == "publicHostedCatalogOffers");
    }
    if matches!(
        op,
        "peerMediaRecipient"
            | "peerMediaShare"
            | "peerMediaShares"
            | "peerMediaRevoke"
            | "peerMediaRevokePeer"
            | "peerMediaOpen"
            | "peerMediaRead"
            | "peerMediaClose"
    ) {
        return owned_music::peer_media::call(v, op);
    }
    if matches!(
        op,
        "peerStorageIssue"
            | "peerStorageOffers"
            | "peerStorageRevokePeer"
            | "peerStorageExchange"
            | "peerStorageStop"
    ) {
        return peer_storage::call(v, op);
    }
    if matches!(
        op,
        "ownedLibraryList"
            | "ownedLibraryImport"
            | "ownedLibraryRemove"
            | "ownedLibraryQueue"
            | "ownedLibrarySelect"
            | "ownedLibraryAdvance"
            | "ownedLibraryPlay"
            | "ownedLibrarySearch"
    ) {
        return owned_music::call(v, op);
    }
    if matches!(
        op,
        "localAssistPrepare" | "localAssistComplete" | "localAssistCancel"
    ) {
        return local_assistance::call(v, op);
    }
    if matches!(op, "meshBrowserValidate" | "meshBrowserCallback") {
        return mesh_browser::call(v, op);
    }
    if matches!(
        op,
        "meshNativeCreate"
            | "meshNativeInspect"
            | "meshNativeRequestAccess"
            | "meshNativeApprovalStatus"
            | "meshNativeStep"
            | "meshNativeCallback"
            | "meshNativePasskeyOptions"
            | "meshNativeCredential"
            | "meshNativeSession"
    ) {
        return mesh_native::call(v, op);
    }
    if matches!(
        op,
        "meshApprovalReturnPrepare"
            | "meshApprovalReturnListen"
            | "meshApprovalReturnStatus"
            | "meshApprovalReturnPersisted"
            | "meshApprovalReturnDeliver"
            | "meshApprovalReturnCancel"
    ) {
        return bluefin_mesh_connect::account::call(v);
    }
    if matches!(op, "meshLanDecode" | "meshLanRefresh") {
        return mesh_discovery::call(v, op);
    }
    if matches!(
        op,
        "meshRequestIdCreate"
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
            | "meshSessionAdmit"
            | "meshSessionOwner"
            | "meshCloseResources"
            | "meshSuspendResources"
            | "meshNetworkChanged"
            | "meshWarmConnection"
    ) {
        return mesh_connection::call(v, op);
    }
    if matches!(
        op,
        "meshDeviceLinkPublicIdentity"
            | "meshDeviceLinkIssue"
            | "meshDeviceLinkStatus"
            | "meshDeviceLinkRetire"
            | "meshDeviceLinkClaimPrepare"
            | "meshDeviceLinkClaimConfirm"
            | "meshDeviceLinkClaimAcknowledge"
    ) {
        return mesh_device_link::call(v, op);
    }
    if op == "bluefinQr" {
        return mesh_onboarding::qr(v);
    }
    if matches!(
        op,
        "meshInviteDecode" | "meshInviteQr" | "meshApprovalRequestCreate"
    ) {
        return mesh_onboarding::call(v, op);
    }
    if op == "androidSupport" {
        let implemented = cfg!(target_os = "android");
        return Ok(
            json!({"schemaVersion":1,"clientIdentity":"Bluefin Android","media3Profiles":implemented,"scopedStorage":implemented,"signOutCleanup":implemented,"meshOnboarding":implemented}),
        );
    }
    if op == "androidSignOut" {
        if client_platform::Platform::read(v)? != client_platform::Platform::Android {
            return Err(err("Android cleanup requires Android identity"));
        }
        playback_resources::restore(v)?;
        let (streams, released) = playback_resources::retire(v).unwrap_or((false, false));
        let cache = offline::purge(v).is_ok();
        // Preserve authority for failed producer cleanup. Revoke only after those
        // operations have been acknowledged; a stored successful revoke is final.
        let revoked = v["cleanupServerRevoked"] == true
            || (released
                && if v["mesh"].is_object() {
                    // The adapter persists this request ID with the device credential
                    // before activating the account; retries retain that exact authority.
                    mesh_connection::call(v, "meshRevoke").is_ok()
                } else {
                    Api::new(v)
                        .and_then(|api| api.post(&["Sessions", "Logout"], Value::Null))
                        .is_ok()
                });
        let transport = !v["mesh"].is_object() || mesh_connection::close_resources().is_ok();
        let pending = playback_resources::snapshot(v)?;
        return Ok(
            json!({"localCleanupComplete":streams && cache && transport,"serverRevoked":revoked,"playbackReleaseComplete":released,"cleanupResources":pending}),
        );
    }
    if matches!(
        op,
        "musicAssistantConnect"
            | "musicAssistantPlayers"
            | "musicAssistantLibrary"
            | "musicAssistantSearch"
            | "musicAssistantQueue"
            | "musicAssistantPlay"
            | "musicAssistantControl"
    ) {
        return music_assistant::call(v, op);
    }
    if matches!(
        op,
        "musicAssistantConnect"
            | "musicAssistantPlayers"
            | "musicAssistantLibrary"
            | "musicAssistantSearch"
            | "musicAssistantQueue"
            | "musicAssistantPlay"
            | "musicAssistantControl"
    ) {
        return music_assistant::call(v, op);
    }
    if matches!(
        op,
        "homeAssistantStates" | "homeAssistantControl" | "musicAssistantPlayTrack"
    ) {
        return home_assistant::call(v, op);
    }
    if op == "irohProbe" {
        #[cfg(feature = "iroh-probe")]
        {
            return probe::call(v);
        }
        #[cfg(not(feature = "iroh-probe"))]
        {
            return Err(err("Iroh probe feature not built; media route unqualified"));
        }
    }
    if op == "playbackProxyFailure" {
        let failure = stream::last_failure(text(v, "proxyId")?)?;
        return Ok(json!({ "failure": failure }));
    }
    if op == "stopPlaybackProxy" {
        playback_resources::stop_proxy(v)?;
        return Ok(json!({"stopped":true}));
    }
    if matches!(
        op,
        "downloadStart" | "downloads" | "downloadCancel" | "downloadRemove"
    ) {
        return offline::call(v, op);
    }
    if op == "meshLocalSignOut" {
        let downloads = offline::logout(v);
        let transport = mesh_connection::close_resources();
        downloads?;
        transport?;
        return Ok(Value::Null);
    }
    if op == "logout" {
        offline::logout(v)?;
    }
    // A same-account route replacement leaves the local download namespace active.
    if op == "retirePreviousServerSession" && v.get("mesh").is_some() {
        return Err(err(
            "A replaced server session must use its original server credential.",
        ));
    }
    let api = if op == "releasePlayback" {
        Api::for_playback_cleanup(v)?
    } else {
        Api::new(v)?
    };
    if op == "musicServicesConfiguration" {
        return api.get(&["Bluefin", "MusicServices", "Configuration"], vec![]);
    }
    if op == "youtubePrepare" {
        return youtube::prepare(&api);
    }
    if matches!(op, "youtubeHostedEligibility" | "youtubeHostedBrowse") {
        return youtube::hosted_call(&api, op);
    }
    if op == "meshAccountInvite" {
        // Native views render the same returned link locally; route replacement only needs the code.
        return api.post(
            &["Bluefin", "Accounts", "Mesh", "Invite"],
            mesh_account_invite_body(v)?,
        );
    }
    if op == "meshAccountInviteStatus" {
        let handle = text(v, "handle")?;
        if handle.len() != 64
            || !handle
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(err("Invalid invitation handle."));
        }
        return api.get(&["Bluefin", "Accounts", "Mesh", "Invites", handle], vec![]);
    }
    if matches!(
        op,
        "karaokeManifest"
            | "karaokeStem"
            | "prepareKaraoke"
            | "karaokePreparationStatus"
            | "cancelKaraokePreparation"
    ) {
        return karaoke::call(&api, op);
    }
    if matches!(
        op,
        "serverDiscoverySearch" | "serverDiscoveryAction" | "submitServerAction"
    ) {
        return discovery::call(&api, op);
    }
    if matches!(op, "trailersCatalog" | "trailersDetail") {
        return trailers::call(&api, op);
    }
    if matches!(
        op,
        "bluefinCapabilities"
            | "bluefinMusicQueue"
            | "saveBluefinMusicQueue"
            | "bluefinMusicQueueItems"
    ) {
        return native_server::call(&api, op);
    }
    if matches!(
        op,
        "sportsPreferences"
            | "saveSportsPreferences"
            | "sportsHome"
            | "sportsScoreboard"
            | "sportsEvent"
            | "sportsStandings"
    ) {
        return sports::call(&api, op);
    }
    if matches!(
        op,
        "musicItems"
            | "lyrics"
            | "createPlaylist"
            | "addPlaylistItems"
            | "removePlaylistItems"
            | "renamePlaylist"
            | "deletePlaylist"
            | "liveChannels"
            | "livePrograms"
    ) {
        return premium::call(&api, op);
    }
    match op {
        "info" => api.request(
            Method::GET,
            &["System", "Info", "Public"],
            vec![],
            None,
            false,
        ),
        "accountOptions" => api.request(
            Method::GET,
            &["Bluefin", "Accounts", "Options"],
            vec![],
            None,
            false,
        ),
        "quickConnectEnabled" => api.request(
            Method::GET,
            &["QuickConnect", "Enabled"],
            vec![],
            None,
            false,
        ),
        "createAccount" => api.request(
            Method::POST,
            &["Bluefin", "Accounts", "Create"],
            vec![],
            Some(json!({"username": text(v, "username")?, "password": text(v, "password")?})),
            false,
        ),
        "passkeyInitiate" => api.request(
            Method::POST,
            &["Bluefin", "Accounts", "Passkey", "Initiate"],
            vec![],
            None,
            false,
        ),
        "passkeyExchange" | "passkeyCancel" => api.request(
            Method::POST,
            &[
                "Bluefin",
                "Accounts",
                "Passkey",
                if op == "passkeyExchange" {
                    "Exchange"
                } else {
                    "Cancel"
                },
            ],
            vec![],
            Some(
                v.get("proof")
                    .cloned()
                    .ok_or_else(|| err("Missing passkey request"))?,
            ),
            false,
        ),
        "login" => api.request(
            Method::POST,
            &["Users", "AuthenticateByName"],
            vec![],
            Some(json!({"Username":text(v,"username")?,"Pw":text(v,"password")?})),
            false,
        ),
        "home" => Ok(json!({
            "resume": home_shelf(&api, "homeResume")?,
            "latest": home_shelf(&api, "homeLatest")?,
            "nextUp": home_shelf(&api, "homeNextUp")?
        })),
        "homeRecommendations" | "homeSearchRecord" | "homeSearchClear" => home::call(&api, op),
        "homeResume" | "homeLatest" | "homeNextUp" => Ok(json!({"Items": home_shelf(&api, op)?})),
        "mediaSegments" => api.get(
            &["MediaSegments", text(v, "itemId")?],
            vec![(
                "includeSegmentTypes",
                "Intro,Recap,Outro,Commercial,Preview".into(),
            )],
        ),
        "libraries" => api.get(&["Users", text(v, "userId")?, "Views"], vec![]),
        "searchFilters" => search::facets(&api),
        "searchPeople" => {
            let mut query = vec![
                ("UserId", text(v, "userId")?.into()),
                (
                    "StartIndex",
                    count(v, "startIndex", 0, 1_000_000)?.to_string(),
                ),
                ("Limit", count(v, "limit", 60, 200)?.to_string()),
                ("PersonTypes", "Actor,Director,Writer,GuestStar".into()),
            ];
            if v.get("searchTerm").is_some_and(|value| !value.is_null()) {
                query.push(("SearchTerm", text(v, "searchTerm")?.into()));
            }
            api.get(&["Persons"], query)
        }
        "items" => {
            let music_fields = match v.get("musicLibraryFields") {
                None => false,
                Some(value) => value
                    .as_bool()
                    .ok_or_else(|| err("Invalid music library fields flag."))?,
            };
            let user = text(v, "userId")?;
            let mut q = vec![
                (
                    "StartIndex",
                    count(v, "startIndex", 0, 1000000)?.to_string(),
                ),
                ("Limit", count(v, "limit", 50, 200)?.to_string()),
                ("Recursive", "true".into()),
                (
                    "Fields",
                    if music_fields || v.get("searchScope").and_then(Value::as_str).is_some() {
                        "PrimaryImageAspectRatio,Overview,Genres,DateCreated,ProviderIds"
                    } else {
                        "PrimaryImageAspectRatio,Overview,Genres,DateCreated"
                    }
                    .into(),
                ),
            ];
            for (key, out) in [
                ("parentId", "ParentId"),
                ("searchTerm", "SearchTerm"),
                ("includeItemTypes", "IncludeItemTypes"),
            ] {
                if v.get(key).is_some_and(|x| !x.is_null()) {
                    q.push((out, text(v, key)?.into()));
                }
            }
            search::query(v, &mut q)?;
            let catalog_identity = catalog_library::query(v, &mut q)?;
            let r = api.get(&["Users", user, "Items"], q)?;
            let items = r["Items"]
                .as_array()
                .ok_or_else(|| err("Invalid items response"))?;
            let total = r["TotalRecordCount"]
                .as_u64()
                .ok_or_else(|| err("Invalid item count"))?;
            if let Some(identity) = catalog_identity {
                catalog_library::page(
                    &identity,
                    items,
                    total,
                    count(v, "startIndex", 0, 1_000_000)?,
                    count(v, "limit", 50, 200)?,
                )
            } else {
                Ok(json!({"Items":items,"TotalRecordCount":total}))
            }
        }
        "item" => api
            .get(
                &["Users", text(v, "userId")?, "Items", text(v, "itemId")?],
                vec![("fields", premium::FIELDS.into())],
            )
            .map(|x| premium::project(&x)),
        "favorite" => {
            let favorite = v["favorite"]
                .as_bool()
                .ok_or_else(|| err("Invalid favorite state"))?;
            api.request(
                if favorite {
                    Method::POST
                } else {
                    Method::DELETE
                },
                &[
                    "Users",
                    text(v, "userId")?,
                    "FavoriteItems",
                    text(v, "itemId")?,
                ],
                vec![],
                None,
                true,
            )
        }
        "releasePlayback" => {
            if client_platform::Platform::read(v)? == client_platform::Platform::Android {
                playback_resources::release(v)?;
                return Ok(Value::Null);
            }
            let mut failure = None;
            if v["playMethod"] == "Transcode" {
                if let Err(error) = api.cleanup_request(
                    Method::DELETE,
                    &["Videos", "ActiveEncodings"],
                    vec![
                        ("deviceId", text(v, "deviceId")?.into()),
                        ("playSessionId", text(v, "playSessionId")?.into()),
                    ],
                ) {
                    failure = Some(error);
                }
            }
            if let Some(live) = v["liveStreamId"].as_str().filter(|s| !s.is_empty()) {
                if let Err(error) = api.cleanup_request(
                    Method::POST,
                    &["LiveStreams", "Close"],
                    vec![("liveStreamId", live.into())],
                ) {
                    failure.get_or_insert(error);
                }
            }
            failure.map_or(Ok(Value::Null), Err)
        }
        "playback" => playback(&api),
        "started" | "progress" | "stopped" => {
            let endpoint = match op {
                "started" => "Playing",
                "progress" => "Progress",
                _ => "Stopped",
            };
            let mut b = json!({"ItemId":text(v,"itemId")?,"MediaSourceId":text(v,"mediaSourceId")?,"PlaySessionId":text(v,"playSessionId")?,"PositionTicks":count(v,"positionTicks",0,i64::MAX as u64)?,"IsPaused":v["isPaused"].as_bool().unwrap_or(false),"IsMuted":v["isMuted"].as_bool().unwrap_or(false),"CanSeek":true,"PlayMethod":text(v,"playMethod")?});
            if !matches!(
                b["PlayMethod"].as_str(),
                Some("DirectPlay" | "DirectStream" | "Transcode")
            ) {
                return Err(err("Invalid playMethod"));
            }
            for (input, out) in [
                ("audioStreamIndex", "AudioStreamIndex"),
                ("subtitleStreamIndex", "SubtitleStreamIndex"),
            ] {
                if let Some(n) = index(v, input)? {
                    b[out] = json!(n);
                }
            }
            if op == "started" {
                api.post(&["Sessions", endpoint], b)
            } else {
                api.post(&["Sessions", "Playing", endpoint], b)
            }
        }
        "logout" | "retirePreviousServerSession" => api.post(&["Sessions", "Logout"], Value::Null),
        "quickConnectInitiate" => api.request(
            Method::POST,
            &["QuickConnect", "Initiate"],
            vec![],
            None,
            false,
        ),
        "quickConnectStatus" => api.request(
            Method::GET,
            &["QuickConnect", "Connect"],
            vec![("Secret", text(v, "secret")?.into())],
            None,
            false,
        ),
        "quickConnectAuthenticate" => api.request(
            Method::POST,
            &["Users", "AuthenticateWithQuickConnect"],
            vec![],
            Some(json!({"Secret":text(v,"secret")?})),
            false,
        ),
        _ => Err(err("Unknown operation")),
    }
}
fn home_shelf(api: &Api<'_>, operation: &str) -> Result<Value> {
    let user = text(api.v, "userId")?;
    let mut query = vec![("Limit", "20".into())];
    let result = if operation == "homeNextUp" {
        query.push(("UserId", user.into()));
        api.get(&["Shows", "NextUp"], query)?
    } else {
        query.push(("Fields", "PrimaryImageAspectRatio,Overview".into()));
        let endpoint = if operation == "homeResume" {
            "Resume"
        } else {
            "Latest"
        };
        api.get(&["Users", user, "Items", endpoint], query)?
    };
    array_items(result)
}
fn array_items(v: Value) -> Result<Value> {
    if v.is_array() {
        Ok(v)
    } else if v["Items"].is_array() {
        Ok(v["Items"].clone())
    } else {
        Err(err("Invalid home response"))
    }
}
struct Lease;
impl Drop for Lease {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::AcqRel);
    }
}
#[allow(deprecated)] // fetch_update supports Apple stable and NAS toolchains.
fn envelope(input: &[u8]) -> Value {
    let r = (|| {
        if input.len() > LIBRARY_INPUT_MAX {
            return Err(err("Input too large"));
        }
        let v: Value = serde_json::from_slice(input).map_err(|_| {
            err(if input.len() > INPUT_MAX {
                "Input too large"
            } else {
                "Invalid input JSON"
            })
        })?;
        let input_limit = match v["operation"].as_str() {
            Some("musicLibraryReplace") => LIBRARY_INPUT_MAX,
            Some(
                "musicServicesMatch"
                | "musicServicesAdditions"
                | "musicServicesImport"
                | "musicLibraryRecommend",
            ) => MUSIC_INPUT_MAX,
            _ => INPUT_MAX,
        };
        if input.len() > input_limit {
            return Err(err("Input too large"));
        }
        // Local indexing/search owns its own bounded cache and does not wait for
        // provider HTTP admission. It never touches an account or runtime.
        if matches!(
            v["operation"].as_str(),
            Some(
                "musicLibraryReplace"
                    | "musicLibraryPage"
                    | "musicLibrarySearch"
                    | "musicLibraryRecommend"
                    | "musicLibraryClear"
            )
        ) {
            return call(&v);
        }
        // Local lifecycle operations remain bounded and can retire or notify the
        // existing owners even when ordinary network-call admission is full.
        if matches!(
            v["operation"].as_str(),
            Some(
                "stopPlaybackProxy"
                    | "meshProtocolsStop"
                    | "meshProtocolsLeave"
                    | "meshProtocolsRevoke"
                    | "meshProtocolsRevokePeer"
                    | "meshProtocolsNetworkChanged"
                    | "downloadCancel"
                    | "freeLibraryCancel"
                    | "meshDeviceLinkRetire"
                    | "meshApprovalReturnCancel"
                    | "peerMediaClose"
                    | "peerMediaRevoke"
                    | "peerMediaRevokePeer"
                    | "peerStorageStop"
                    | "peerStorageRevokePeer"
                    | "downloadRemove"
                    | "cancelKaraokePreparation"
                    | "meshNetworkChanged"
                    | "meshSessionAdmit"
                    | "meshSessionOwner"
                    | "meshCloseResources"
                    | "meshSuspendResources"
                    | "meshLocalSignOut"
            )
        ) {
            return call(&v);
        }
        if ACTIVE
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < 4).then_some(n + 1)
            })
            .is_err()
        {
            return Err(err("Client busy"));
        }
        let _lease = Lease;
        call(&v)
    })();
    match r {
        Ok(value) => json!({"ok":true,"value":value}),
        Err(error) => {
            let mut response = json!({"ok":false,"error":error});
            // Partial progress is still an unsuccessful release. Let Android
            // protect acknowledged suboperations before exposing that failure.
            if let Ok(v) = serde_json::from_slice::<Value>(input) {
                if v["operation"] == "releasePlayback"
                    && client_platform::Platform::read(&v).ok()
                        == Some(client_platform::Platform::Android)
                {
                    if let Ok(progress) = playback_resources::snapshot(&v) {
                        response["cleanupResources"] = progress;
                    }
                }
            }
            response
        }
    }
}
/// Decode a bounded image without increasing the JSON command input limit.
/// Output is sensitive because it includes the canonical one-use invitation.
#[allow(deprecated)]
pub fn decode_mesh_qr_image(input: &[u8]) -> Value {
    if input.len() > 8 * 1024 * 1024 {
        return json!({"ok":false,"error":"Choose an image smaller than 8 MiB."});
    }
    if ACTIVE
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            (n < 4).then_some(n + 1)
        })
        .is_err()
    {
        return json!({"ok":false,"error":"Client busy"});
    }
    let _lease = Lease;
    match mesh_onboarding::image(input) {
        Ok(value) => json!({"ok":true,"value":value}),
        Err(error) => json!({"ok":false,"error":error}),
    }
}
/// # Safety
/// The input pointer must address len readable bytes and remain valid for this call.
#[no_mangle]
pub unsafe extern "C" fn bluefin_decode_qr_image(input: *const u8, len: usize) -> *mut c_char {
    let result = std::panic::catch_unwind(|| {
        if input.is_null() || len == 0 || len > 8 * 1024 * 1024 {
            return json!({"ok":false,"error":"Invalid connection image."});
        }
        decode_mesh_qr_image(unsafe { std::slice::from_raw_parts(input, len) })
    })
    .unwrap_or_else(|_| json!({"ok":false,"error":"The connection image could not be read."}));
    CString::new(result.to_string())
        .unwrap_or_default()
        .into_raw()
}
/// # Safety
/// `input` must be readable through its NUL terminator, at most LIBRARY_INPUT_MAX+1 bytes.
/// Existing network operations retain their separate 64 KiB envelope limit.
#[no_mangle]
pub unsafe extern "C" fn bluefin_call(input: *const c_char) -> *mut c_char {
    let (result, input_len) = std::panic::catch_unwind(|| {
        if input.is_null() {
            return (json!({"ok":false,"error":"Null input"}), 0);
        }
        let mut n = 0;
        while n <= LIBRARY_INPUT_MAX {
            if unsafe { *input.add(n) } == 0 {
                break;
            }
            n += 1;
        }
        if n > LIBRARY_INPUT_MAX {
            return (json!({"ok":false,"error":"Input too large"}), 0);
        }
        (
            envelope(unsafe { std::slice::from_raw_parts(input.cast::<u8>(), n) }),
            n,
        )
    })
    .unwrap_or_else(|_| (json!({"ok":false,"error":"Client internal failure"}), 0));
    let mut out = result.to_string();
    let limit = if out.len() > RESPONSE_MAX && input_len > 0 && input_len <= INPUT_MAX {
        serde_json::from_slice::<Value>(unsafe {
            std::slice::from_raw_parts(input.cast::<u8>(), input_len)
        })
        .ok()
        .map(|value| response_size_limit(value["operation"].as_str().unwrap_or_default()))
        .unwrap_or(RESPONSE_MAX)
    } else {
        RESPONSE_MAX
    };
    if out.len() > limit {
        out = "{\"ok\":false,\"error\":\"Response too large\"}".into();
    }
    // serde_json escapes NUL, so construction cannot fail.
    CString::new(out).unwrap_or_default().into_raw()
}
/// # Safety
/// `ptr` must be NULL or an unfreed pointer returned by bluefin_call.
#[no_mangle]
pub unsafe extern "C" fn bluefin_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) });
    }
}
#[cfg(test)]
mod tests;
