//! Device source choices are independent from every account and survive sign-out.
use bluefin_catalog::sports::discovery::{CompetitionKey, FollowTarget, legacy_follow_target};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub enabled: bool,
    pub free_tv: bool,
    pub tv_directory: bool,
    pub tv_country: String,
    pub country: String,
    pub sources: BTreeMap<String, bool>,
    pub removed: BTreeSet<String>,
    pub custom_sources: Vec<serde_json::Value>,
    pub sports_league: String,
    pub sports_teams: BTreeSet<String>,
    pub sports_follow_targets: Vec<FollowTarget>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            enabled: true,
            free_tv: true,
            tv_directory: true,
            tv_country: "unselected".into(),
            country: "unselected".into(),
            sources: BTreeMap::new(),
            removed: BTreeSet::new(),
            custom_sources: Vec::new(),
            sports_league: "nhl".into(),
            sports_teams: BTreeSet::new(),
            sports_follow_targets: Vec::new(),
        }
    }
}

fn follow_key(target: &FollowTarget) -> String {
    format!(
        "{}|{}|{}",
        target.competition_id, target.participant_kind, target.participant_id
    )
}
fn legacy_key(target: &FollowTarget) -> Option<String> {
    if target.participant_kind != "team"
        || !(1..=20).contains(&target.participant_id.len())
        || !target
            .participant_id
            .bytes()
            .all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let key = CompetitionKey::parse(&target.competition_id).ok()?;
    Some(format!("espn:{}:{}", key.legacy()?, target.participant_id))
}

fn file() -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("Library/Application Support"));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
    Ok(base
        .ok_or("This device's settings directory is unavailable")?
        .join("Bluefin/public-sources.json"))
}
pub(crate) fn audio_queue_file() -> Result<PathBuf, String> {
    Ok(file()?.with_file_name("public-audio-queue.json"))
}

impl Preferences {
    /// Canonical device follows include legacy shortcuts without creating a second authority.
    pub fn sports_targets(&self) -> Result<Vec<FollowTarget>, String> {
        if self.sports_teams.len() > 256 || self.sports_follow_targets.len() > 256 {
            return Err("Choose at most 256 followed participants".into());
        }
        let mut entries = BTreeMap::new();
        let mut opaque_legacy = 0usize;
        for key in &self.sports_teams {
            if let Some(target) = legacy_follow_target(key) {
                entries.insert(follow_key(&target), target);
            } else {
                opaque_legacy += 1;
            }
        }
        let mut typed = BTreeSet::new();
        for target in &self.sports_follow_targets {
            if !target.valid() || !typed.insert(follow_key(target)) {
                return Err("Saved Sports participant identities are invalid".into());
            }
            entries.insert(follow_key(target), target.clone());
        }
        if entries.len() + opaque_legacy > 256 {
            return Err("Choose at most 256 followed participants".into());
        }
        Ok(entries.into_values().collect())
    }
    pub fn sports_followed(&self, target: &FollowTarget) -> bool {
        target.valid()
            && (legacy_key(target).is_some_and(|key| self.sports_teams.contains(&key))
                || self.sports_follow_targets.contains(target))
    }
    pub fn set_sports_followed(
        &mut self,
        target: &FollowTarget,
        enabled: bool,
    ) -> Result<(), String> {
        if !target.valid() {
            return Err("Choose an exact participant to follow".into());
        }
        let mut next = self.clone();
        next.sports_follow_targets.retain(|saved| saved != target);
        if let Some(key) = legacy_key(target) {
            next.sports_teams.remove(&key);
            if enabled {
                next.sports_teams.insert(key);
            }
        } else if enabled {
            next.sports_follow_targets.push(target.clone());
        }
        next.sports_targets()?;
        self.sports_teams = next.sports_teams;
        self.sports_follow_targets = next.sports_follow_targets;
        Ok(())
    }

    /// Publish a follow selection in memory only after its atomic settings save succeeds.
    pub fn save_sports_followed(
        &mut self,
        target: &FollowTarget,
        enabled: bool,
    ) -> Result<(), String> {
        self.save_sports_followed_with(target, enabled, Self::save)
    }
    fn save_sports_followed_with(
        &mut self,
        target: &FollowTarget,
        enabled: bool,
        save: impl FnOnce(&Self) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut next = self.clone();
        next.set_sports_followed(target, enabled)?;
        save(&next).map_err(|_| {
            "Following could not be saved. The previous selection is unchanged.".to_owned()
        })?;
        *self = next;
        Ok(())
    }

    pub fn load() -> Result<Self, String> {
        let file = file()?;
        match std::fs::metadata(&file) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(_) => return Err("Public source settings could not be read".into()),
            Ok(meta) if !meta.is_file() || meta.len() > 65536 => {
                return Err("Public source settings are invalid".into());
            }
            Ok(_) => {}
        }
        let bytes = std::fs::read(file).map_err(|_| "Public source settings could not be read")?;
        let value: Self =
            serde_json::from_slice(&bytes).map_err(|_| "Public source settings are invalid")?;
        if value.country != "unselected"
            && (value.country.len() != 2
                || !value.country.bytes().all(|ch| ch.is_ascii_uppercase()))
        {
            return Err("Choose a country in public source settings".into());
        }
        if value.tv_country != "unselected"
            && bluefin_catalog::CountryCode::parse(&value.tv_country).is_err()
        {
            return Err("Choose a valid broadcaster country in channel settings".into());
        }
        if value.sources.len() > 128
            || value.removed.len() > 2000
            || value.custom_sources.len() > 32
            || value.sources.keys().any(|id| {
                id.is_empty()
                    || id.len() > 80
                    || !id
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            })
            || value
                .removed
                .iter()
                .any(|id| id.is_empty() || id.len() > 320 || id.chars().any(char::is_control))
        {
            return Err("Public source settings limit".into());
        }
        if !["nhl", "nfl", "nba", "mlb", "wnba", "epl", "mls"]
            .contains(&value.sports_league.as_str())
            || value.sports_teams.len() > 256
            || value.sports_teams.iter().any(|id| {
                id.len() > 80 || !id.starts_with("espn:") || id.chars().any(char::is_control)
            })
        {
            return Err("Sports settings are invalid".into());
        }
        value.sports_targets()?;
        for descriptor in &value.custom_sources {
            bluefin_catalog::external_sources::inspect(&serde_json::json!({"operation":"externalSourceInspect","source":descriptor,"country":value.country}))
                .map_err(|_| "A saved public source is invalid".to_owned())?;
        }
        Ok(value)
    }
    pub fn save(&self) -> Result<(), String> {
        self.sports_targets()?;
        let file = file()?;
        let directory = file
            .parent()
            .ok_or("Public source settings directory is unavailable")?;
        std::fs::create_dir_all(directory)
            .map_err(|_| "Public source settings could not be saved")?;
        let temporary = directory.join(format!(".public-sources-{}.tmp", uuid::Uuid::new_v4()));
        let bytes =
            serde_json::to_vec(self).map_err(|_| "Public source settings could not be encoded")?;
        if bytes.len() > 65536 {
            return Err("Public source settings limit".into());
        }
        let result = (|| {
            use std::io::Write;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut output = options.open(&temporary)?;
            output.write_all(&bytes)?;
            output.sync_all()?;
            std::fs::rename(&temporary, &file)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result.map_err(|_: std::io::Error| {
            "This source setting could not be saved; it applies for this session".into()
        })
    }
}

#[cfg(test)]
mod sports_follow_tests {
    use super::*;
    fn athlete(id: &str) -> FollowTarget {
        FollowTarget {
            competition_id: "espn:tennis:atp".into(),
            participant_kind: "athlete".into(),
            participant_id: id.into(),
        }
    }
    #[test]
    fn explicit_legacy_edit_removes_the_equivalent_typed_follow() {
        let team = legacy_follow_target("espn:nhl:4").unwrap();
        let other = athlete("a");
        let mut prefs = Preferences::default();
        prefs.sports_teams.insert("espn:nhl:4".into());
        prefs.sports_follow_targets = vec![team.clone(), other.clone()];
        assert!(prefs.sports_followed(&team));
        assert_eq!(prefs.sports_targets().unwrap().len(), 2);
        prefs.set_sports_followed(&team, false).unwrap();
        assert!(!prefs.sports_followed(&team));
        assert!(prefs.sports_teams.is_empty());
        assert_eq!(prefs.sports_follow_targets, vec![other]);
        prefs.set_sports_followed(&team, true).unwrap();
        assert!(prefs.sports_teams.contains("espn:nhl:4"));
        assert!(!prefs.sports_follow_targets.contains(&team));
    }
    #[test]
    fn mixed_follow_limit_rejects_the_edit_without_changing_existing_choices() {
        let mut prefs = Preferences::default();
        prefs.sports_teams.insert("espn:nhl:4".into());
        prefs.sports_follow_targets = (0_u16..255).map(|n| athlete(&n.to_string())).collect();
        let before = serde_json::to_value(&prefs).unwrap();
        assert!(prefs.set_sports_followed(&athlete("extra"), true).is_err());
        assert_eq!(serde_json::to_value(&prefs).unwrap(), before);
        prefs.set_sports_followed(&athlete("0"), false).unwrap();
        prefs.set_sports_followed(&athlete("extra"), true).unwrap();
        assert_eq!(prefs.sports_targets().unwrap().len(), 256);
    }
    #[test]
    fn older_settings_default_typed_follows_and_reject_invalid_restored_identities() {
        let mut prefs: Preferences =
            serde_json::from_value(serde_json::json!({"sports_teams":["espn:nhl:4"]})).unwrap();
        assert!(prefs.sports_follow_targets.is_empty());
        assert_eq!(
            prefs.sports_targets().unwrap()[0],
            legacy_follow_target("espn:nhl:4").unwrap()
        );
        prefs
            .set_sports_followed(&athlete("verified-member"), true)
            .unwrap();
        let restored: Preferences =
            serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        assert_eq!(
            restored.sports_targets().unwrap(),
            prefs.sports_targets().unwrap()
        );
        let mut invalid = athlete("a");
        invalid.competition_id = "atp".into();
        prefs.sports_follow_targets.push(invalid);
        assert!(prefs.sports_targets().is_err());
        assert!(serde_json::from_value::<FollowTarget>(serde_json::json!({"competitionId":"espn:tennis:atp","participantKind":"athlete","participantId":"a","token":"private"})).is_err());
    }

    #[test]
    fn failed_follow_save_retains_the_complete_previous_preferences() {
        let target = athlete("verified-member");
        let mut prefs = Preferences::default();
        prefs.country = "US".into();
        prefs.sources.insert("gutenberg".into(), true);
        let before = serde_json::to_value(&prefs).unwrap();
        let mut attempted = None;
        let result = prefs.save_sports_followed_with(&target, true, |next| {
            attempted = Some(serde_json::to_value(next).unwrap());
            Err("Injected atomic rename failure".into())
        });
        assert!(result.unwrap_err().contains("previous selection"));
        assert_eq!(serde_json::to_value(&prefs).unwrap(), before);
        let attempted: Preferences = serde_json::from_value(attempted.unwrap()).unwrap();
        assert!(attempted.sports_followed(&target));
        assert_eq!(attempted.country, "US");
        assert_eq!(attempted.sources.get("gutenberg"), Some(&true));
    }
    #[test]
    fn successful_follow_save_publishes_only_the_exact_saved_candidate() {
        let team = legacy_follow_target("espn:nhl:4").unwrap();
        let other = athlete("verified-member");
        let mut prefs = Preferences::default();
        prefs.sports_teams.insert("espn:nhl:4".into());
        prefs.sports_follow_targets = vec![team.clone(), other.clone()];
        let mut saved = None;
        prefs
            .save_sports_followed_with(&team, false, |next| {
                saved = Some(serde_json::to_value(next).unwrap());
                Ok(())
            })
            .unwrap();
        assert_eq!(Some(serde_json::to_value(&prefs).unwrap()), saved);
        assert!(!prefs.sports_followed(&team));
        assert!(prefs.sports_followed(&other));
        assert!(prefs.sports_teams.is_empty());
    }
    #[test]
    fn invalid_follow_edit_never_calls_the_persistence_boundary() {
        let mut prefs = Preferences::default();
        prefs.sports_follow_targets = (0_u16..256).map(|n| athlete(&n.to_string())).collect();
        let before = serde_json::to_value(&prefs).unwrap();
        let mut called = false;
        assert!(
            prefs
                .save_sports_followed_with(&athlete("extra"), true, |_| {
                    called = true;
                    Ok(())
                })
                .is_err()
        );
        assert!(!called);
        assert_eq!(serde_json::to_value(&prefs).unwrap(), before);
    }
}
