//! Fixed-path administration of the currently admitted PQ library installation.
//! The server remains the authority for pairing and individual resource grants.
use super::*;

const BODY_MAX: usize = 60_000;

fn exact(value: &Value, required: &[&str], optional: &[&str]) -> Result<()> {
    let object = value
        .as_object()
        .ok_or("Invalid connected device command")?;
    if required.iter().any(|key| !object.contains_key(*key))
        || object.keys().any(|key| {
            key != "action"
                && !required.contains(&key.as_str())
                && !optional.contains(&key.as_str())
        })
    {
        return Err(err("Invalid connected device command fields"));
    }
    Ok(())
}

fn bounded_text<'a>(value: &'a Value, key: &str, max: usize) -> Result<&'a str> {
    let text = value[key]
        .as_str()
        .ok_or("Invalid connected device field")?;
    if text.is_empty() || text.len() > max || text.chars().any(char::is_control) {
        return Err(err("Invalid connected device field"));
    }
    Ok(text)
}

fn hash(value: &Value, key: &str) -> Result<()> {
    let text = bounded_text(value, key, 64)?;
    if text.len() != 64
        || !text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(err("Invalid connected device identity"));
    }
    Ok(())
}

fn protocol(value: &Value) -> Result<()> {
    let action = value["action"]
        .as_str()
        .ok_or("Missing device network action")?;
    let fields: &[&str] = match action {
        "refresh" | "networkChanged" | "pause" | "resume" | "clearReceived" | "cancelReceive" => {
            &[]
        }
        "groupCreate" => &["label", "peers"],
        "groupJoin" => &["label", "code", "peers"],
        "groupLeave" => &["topic"],
        "notify" => &["topic", "change"],
        "import" => &["label", "data"],
        "share" => &["hash", "peer"],
        "receive" => &["code"],
        "revoke" => &["grant"],
        _ => return Err(err("Unknown device network action")),
    };
    exact(value, fields, &[])?;
    for key in ["topic", "hash", "peer", "grant"] {
        if fields.contains(&key) {
            hash(value, key)?;
        }
    }
    if fields.contains(&"label") {
        bounded_text(value, "label", 160)?;
    }
    if fields.contains(&"peers") {
        let peers = value["peers"].as_array().ok_or("Invalid group members")?;
        if peers.is_empty() || peers.len() > 64 {
            return Err(err("Choose between one and 64 linked group members"));
        }
        let mut unique = std::collections::BTreeSet::new();
        for peer in peers {
            hash(&json!({"peer": peer}), "peer")?;
            if !unique.insert(peer.as_str().ok_or("Invalid group member")?) {
                return Err(err("Duplicate group member"));
            }
        }
    }
    if action == "groupJoin" {
        let code = bounded_text(value, "code", 69)?;
        if !code.starts_with("BFG1-") {
            return Err(err("Invalid notification group code"));
        }
        hash(&json!({"topic": &code[5..]}), "topic")?;
    }
    if action == "notify"
        && !matches!(
            value["change"].as_str(),
            Some("catalog" | "sharing" | "connections")
        )
    {
        return Err(err("Invalid notification change"));
    }
    if action == "receive" && !bounded_text(value, "code", 8192)?.starts_with("BFB1-") {
        return Err(err("Invalid file grant code"));
    }
    if action == "import" {
        use base64::Engine as _;
        let encoded = value["data"].as_str().ok_or("Invalid file data")?;
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|_| err("Invalid file data"))?;
        if decoded.is_empty()
            || decoded.len() > 32_768
            || base64::engine::general_purpose::STANDARD.encode(decoded) != encoded
        {
            return Err(err("Choose a nonempty file no larger than 32 KiB"));
        }
    }
    Ok(())
}

fn request(value: &Value) -> Result<Value> {
    if serde_json::to_vec(value)
        .map_err(|_| err("Invalid connected device request"))?
        .len()
        > BODY_MAX
    {
        return Err(err("Connected device request is too large"));
    }
    match value["action"]
        .as_str()
        .ok_or("Missing connected device action")?
    {
        "status" | "close" | "resume" | "clearExpired" | "cancelPending" => exact(value, &[], &[])?,
        "issue" => {
            exact(value, &[], &["lifetimeSeconds"])?;
            if let Some(lifetime) = value.get("lifetimeSeconds") {
                if !lifetime
                    .as_u64()
                    .is_some_and(|seconds| (30..=7200).contains(&seconds))
                {
                    return Err(err("Invalid device code lifetime"));
                }
            }
        }
        "claim" => {
            exact(value, &["code"], &[])?;
            bounded_text(value, "code", 3072)?;
        }
        "remove" => {
            exact(value, &["endpoint"], &[])?;
            let bytes = value["endpoint"]
                .as_array()
                .ok_or("Invalid linked device")?;
            if bytes.len() != 32
                || !bytes
                    .iter()
                    .all(|byte| byte.as_u64().is_some_and(|n| n <= 255))
                || bytes.iter().all(|byte| byte.as_u64() == Some(0))
            {
                return Err(err("Invalid linked device"));
            }
        }
        "protocols" => {
            exact(value, &["command"], &[])?;
            protocol(&value["command"])?;
        }
        _ => return Err(err("Unknown connected device action")),
    }
    Ok(value.clone())
}

pub(super) fn call(value: &Value) -> Result<Value> {
    // Check transport before constructing any client. A stale bearer session can
    // never fall back to HTTP for installation administration.
    if !value["mesh"].is_object() || value.get("token").is_some() {
        return Err(err(
            "Connected device management requires the current protected mesh account",
        ));
    }
    let body = request(&value["request"])?;
    let api = Api::new(value)?;
    if api.mesh.is_none() {
        return Err(err("Protected mesh account unavailable"));
    }
    api.post(&["Bluefin", "Connect", "Devices"], body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_administration_never_admits_http_or_malformed_mesh() {
        for mesh in [Value::Null, json!(false), json!([]), json!("bad")] {
            let value = json!({"operation":"connectedLibraryDevice","mesh":mesh,"server":"https://invalid.example/", "token":"secret", "request":{"action":"status"}});
            assert_eq!(
                call(&value).unwrap_err(),
                "Connected device management requires the current protected mesh account"
            );
        }
    }

    #[test]
    fn fixed_commands_reject_path_authority_and_unit_variant_decoration() {
        for action in ["status", "close", "resume", "clearExpired", "cancelPending"] {
            assert!(request(&json!({"action":action})).is_ok());
            for field in ["path", "method", "token", "deviceSeed", "peer"] {
                assert!(request(&json!({"action":action,field:"not-admitted"})).is_err());
            }
        }
        for action in [
            "refresh",
            "networkChanged",
            "pause",
            "resume",
            "clearReceived",
            "cancelReceive",
        ] {
            assert!(request(&json!({"action":"protocols","command":{"action":action}})).is_ok());
            assert!(
                request(&json!({"action":"protocols","command":{"action":action,"token":"bad"}}))
                    .is_err()
            );
        }
        assert!(request(&json!({"action":"remove","endpoint":[1,2]})).is_err());
        assert!(request(&json!({"action":"issue","lifetimeSeconds":7201})).is_err());
    }

    #[test]
    fn approved_commands_preserve_exact_recipient_roster_and_bounded_selected_file() {
        use base64::Engine as _;
        let peer = "a".repeat(64);
        let group = json!({"action":"protocols","command":{"action":"groupCreate","label":"Home","peers":[peer]}});
        assert_eq!(request(&group).unwrap(), group);
        let duplicate = json!({"action":"protocols","command":{"action":"groupCreate","label":"Home","peers":[peer,peer]}});
        assert!(request(&duplicate).is_err());
        let payload = base64::engine::general_purpose::STANDARD.encode(vec![1; 32_768]);
        let import = json!({"action":"protocols","command":{"action":"import","label":"Selected.bin","data":payload}});
        assert_eq!(request(&import).unwrap(), import);
        assert!(request(&json!({"action":"protocols","command":{"action":"import","label":"Too big","data":base64::engine::general_purpose::STANDARD.encode(vec![1;32_769])}})).is_err());
    }
}
