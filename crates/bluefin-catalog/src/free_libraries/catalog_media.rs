//! Shared bounded normalization for public catalog metadata.
use super::*;
pub(super) fn public_url(value: &str) -> Option<Url> {
    if value.len() > 4096
        || value.chars().any(|c| c.is_control() || c.is_whitespace())
        || value.contains('\\')
    {
        return None;
    }
    let url = Url::parse(value).ok()?;
    let host = url.host_str()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some_and(|p| p != 443)
        || url.fragment().is_some()
        || !matches!(url.host(), Some(url::Host::Domain(_)))
        || !host.contains('.')
        || [
            "localhost",
            "local",
            "internal",
            "home",
            "lan",
            "test",
            "invalid",
            "example",
            "onion",
        ]
        .iter()
        .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")))
        || url.query_pairs().any(|(k, _)| {
            [
                "token",
                "access_token",
                "auth",
                "authorization",
                "api_key",
                "apikey",
                "password",
                "passwd",
                "secret",
                "key",
                "hdnea",
                "hdnts",
                "signature",
                "sig",
            ]
            .contains(&k.to_ascii_lowercase().as_str())
        })
    {
        return None;
    }
    Some(url)
}
pub(super) fn hosted_url(value: &str, hosts: &[&str], prefix: &str) -> Option<String> {
    let mut url = public_url(value)?;
    if !hosts.contains(&url.host_str()?) || !url.path().starts_with(prefix) {
        return None;
    }
    if url.query_pairs().all(|(key, _)| key.starts_with("utm_")) {
        url.set_query(None);
    }
    Some(url.to_string())
}
pub(super) fn text(value: &Value, limit: usize) -> String {
    if let Some(s) = value.as_str() {
        plain(s, limit)
    } else {
        value
            .as_array()
            .map(|rows| {
                rows.iter()
                    .take(20)
                    .map(|s| text(s, limit / 2))
                    .collect::<Vec<_>>()
                    .join("; ")
            })
            .unwrap_or_default()
    }
}
pub(super) fn plain(value: &str, limit: usize) -> String {
    let mut inside = false;
    let mut out = String::new();
    for c in value.chars().take(limit.saturating_mul(8)) {
        match c {
            '<' => {
                inside = true;
                out.push(' ');
            }
            '>' => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    clean(
        &out.replace("&amp;", "&")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&nbsp;", " ")
            .replace("&lt;", "<")
            .replace("&gt;", ">"),
        limit,
    )
}
pub(super) fn license(value: &str) -> Option<(License, Vec<String>)> {
    let mut u = Url::parse(value).ok()?;
    if !matches!(u.scheme(), "http" | "https")
        || u.host_str() != Some("creativecommons.org")
        || !u.username().is_empty()
        || u.password().is_some()
        || u.port().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
    {
        return None;
    }
    let path = u.path().trim_end_matches('/');
    let (name, countries) = match path {
        "/publicdomain/zero/1.0" => ("CC0 1.0".to_string(), vec![]),
        "/publicdomain/mark/1.0" => (
            "Public domain in the United States".to_string(),
            vec!["US".into()],
        ),
        _ => {
            let pieces: Vec<_> = path.trim_start_matches('/').split('/').collect();
            if !(3..=4).contains(&pieces.len())
                || pieces[0] != "licenses"
                || !matches!(pieces[1], "by" | "by-sa")
                || !matches!(pieces[2], "1.0" | "2.0" | "2.5" | "3.0" | "4.0")
                || (pieces.len() == 4
                    && crate::CountryCode::parse(&pieces[3].to_ascii_uppercase()).is_err())
            {
                return None;
            }
            (
                format!(
                    "CC {} {}",
                    if pieces[1] == "by" { "BY" } else { "BY-SA" },
                    pieces[2]
                ),
                vec![],
            )
        }
    };
    u.set_scheme("https").ok()?;
    Some((
        License {
            name: name.clone(),
            label: name,
            url: u.to_string(),
        },
        countries,
    ))
}
pub(super) fn eligible(record: &Record, request: &Request) -> bool {
    record.item.allowed_countries.is_empty()
        || request
            .country
            .as_ref()
            .is_some_and(|c| record.item.allowed_countries.contains(c))
}
pub(super) fn literal(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}
