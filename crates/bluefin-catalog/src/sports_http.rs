//! Anonymous native reads of fixed public sports endpoints.
use alloc::{borrow::ToOwned, string::String, vec::Vec};
use serde_json::{Value, json};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
/// Read a provider feed with the same bounded DNS, redirect, cache and retry policy as public sources.
pub async fn read(input: &Value) -> crate::sports::Result<Value> {
    let (body, now) = fetch(input).await?;
    crate::sports::complete(input, body.as_bytes(), now)
}
/// Server-side following must inspect the complete bounded field, including participants after UI page one.
pub async fn followed_contests(
    competition_id: &str,
    date: &str,
    targets: &[crate::sports::discovery::FollowTarget],
) -> crate::sports::Result<Vec<Value>> {
    let input =
        json!({"operation":"publicSportsCompetition","competitionId":competition_id,"date":date});
    // Reject malformed/cross-competition targets before any provider request.
    let key = crate::sports::discovery::CompetitionKey::parse(competition_id)?;
    let mut seen = alloc::collections::BTreeSet::new();
    if targets.is_empty()
        || targets.len() > 48
        || targets.iter().any(|t| {
            !t.valid()
                || t.competition_id != key.id()
                || !seen.insert((t.participant_kind.clone(), t.participant_id.clone()))
        })
    {
        return Err(String::from("Invalid followed participant identity"));
    }
    let (body, now) = fetch(&input).await?;
    crate::sports::discovery::followed_contests(&input, body.as_bytes(), targets, now)
}
async fn fetch(input: &Value) -> crate::sports::Result<(String, u64)> {
    let prepared = crate::sports::prepare(input)?;
    let url = url::Url::parse(
        prepared["url"]
            .as_str()
            .ok_or("Invalid public sports request")?,
    )
    .map_err(|_| "Invalid public sports request".to_owned())?;
    let fresh_score = matches!(
        input["operation"].as_str(),
        Some(
            "publicSportsEvent"
                | "publicSportsScoreboard"
                | "publicSportsCompetition"
                | "publicSportsEventContests"
                | "publicSportsContest"
        )
    );
    let body = tokio::time::timeout(Duration::from_secs(8), async {
        if fresh_score {
            crate::external_sources_http::acquire_live_score(
                url,
                crate::sports::MAX_RESPONSE_BYTES as usize,
            )
            .await
        } else {
            crate::external_sources_http::acquire(url).await
        }
    })
    .await
    .map_err(|_| String::from("Public sports feed timed out"))?
    .map_err(str::to_owned)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| String::from("Public sports response time is unavailable"))?
        .as_secs();
    Ok((body, now))
}
