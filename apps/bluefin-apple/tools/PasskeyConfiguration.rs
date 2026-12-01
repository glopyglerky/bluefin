//! Shared validation for the native passkey RP embedded in Apple distributions.
use std::{env, error::Error};

pub fn valid_rp_id(value: &str) -> bool {
    (3..=253).contains(&value.len())
        && value.contains('.')
        && value.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && label.as_bytes()[0].is_ascii_alphanumeric()
                && label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
        && value
            .rsplit('.')
            .next()
            .is_some_and(|label| label.bytes().any(|byte| byte.is_ascii_lowercase()))
}

pub fn from_env(required: bool) -> Result<Option<String>, Box<dyn Error>> {
    let value = match env::var("BLUEFIN_PASSKEY_RP_ID") {
        Err(env::VarError::NotPresent) => String::new(),
        Ok(value) => value,
        Err(error) => return Err(error.into()),
    };
    if value.is_empty() {
        return if required {
            Err("Set BLUEFIN_PASSKEY_RP_ID to the verified native passkey distribution domain".into())
        } else {
            Ok(None)
        };
    }
    if !valid_rp_id(&value) {
        return Err("BLUEFIN_PASSKEY_RP_ID must be a lowercase domain without a URL, wildcard, port or trailing dot".into());
    }
    if env::var("BLUEFIN_APP_PROFILE").as_deref() == Ok("personal") {
        return Err("Native passkeys require the provisioned app with its Associated Domains capability".into());
    }
    Ok(Some(value))
}

#[cfg(test)]
mod tests {
    use super::valid_rp_id;

    #[test]
    fn validates_distribution_domain_without_accepting_build_or_url_injection() {
        assert!(valid_rp_id("accounts.example"));
        assert!(valid_rp_id("passkeys-2.example.org"));
        for value in [
            "", "localhost", "127.0.0.1", "*.example", "accounts.example.",
            "https://accounts.example", "Accounts.example", "accounts.example:443",
            "a..example", "-a.example", "a-.example", "$(DOMAIN)",
            "accounts.example\nCODE_SIGNING_ALLOWED=NO", "user@accounts.example",
        ] {
            assert!(!valid_rp_id(value), "{value}");
        }
        assert!(!valid_rp_id(&format!("{}.example", "a".repeat(64))));
    }
}
