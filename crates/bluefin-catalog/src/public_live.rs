//! Fixed, source-reviewed free live channels. No account, proxy or network work.
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicLiveChannel {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub artwork_url: &'static str,
    pub stream_url: &'static str,
    pub source_url: &'static str,
    pub license_url: &'static str,
    pub credit: &'static str,
}

const CREDIT: &str = "Source: European Union audiovisual service. CC BY 4.0 unless the broadcaster marks an exception. Presented unchanged; no endorsement implied.";
const LICENSE: &str = "https://audiovisual.ec.europa.eu/en/conditions-of-use";

/// Sources are the public EBS and EBS+ streams advertised by the European
/// Commission's own corporate player. See docs/bluefin/free-live-tv.md.
pub const CHANNELS: [PublicLiveChannel; 2] = [
    PublicLiveChannel {
        id: "public-live-ebs",
        name: "EBS",
        description: "Europe by Satellite carries EU press briefings, parliamentary debates and public events, live and in replay. Interpretation is available on selected programmes.",
        artwork_url: "https://i.imgur.com/DIIRPNN.png",
        stream_url: "https://streams.prd.commavservices.eu/live/ebs/index.m3u8",
        source_url: "https://audiovisual.ec.europa.eu/en/ebs/live/1",
        license_url: LICENSE,
        credit: CREDIT,
    },
    PublicLiveChannel {
        id: "public-live-ebsplus",
        name: "EBS+",
        description: "Europe by Satellite’s second service covers simultaneous EU events, including press conferences and institutional meetings. The channel may be off air between scheduled events.",
        artwork_url: "https://i.imgur.com/7V012zQ.png",
        stream_url: "https://streams.prd.commavservices.eu/live/ebsplus/index.m3u8",
        source_url: "https://audiovisual.ec.europa.eu/en/ebs/live/2",
        license_url: LICENSE,
        credit: CREDIT,
    },
];

pub fn channel(id: &str) -> Option<&'static PublicLiveChannel> {
    CHANNELS.iter().find(|channel| channel.id == id)
}

/// Shared JSON entry point used by native adapters. A caller supplies an
/// identifier, never a stream URL or an account credential.
pub fn dispatch(input: &Value) -> Result<Value, &'static str> {
    let fields = input.as_object().ok_or("Invalid free TV request")?;
    if fields.keys().any(|key| {
        !matches!(
            key.as_str(),
            "operation" | "channelId" | "relayAllowlist" | "clientPlatform"
        )
    }) {
        return Err("Free TV does not accept account or source fields");
    }
    match input.get("operation").and_then(Value::as_str) {
        Some("publicLiveChannels") if !fields.contains_key("channelId") => {
            serde_json::to_value(CHANNELS).map_err(|_| "Free TV catalog could not be encoded")
        }
        Some("publicLiveChannel") => {
            let id = input
                .get("channelId")
                .and_then(Value::as_str)
                .ok_or("A released free TV channel is required")?;
            let channel = channel(id).ok_or("This free TV channel is unavailable")?;
            serde_json::to_value(channel).map_err(|_| "Free TV channel could not be encoded")
        }
        _ => Err("Invalid free TV operation"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;
    use serde_json::json;

    #[test]
    fn public_catalog_has_distinct_credited_https_channels() {
        assert_ne!(CHANNELS[0].id, CHANNELS[1].id);
        for channel in CHANNELS {
            let stream = url::Url::parse(channel.stream_url).unwrap();
            assert_eq!(stream.scheme(), "https");
            assert_eq!(stream.host_str(), Some("streams.prd.commavservices.eu"));
            assert_eq!(stream.port(), None);
            assert!(stream.username().is_empty() && stream.password().is_none());
            assert!(stream.query().is_none() && stream.fragment().is_none());
            assert!(
                channel
                    .source_url
                    .starts_with("https://audiovisual.ec.europa.eu/")
            );
            assert_eq!(channel.license_url, LICENSE);
            assert!(
                channel.credit.contains("European Union") && channel.credit.contains("CC BY 4.0")
            );
        }
    }

    #[test]
    fn selection_requires_an_exact_released_identity() {
        for invalid in [
            "",
            "ebs",
            "public-live-ebs/../ebsplus",
            "public-live-ebs?token=x",
            "https://example.invalid/live.m3u8",
            "PUBLIC-LIVE-EBS",
            " public-live-ebs",
        ] {
            assert!(channel(invalid).is_none());
            assert!(
                dispatch(&json!({"operation": "publicLiveChannel", "channelId": invalid})).is_err()
            );
        }
        let selected = dispatch(
            &json!({"operation": "publicLiveChannel", "channelId": "public-live-ebsplus"}),
        )
        .unwrap();
        assert_eq!(selected["id"], CHANNELS[1].id);
        assert_eq!(selected["streamUrl"], CHANNELS[1].stream_url);
    }

    #[test]
    fn account_and_caller_stream_fields_are_rejected() {
        for forbidden in [
            "server",
            "token",
            "mesh",
            "userId",
            "url",
            "streamUrl",
            "headers",
        ] {
            let mut request =
                json!({"operation": "publicLiveChannel", "channelId": "public-live-ebs"});
            request[forbidden] = json!("unused");
            assert_eq!(
                dispatch(&request).unwrap_err(),
                "Free TV does not accept account or source fields"
            );
        }
        assert!(
            dispatch(&json!({"operation": "publicLiveChannels", "channelId": "public-live-ebs"}))
                .is_err()
        );
    }

    #[test]
    fn native_envelope_does_not_change_the_public_catalog() {
        let expected = dispatch(&json!({"operation": "publicLiveChannels"})).unwrap();
        let android = dispatch(
            &json!({"operation": "publicLiveChannels", "clientPlatform": "android",
            "relayAllowlist": []}),
        )
        .unwrap();
        assert_eq!(expected, android);
        assert_eq!(expected.as_array().unwrap().len(), 2);
        assert!(!expected.to_string().contains("token"));
        assert!(!expected.to_string().contains("relay"));
    }
    #[test]
    fn roku_packaged_catalog_matches_shared_channel_records() {
        let packaged: serde_json::Value = serde_json::from_str(include_str!(
            "../../../apps/bluefin-smarttv/roku/source/public-live.json"
        ))
        .unwrap();
        assert_eq!(packaged, serde_json::to_value(CHANNELS).unwrap());
    }
    #[test]
    fn vega_packaged_catalog_matches_shared_channel_records() {
        let packaged: serde_json::Value = serde_json::from_str(include_str!(
            "../../../apps/bluefin-smarttv/vega/public-live.json"
        ))
        .unwrap();
        assert_eq!(packaged, serde_json::to_value(CHANNELS).unwrap());
    }
}
