//! Bounded retries for the universal browser PQ transport.
/// Only owner-idempotent onboarding messages receive one fresh transport retry.
/// Password options and every pin, crypto, policy or protocol failure stay visible.
pub(crate) fn retry_transport(
    kind: Option<&str>,
    attempt: u8,
    error: &mesh_connect::Error,
) -> bool {
    attempt == 0
        && matches!(
            kind,
            Some("begin" | "finish" | "status" | "device_enroll" | "device_enroll_resolve")
        )
        && transient_transport(error)
}

pub(crate) fn transient_transport(error: &mesh_connect::Error) -> bool {
    matches!(
        error,
        mesh_connect::Error::Network | mesh_connect::Error::Timeout | mesh_connect::Error::Closed
    )
}

/// Replaying an acknowledged-or-unknown mutation can duplicate its effect.
/// A GET method alone is insufficient: legacy APIs can create sessions or
/// challenges through GET. Unknown routes remain explicit caller retries.
pub(crate) fn read_retry_allowed(method: &str, path: &str) -> bool {
    if !matches!(method, "GET" | "HEAD") {
        return false;
    }
    let route = path.split('?').next().unwrap_or("");
    if !route.starts_with('/')
        || route.contains("//")
        || route.contains(['%', '\\'])
        || route.split('/').any(|part| matches!(part, "." | ".."))
    {
        return false;
    }
    let parts: Vec<_> = route.split('/').skip(1).collect();
    let id = |value: &str| uuid::Uuid::parse_str(value).is_ok_and(|id| !id.is_nil());
    let digest = |value: &str| {
        value.len() == 64
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    };
    match parts.as_slice() {
        ["System", "Ping"]
        | ["System", "Info", "Public"]
        | ["Users", "Me"]
        | ["Items"]
        | ["Artists"]
        | ["Artists", "AlbumArtists"]
        | ["Genres"]
        | ["MusicGenres"]
        | ["Studios"]
        | ["Tags"]
        | ["Bluefin", "Capabilities"]
        | ["Bluefin", "Home", "Recommendations"]
        | ["Movies", "Recommendations"] => true,
        ["Items", item] => id(item),
        ["Items", item, "Images", kind] => {
            id(item) && matches!(*kind, "Primary" | "Backdrop" | "Thumb" | "Logo" | "Banner")
        }
        ["Users", user, "Views"] | ["Users", user, "Items"] => id(user),
        ["Users", user, "Items", "Latest" | "Resume"] => id(user),
        ["Users", user, "Items", item] => id(user) && id(item),
        ["Shows", "NextUp" | "Upcoming"] => true,
        ["Shows", show, "Seasons" | "Episodes"] => id(show),
        ["LiveTv", "Channels" | "Programs" | "RecommendedPrograms"] => true,
        ["LiveTv", "Channels" | "Programs", item] => id(item),
        ["sports", "api", "v1", "home" | "preferences" | "scoreboard"] => true,
        ["sports", "api", "v1", "standings", league] => !league.is_empty(),
        ["sports", "api", "v1", "logos", asset] => digest(asset),
        ["sports", "api", "v1", "events", league, event] => !league.is_empty() && !event.is_empty(),
        ["Bluefin", "Karaoke", item, revision, "stems", role] => {
            id(item) && digest(revision) && matches!(*role, "accompaniment" | "lead-vocal")
        }
        ["Videos" | "Audio", item, resource @ ..] if id(item) && !resource.is_empty() => {
            resource.last().is_some_and(|name| {
                [
                    ".m3u8", ".mp4", ".m4s", ".ts", ".aac", ".vtt", ".webvtt", ".srt", ".mp3",
                    ".flac", ".wav",
                ]
                .iter()
                .any(|extension| name.ends_with(extension))
            })
        }
        _ => false,
    }
}
pub(crate) fn retry_read(
    method: &str,
    path: &str,
    attempt: u8,
    error: &mesh_connect::Error,
) -> bool {
    attempt == 0 && read_retry_allowed(method, path) && transient_transport(error)
}

#[cfg(test)]
mod tests {
    use super::retry_transport;

    #[test]
    fn only_the_same_recoverable_message_gets_one_transport_retry() {
        for kind in [
            "begin",
            "finish",
            "status",
            "device_enroll",
            "device_enroll_resolve",
        ] {
            for error in [
                mesh_connect::Error::Network,
                mesh_connect::Error::Timeout,
                mesh_connect::Error::Closed,
            ] {
                assert!(retry_transport(Some(kind), 0, &error));
                assert!(!retry_transport(Some(kind), 1, &error));
            }
        }
        for kind in [
            None,
            Some("passkey_options"),
            Some("api"),
            Some("revoke"),
            Some("unknown"),
        ] {
            assert!(!retry_transport(kind, 0, &mesh_connect::Error::Network));
        }
    }

    #[test]
    fn crypto_pins_relay_policy_and_invalid_messages_never_retry() {
        for error in [
            mesh_connect::Error::Authentication,
            mesh_connect::Error::Crypto,
            mesh_connect::Error::InvalidIdentity,
            mesh_connect::Error::RelayNotAllowed,
            mesh_connect::Error::ServiceMismatch,
            mesh_connect::Error::InvalidFields,
            mesh_connect::Error::InvalidMessage,
            mesh_connect::Error::Expired,
            mesh_connect::Error::TooLarge,
        ] {
            assert!(!retry_transport(Some("finish"), 0, &error));
        }
    }
    #[test]
    fn read_recovery_never_replays_mutations_or_security_failures() {
        use mesh_connect::Error;
        for error in [Error::Network, Error::Timeout, Error::Closed] {
            for method in ["GET", "HEAD"] {
                assert!(super::retry_read(method, "/System/Ping", 0, &error));
                assert!(!super::retry_read(method, "/System/Ping", 1, &error));
            }
            for method in ["POST", "PUT", "PATCH", "DELETE", "get", ""] {
                assert!(!super::retry_read(method, "/System/Ping", 0, &error));
            }
        }
        for error in [
            Error::Authentication,
            Error::Crypto,
            Error::InvalidIdentity,
            Error::RelayNotAllowed,
            Error::ServiceMismatch,
            Error::InvalidFields,
            Error::InvalidMessage,
            Error::Expired,
            Error::TooLarge,
        ] {
            assert!(!super::retry_read("GET", "/System/Ping", 0, &error));
            assert!(!super::transient_transport(&error));
        }
    }

    #[test]
    fn unknown_and_mutating_get_routes_are_never_replayed() {
        use mesh_connect::Error;
        for path in [
            "/QuickConnect/Initiate",
            "/QuickConnect/Connect?secret=example",
            "/Bluefin/Accounts/Passkey/Initiate",
            "/Bluefin/Accounts/Mesh/Invite",
            "/Sessions/Playing",
            "/Items/11111111111141118111111111111111/PlaybackInfo",
            "/Users/AuthenticateByName",
            "/unknown",
            "/System/Restart",
            "//System/Ping",
            "/System/%50ing",
            "/System/../System/Ping",
        ] {
            assert!(
                !super::retry_read("GET", path, 0, &Error::Network),
                "{path}"
            );
            assert!(
                !super::retry_read("HEAD", path, 0, &Error::Timeout),
                "{path}"
            );
        }
        for path in [
            "/System/Ping",
            "/Users/Me",
            "/Items?StartIndex=40",
            "/Items/11111111111141118111111111111111/Images/Primary",
            "/Users/11111111111141118111111111111111/Items/Latest",
            "/Videos/11111111111141118111111111111111/hls1/main/0.ts",
            "/Audio/11111111111141118111111111111111/stream.mp3",
        ] {
            assert!(super::retry_read("GET", path, 0, &Error::Network), "{path}");
        }
    }
}
