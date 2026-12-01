//! Reproducible offline metadata for hosts which cannot execute Rust locally.
//!
//! The manifest contains only the already reviewed records and their exact
//! plans. It grants no region or source permission: adapters must still apply
//! the user's current master/source switches, explicit country and removals.
use crate::free_libraries::{Request, local_response, sources};
use alloc::{
    collections::{BTreeSet, VecDeque},
    string::{String, ToString},
    vec::Vec,
};
use serde_json::{Value, json};

/// Export complete bundled pages, including every reviewed audiobook chapter.
/// No network, clock, credentials, external source or host configuration is read.
pub fn manifest() -> Result<Value, &'static str> {
    let definitions =
        serde_json::to_value(sources(None)).map_err(|_| "Cannot encode source definitions")?;
    let mut pending = VecDeque::new();
    for source in definitions.as_array().ok_or("Invalid source definitions")? {
        pending.push_back(
            json!({"operation":"freeLibraryBrowse","sourceId":source["id"],
            "country":"US","enabled":true,"freeLibrariesEnabled":true}),
        );
    }
    let mut seen = BTreeSet::<String>::new();
    let mut page_rows = Vec::new();
    let mut plans = Vec::new();
    let mut plan_ids = BTreeSet::new();
    let mut item_count = 0usize;
    while let Some(input) = pending.pop_front() {
        if !seen.insert(input.to_string()) {
            continue;
        }
        if seen.len() > 256 {
            return Err("Too many bundled pages");
        }
        let Some(page) = local_response(&Request::parse(&input)?)? else {
            continue;
        };
        let items = page["items"].as_array().ok_or("Invalid bundled page")?;
        item_count += items.len();
        if item_count > 512 {
            return Err("Too many bundled titles");
        }
        for item in items {
            let id = item["id"].as_str().ok_or("Missing bundled identity")?;
            if item["hasChildren"] == true {
                let mut child = input.clone();
                child
                    .as_object_mut()
                    .ok_or("Invalid bundled request")?
                    .remove("cursor");
                child["parentItemId"] = json!(id);
                pending.push_back(child);
                continue;
            }
            for action in ["play", "download", "read"] {
                if !item["permittedActions"]
                    .as_array()
                    .is_some_and(|actions| actions.iter().any(|value| value == action))
                {
                    continue;
                }
                let key = (
                    input["sourceId"].to_string(),
                    id.to_string(),
                    action.to_string(),
                );
                if !plan_ids.insert(key) {
                    continue;
                }
                let plan_input = json!({"operation":"freeLibraryPlan","sourceId":input["sourceId"],"itemId":id,
                    "country":"US","enabled":true,"freeLibrariesEnabled":true,"action":action});
                if let Some(plan) = local_response(&Request::parse(&plan_input)?)? {
                    plans.push(json!({"sourceId":input["sourceId"],"itemId":id,"action":action,"response":plan}));
                }
            }
        }
        if let Some(cursor) = page["nextCursor"].as_str() {
            let mut next = input.clone();
            next["cursor"] = json!(cursor);
            pending.push_back(next);
        }
        page_rows.push(
            json!({"sourceId":input["sourceId"],"parentItemId":input.get("parentItemId"),
            "cursor":input.get("cursor"),"response":page}),
        );
    }
    let value = json!({"schema":1,"sources":definitions,"pages":page_rows,"plans":plans});
    if value.to_string().len() > 2 * 1024 * 1024 {
        return Err("Bundled catalog exceeds its bound");
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offline_catalog_keeps_complete_chapters_and_country_policy() {
        let value = manifest().unwrap();
        assert!(value["sources"].as_array().unwrap().len() >= 10);
        let sources = value["sources"].as_array().unwrap();
        let librivox = sources
            .iter()
            .find(|source| source["id"] == "librivox")
            .unwrap();
        assert_eq!(librivox["eligibility"]["eligible"], false);
        let chapters: usize = value["pages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|page| page["sourceId"] == "librivox" && page["parentItemId"] == "book-253")
            .map(|page| page["response"]["items"].as_array().unwrap().len())
            .sum();
        assert_eq!(chapters, 37);
        assert!(value["plans"].as_array().unwrap().iter()
            .any(|plan| plan["itemId"] == "book-253-section-124135" && plan["action"] == "play"));
        assert!(!value.to_string().contains("Authorization"));
    }
    #[test]
    fn packaged_roku_and_vega_catalogs_equal_the_exact_shared_export() {
        let expected = manifest().unwrap();
        for packaged in [
            include_str!("../../../apps/bluefin-smarttv/roku/source/reviewed-catalog.json"),
            include_str!("../../../apps/bluefin-smarttv/vega/reviewed-catalog.json"),
        ] {
            let actual: Value = serde_json::from_str(packaged).unwrap();
            assert_eq!(actual, expected);
        }
    }
}
