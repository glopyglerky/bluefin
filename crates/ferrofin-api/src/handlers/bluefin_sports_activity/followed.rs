//! Anonymous push-to-start scopes. A scope carries only provider team keys and
//! authority to notify its installation on the fixed Live Activity topic.
use std::collections::{BTreeSet, HashSet};

use bluefin_catalog::sports::{
    Event, Scoreboard,
    discovery::{FollowTarget, legacy_follow_target},
    utc_date,
};

use super::{
    ActivitySnapshot, Deserialize, Duration, Feed, Game, HashMap, IpAddr, MAX_GAMES, Mutex,
    Registry, Service, StatusCode, StreamExt, Uuid, Value, apns, hex, hmac, json, now, stream,
    typed, watch,
};

pub(super) const PATH: &str = "/Bluefin/Public/v1/sports-activity/followed";
// Compact JSON for 48 maximum-width canonical targets and the largest
// token, UUIDs, counters, and timestamps. Keep in sync with iOS enrollment.
pub(super) const MAX_ENROLLMENT_BODY: usize = 13_367;
pub(super) const LEASE_SECONDS: u64 = 7 * 24 * 60 * 60;
pub(super) const DISCOVERY_SECONDS: u64 = 120;
const REQUEST_SECONDS: u64 = 120;
const LIVE_GAME_SECONDS: u64 = 8 * 60 * 60;
const CONTEST_ATTEMPT_SECONDS: u64 = LEASE_SECONDS;
const MAX_TEAMS: usize = 48;
const MAX_STARTS: usize = 32;
const PROOF: &[u8] = b"Bluefin followed score scope v1";
const LEAGUES: [&str; 7] = ["nhl", "nfl", "nba", "mlb", "wnba", "epl", "mls"];

fn team_key(value: &str) -> Option<(&str, &str)> {
    let (league, team) = value.strip_prefix("espn:")?.split_once(':')?;
    (LEAGUES.contains(&league)
        && (1..=20).contains(&team.len())
        && team.bytes().all(|byte| byte.is_ascii_digit()))
    .then_some((league, team))
}

#[derive(Clone, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Scope {
    id: Uuid,
    #[serde(default, deserialize_with = "distinct_team_keys")]
    teams: BTreeSet<String>,
    #[serde(default)]
    targets: Vec<FollowTarget>,
    token: String,
}

fn distinct_team_keys<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeSet<String>, D::Error> {
    let entries = Vec::<String>::deserialize(deserializer)?;
    let count = entries.len();
    let keys: BTreeSet<_> = entries.into_iter().collect();
    if keys.len() != count {
        return Err(serde::de::Error::custom("duplicate followed team"));
    }
    Ok(keys)
}

impl Scope {
    fn valid(&self) -> bool {
        self.id.get_version_num() == 4
            && (1..=MAX_TEAMS).contains(&(self.teams.len() + self.targets.len()))
            && self.teams.iter().all(|value| team_key(value).is_some())
            && self.targets.iter().enumerate().all(|(index, target)| {
                target.valid()
                    && !self.targets[..index].contains(target)
                    && !self
                        .teams
                        .iter()
                        .any(|team| legacy_follow_target(team).as_ref() == Some(target))
            })
            && (32..=256).contains(&self.token.len())
            && self.token.len().is_multiple_of(2)
            && hex(&self.token)
    }

    fn follows(&self, game: &Game) -> bool {
        self.teams
            .contains(&format!("espn:{}:{}", game.league, game.home_id))
            || self
                .teams
                .contains(&format!("espn:{}:{}", game.league, game.away_id))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Change {
    epoch: Uuid,
    id: Uuid,
    secret: String,
    issued_at: u64,
    expires_at: u64,
    revision: u32,
    scope: Option<Scope>,
}

impl Change {
    pub(super) fn valid(&self, epoch: Uuid, now: u64) -> bool {
        self.epoch == epoch
            && self.id.get_version_num() == 4
            && self.secret.len() == 64
            && hex(&self.secret)
            && self.revision != 0
            && self.issued_at <= now.saturating_add(5)
            && now.saturating_sub(self.issued_at) <= REQUEST_SECONDS
            && self.expires_at > now.max(self.issued_at)
            && self.expires_at <= self.issued_at.saturating_add(LEASE_SECONDS)
            && self.scope.as_ref().is_none_or(Scope::valid)
    }
}

pub(super) struct Lease {
    pub(super) peer: IpAddr,
    proof: hmac::Tag,
    revision: u32,
    issued_at: u64,
    expires_at: u64,
    scope: Option<Scope>,
    cancelled: watch::Sender<bool>,
    // Hash the most recent token so a removed or inactive token cannot be
    // enrolled by a second capability while the first record is retained.
    token_proof: Option<hmac::Tag>,
    attempted: HashMap<Game, u64>,
    contests: HashMap<(String, String, String), ContestAttempt>,
}

struct ContestAttempt {
    scope: Uuid,
    contest: typed::ContestAddress,
    targets: Vec<FollowTarget>,
    time: u64,
}

fn token_proof(token: &str) -> hmac::Tag {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, PROOF), token.as_bytes())
}

impl Lease {
    fn cancel(&mut self) {
        self.cancelled.send_replace(true);
        self.scope = None;
    }

    pub(super) fn uses_token(&self, token: &str) -> bool {
        self.token_proof
            .as_ref()
            .is_some_and(|proof| proof.as_ref() == token_proof(token).as_ref())
    }

    pub(super) fn retain(&mut self, now: u64) -> bool {
        self.attempted
            .retain(|_, time| now.saturating_sub(*time) < LIVE_GAME_SECONDS);
        self.contests
            .retain(|_, attempt| now.saturating_sub(attempt.time) < CONTEST_ATTEMPT_SECONDS);
        if self.expires_at <= now {
            self.cancel();
        }
        self.expires_at > now || !self.attempted.is_empty() || !self.contests.is_empty()
    }

    pub(super) fn activity_targets(
        &self,
        registration: &typed::Registration,
        now: u64,
    ) -> Option<&[FollowTarget]> {
        let scope = self.scope.as_ref()?;
        let attempt = self.contests.get(&registration.contest.key())?;
        (self.expires_at > now
            && scope.id == registration.scope
            && attempt.scope == registration.scope
            && attempt.contest == registration.contest
            && attempt
                .targets
                .iter()
                .all(|target| scope.targets.contains(target)))
        .then_some(attempt.targets.as_slice())
    }

    pub(super) fn authorizes(
        &self,
        registration: &typed::Registration,
        proof: &hmac::Key,
        now: u64,
    ) -> bool {
        hmac::verify(proof, PROOF, self.proof.as_ref()).is_ok()
            && self.activity_targets(registration, now).is_some()
    }

    fn wants(&self, game: &Game, now: u64) -> bool {
        self.expires_at > now
            && self.scope.as_ref().is_some_and(|scope| scope.follows(game))
            && !self.attempted.contains_key(game)
            && !self.contests.contains_key(&legacy_key(game))
            && self.attempted.len() + self.contests.len() < MAX_STARTS
    }
}

impl Registry {
    pub(super) fn change_follow(&mut self, change: Change, peer: IpAddr, now: u64) -> StatusCode {
        self.expire(now);
        let key = hmac::Key::new(hmac::HMAC_SHA256, change.secret.as_bytes());
        if let Some(lease) = self.follows.get(&change.id) {
            if hmac::verify(&key, PROOF, lease.proof.as_ref()).is_err() {
                return StatusCode::NOT_FOUND;
            }
            if let (Some(previous), Some(next)) = (&lease.scope, &change.scope)
                && previous.id == next.id
                && (!previous.targets.is_empty() || !next.targets.is_empty())
                && previous != next
            {
                return StatusCode::CONFLICT;
            }
            if change.revision <= lease.revision {
                return if change.revision == lease.revision
                    && change.issued_at == lease.issued_at
                    && (change.scope == lease.scope
                        && (change.scope.is_none() || change.expires_at == lease.expires_at))
                {
                    StatusCode::NO_CONTENT
                } else {
                    StatusCode::CONFLICT
                };
            }
        } else if !self.has_capacity(peer) {
            return StatusCode::TOO_MANY_REQUESTS;
        }
        if let Some(scope) = &change.scope {
            if self.follows.iter().any(|(id, lease)| {
                *id != change.id
                    && lease
                        .scope
                        .as_ref()
                        .is_some_and(|current| current.id == scope.id)
            }) {
                return StatusCode::CONFLICT;
            }
            if self
                .leases
                .values()
                .any(|lease| lease.token.as_ref() == Some(&scope.token))
                || self
                    .follows
                    .iter()
                    .any(|(id, lease)| *id != change.id && lease.uses_token(&scope.token))
            {
                return StatusCode::CONFLICT;
            }
        }
        let lease = self.follows.entry(change.id).or_insert_with(|| Lease {
            peer,
            proof: hmac::sign(&key, PROOF),
            revision: 0,
            issued_at: 0,
            expires_at: 0,
            scope: None,
            cancelled: watch::channel(false).0,
            token_proof: None,
            attempted: HashMap::new(),
            contests: HashMap::new(),
        });
        lease.cancel();
        lease.revision = change.revision;
        lease.issued_at = change.issued_at;
        lease.expires_at = if change.scope.is_some() {
            change.expires_at
        } else {
            now + REQUEST_SECONDS + 6
        };
        if let Some(scope) = &change.scope {
            lease.token_proof = Some(token_proof(&scope.token));
        }
        lease.cancelled = watch::channel(false).0;
        lease.scope = change.scope;
        self.expire(now); // Immediately fence typed update workers from a retired scope.
        StatusCode::NO_CONTENT
    }

    fn claim_starts(&mut self, game: &Game, used: &mut HashSet<Uuid>, now: u64) -> Vec<Start> {
        self.expire(now);
        let mut starts = Vec::new();
        for (id, lease) in &mut self.follows {
            if !lease.wants(game, now) || !used.insert(*id) {
                continue;
            }
            let Some(scope) = &lease.scope else { continue };
            // Claim before I/O. APNs cannot tell us whether an interrupted
            // request reached the device, so never resend this exact game.
            lease.attempted.insert(game.clone(), now);
            starts.push(Start {
                id: *id,
                revision: lease.revision,
                scope: scope.id,
                token: scope.token.clone(),
                expires_at: lease.expires_at,
                cancelled: lease.cancelled.subscribe(),
            });
        }
        starts
    }
    fn claim_contests(
        &mut self,
        contest: &typed::ContestAddress,
        report: &typed::Report,
        used: &mut HashSet<Uuid>,
        now: u64,
    ) -> Vec<(Start, Vec<FollowTarget>, typed::Content)> {
        self.expire(now);
        let key = contest.key();
        let mut starts = Vec::new();
        for (id, lease) in &mut self.follows {
            let Some(scope) = &lease.scope else {
                continue;
            };
            if used.contains(id)
                || lease.expires_at <= now
                || lease.contests.contains_key(&key)
                || lease.attempted.keys().any(|game| legacy_key(game) == key)
                || lease.contests.len() + lease.attempted.len() >= MAX_STARTS
            {
                continue;
            }
            let targets = report.matched(&scope.targets);
            let Some(snapshot) = report.score(&targets).filter(|snapshot| {
                !snapshot.finished && now.saturating_sub(snapshot.observed_at) < 45
            }) else {
                continue;
            };
            lease.contests.insert(
                key.clone(),
                ContestAttempt {
                    scope: scope.id,
                    contest: contest.clone(),
                    targets: targets.clone(),
                    time: now,
                },
            );
            used.insert(*id);
            starts.push((
                Start {
                    id: *id,
                    revision: lease.revision,
                    scope: scope.id,
                    token: scope.token.clone(),
                    expires_at: lease.expires_at,
                    cancelled: lease.cancelled.subscribe(),
                },
                targets,
                snapshot,
            ));
        }
        starts
    }
}

struct Start {
    id: Uuid,
    scope: Uuid,
    revision: u32,
    token: String,
    expires_at: u64,
    cancelled: watch::Receiver<bool>,
}

pub(super) fn feed_time(text: &str) -> Option<u64> {
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()?
        .timestamp()
        .try_into()
        .ok()
}

fn fresh<T>(feed: &Feed<T>, league: &str, now: u64) -> bool {
    !feed.stale
        && feed.schema == 1
        && feed.provider == "ESPN"
        && feed.league == league
        && feed_time(&feed.fetched_at)
            .is_some_and(|time| time <= now.saturating_add(5) && now.saturating_sub(time) <= 45)
}

fn live_game(event: &Event, league: &str, now: u64) -> Option<Game> {
    if event.league != league || event.status.state.as_deref() != Some("in") {
        return None;
    }
    let time = feed_time(event.date.as_deref()?)?;
    if time > now.saturating_add(5 * 60) || now.saturating_sub(time) >= LIVE_GAME_SECONDS {
        return None;
    }
    let game = Game {
        league: league.into(),
        id: event.id.clone(),
        home_id: event.home.team.id.clone(),
        away_id: event.away.team.id.clone(),
    };
    bluefin_catalog::sports::prepare(&game.request()).ok()?;
    Some(game)
}

async fn live_games(league: &'static str, date: String) -> Vec<Game> {
    let request = json!({"operation":"publicSportsScoreboard", "league":league, "date":date});
    let Ok(value) = bluefin_catalog::sports_http::read(&request).await else {
        return vec![];
    };
    let Ok(feed) = serde_json::from_value::<Feed<Scoreboard>>(value) else {
        return vec![];
    };
    let time = now();
    if !fresh(&feed, league, time) {
        return vec![];
    }
    feed.data
        .events
        .iter()
        .filter_map(|event| live_game(event, league, time))
        .collect()
}

fn legacy_key(game: &Game) -> (String, String, String) {
    let competition = bluefin_catalog::sports::discovery::CompetitionKey::parse(&game.league)
        .map(|key| key.id())
        .unwrap_or_default();
    (competition, game.id.clone(), game.id.clone())
}

impl Service {
    pub(super) async fn discover_followed(&self) {
        let used = Mutex::new(HashSet::new());
        tokio::join!(self.discover_legacy(&used), self.discover_typed(&used));
    }

    async fn discover_typed(&self, used: &Mutex<HashSet<Uuid>>) {
        let time = now();
        let mut groups = std::collections::BTreeMap::<String, Vec<FollowTarget>>::new();
        {
            let Ok(mut registry) = self.registry.lock() else {
                return;
            };
            registry.expire(time);
            for target in registry
                .follows
                .values()
                .filter_map(|lease| lease.scope.as_ref())
                .flat_map(|scope| &scope.targets)
            {
                let group = groups.entry(target.competition_id.clone()).or_default();
                if !group.contains(target) {
                    group.push(target.clone());
                }
            }
        }
        if groups.is_empty() {
            return;
        }
        let mut batches = Vec::new();
        for (competition, mut targets) in groups {
            targets.sort_unstable_by(|left, right| {
                (&left.participant_kind, &left.participant_id)
                    .cmp(&(&right.participant_kind, &right.participant_id))
            });
            batches.extend(
                targets
                    .chunks(MAX_TEAMS)
                    .map(|batch| (competition.clone(), batch.to_vec())),
            );
        }
        let rotation = (time / DISCOVERY_SECONDS) as usize % batches.len();
        batches.rotate_left(rotation);
        let requests = batches
            .into_iter()
            .take(MAX_GAMES)
            .flat_map(|(competition, targets)| {
                [time, time.saturating_sub(86_400)]
                    .into_iter()
                    .filter_map(move |day| {
                        Some((competition.clone(), utc_date(day).ok()?, targets.clone()))
                    })
            })
            .collect::<Vec<_>>();
        let work = stream::iter(requests)
            .map(|(competition, date, targets)| typed::discover(competition, date, targets))
            .buffer_unordered(2);
        tokio::pin!(work);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(18);
        let mut checked = HashSet::new();
        while let Ok(Some(contests)) = tokio::time::timeout_at(deadline, work.next()).await {
            for (contest, report) in contests {
                let key = contest.key();
                if checked.len() == MAX_GAMES && !checked.contains(&key) {
                    continue;
                }
                checked.insert(key);
                let starts = {
                    let (Ok(mut registry), Ok(mut used)) = (self.registry.lock(), used.lock())
                    else {
                        return;
                    };
                    registry.claim_contests(&contest, &report, &mut used, now())
                };
                stream::iter(starts)
                    .for_each_concurrent(2, |(start, targets, score)| {
                        let contest = &contest;
                        async move {
                            let observed = score.observed_at;
                            self.deliver_payload(start, observed, |scope, time| {
                                apns::contest_start_payload(contest, scope, &targets, &score, time)
                            })
                            .await;
                        }
                    })
                    .await;
            }
        }
    }

    async fn discover_legacy(&self, used: &Mutex<HashSet<Uuid>>) {
        let time = now();
        let mut leagues: Vec<&'static str> = {
            let Ok(mut registry) = self.registry.lock() else {
                return;
            };
            registry.expire(time);
            LEAGUES
                .into_iter()
                .filter(|league| {
                    registry
                        .follows
                        .values()
                        .filter_map(|lease| lease.scope.as_ref())
                        .any(|scope| {
                            scope
                                .teams
                                .iter()
                                .any(|key| team_key(key).is_some_and(|(value, _)| value == *league))
                        })
                })
                .collect::<Vec<_>>()
        };
        if leagues.is_empty() {
            return;
        }
        // Rotate the first league so a slow provider cannot always starve
        // the same competition when the shared refresh budget expires.
        let offset = (time / DISCOVERY_SECONDS) as usize % leagues.len();
        leagues.rotate_left(offset);
        let mut candidates = Vec::new();
        {
            // Build the bounded futures before awaiting. Each operation starts
            // only when buffer_unordered polls it, with at most two active.
            let mut requests = Vec::with_capacity(leagues.len() * 2);
            for day in [time, time.saturating_sub(86_400)] {
                let Ok(date) = utc_date(day) else {
                    continue;
                };
                for &league in &leagues {
                    requests.push(live_games(league, date.clone()));
                }
            }
            let boards = stream::iter(requests).buffer_unordered(2);
            tokio::pin!(boards);
            let deadline = tokio::time::Instant::now() + Duration::from_secs(9);
            while let Ok(Some(games)) = tokio::time::timeout_at(deadline, boards.next()).await {
                candidates.extend(games);
            }
        }
        candidates.sort_unstable_by(|a, b| {
            (&a.league, &a.id, &a.home_id, &a.away_id)
                .cmp(&(&b.league, &b.id, &b.home_id, &b.away_id))
        });
        candidates.dedup();
        {
            let Ok(registry) = self.registry.lock() else {
                return;
            };
            candidates.retain(|game| {
                registry
                    .follows
                    .values()
                    .any(|lease| lease.wants(game, now()))
            });
        }
        for game in candidates.into_iter().take(MAX_GAMES) {
            let Ok(value) = bluefin_catalog::sports_http::read(&game.request()).await else {
                continue;
            };
            let Ok(feed) = serde_json::from_value(value) else {
                continue;
            };
            let time = now();
            if !fresh(&feed, &game.league, time) {
                continue;
            }
            let Some(score) =
                ActivitySnapshot::from_feed(&game, feed, time).filter(|score| !score.finished)
            else {
                continue;
            };
            let starts = {
                let (Ok(mut registry), Ok(mut used)) = (self.registry.lock(), used.lock()) else {
                    return;
                };
                registry.claim_starts(&game, &mut used, time)
            };
            stream::iter(starts)
                .for_each_concurrent(2, |start| self.deliver_start(start, &game, &score))
                .await;
        }
    }

    async fn deliver_start(&self, start: Start, game: &Game, score: &ActivitySnapshot) {
        self.deliver_payload(start, score.observed_at, |scope, time| {
            apns::start_payload(game, scope, score, time)
        })
        .await;
    }

    async fn deliver_payload(
        &self,
        mut start: Start,
        observed_at: u64,
        payload: impl FnOnce(Uuid, u64) -> Value,
    ) {
        let time = now();
        if *start.cancelled.borrow()
            || start.expires_at <= time
            || time.saturating_sub(observed_at) >= 45
        {
            return;
        }
        let body = payload(start.scope, time);
        let result = tokio::select! {
            biased;
            _ = start.cancelled.changed() => return,
            result = self.sender.send_payload(&start.token, body, false, time, start.expires_at.min(time + 15)) => result,
        };
        if matches!(result, apns::Outcome::InvalidToken)
            && let Ok(mut registry) = self.registry.lock()
            && let Some(lease) = registry.follows.get_mut(&start.id)
            && lease.revision == start.revision
        {
            lease.cancel();
            registry.expire(now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::ActivityGame;
    use super::*;

    fn enrollment(epoch: Uuid, id: Uuid, revision: u32, token: char) -> Change {
        Change {
            epoch,
            id,
            revision,
            secret: "a".repeat(64),
            issued_at: 100,
            expires_at: 100 + LEASE_SECONDS,
            scope: Some(Scope {
                id: Uuid::new_v4(),
                teams: ["espn:nfl:11".to_owned()].into(),
                targets: Vec::new(),
                token: token.to_string().repeat(64),
            }),
        }
    }

    fn game() -> Game {
        Game {
            league: "nfl".into(),
            id: "123".into(),
            home_id: "11".into(),
            away_id: "12".into(),
        }
    }

    #[test]
    fn exact_contest_attempt_cannot_be_replayed_or_updated_by_an_unrelated_lease() {
        let (contest, target, record) = typed::tests::leaderboard();
        let time = feed_time("2026-11-29T12:00:00Z").unwrap();
        let report = typed::tests::projection(&contest, &target, &record, time).unwrap();
        let mut registry = Registry::default();
        let epoch = Uuid::new_v4();
        let id = Uuid::new_v4();
        let peer = "192.0.2.1".parse().unwrap();
        let mut enroll = enrollment(epoch, id, 1, 'b');
        enroll.issued_at = time;
        enroll.expires_at = time + 3600;
        let scope = enroll.scope.as_mut().unwrap();
        scope.teams.clear();
        scope.targets = vec![target];
        let scope = scope.id;
        let secret = enroll.secret.clone();
        assert!(enroll.valid(epoch, time));
        assert_eq!(
            registry.change_follow(enroll, peer, time),
            StatusCode::NO_CONTENT
        );
        let starts = registry.claim_contests(&contest, &report, &mut HashSet::new(), time);
        assert_eq!(starts.len(), 1);
        assert!(
            registry
                .claim_contests(&contest, &report, &mut HashSet::new(), time + 1)
                .is_empty()
        );

        let registration = typed::Registration {
            contest: contest.clone(),
            scope,
        };
        let mut update = super::super::tests::change_for(epoch, Uuid::new_v4(), 1, Some('c'));
        update.expires_at = time + 1200;
        update.game = ActivityGame::Contest(registration.clone());
        update.secret = "e".repeat(64);
        assert_eq!(registry.change(update, peer, time), StatusCode::NOT_FOUND);
        let mut update = super::super::tests::change_for(epoch, Uuid::new_v4(), 1, Some('c'));
        let update_id = update.id;
        update.expires_at = time + 1200;
        update.game = ActivityGame::Contest(registration);
        update.secret = secret;
        assert_eq!(registry.change(update, peer, time), StatusCode::NO_CONTENT);
        let cancelled = registry.leases[&update_id].cancelled.subscribe();

        let mut removed = enrollment(epoch, id, 2, 'b');
        removed.issued_at = time + 1;
        removed.expires_at = time + 3600;
        removed.scope = None;
        assert_eq!(
            registry.change_follow(removed, peer, time + 1),
            StatusCode::NO_CONTENT
        );
        assert!(*cancelled.borrow());
        assert!(*starts[0].0.cancelled.borrow());
        assert!(
            registry
                .claim_contests(&contest, &report, &mut HashSet::new(), time + 1)
                .is_empty()
        );
    }

    #[test]
    fn exact_team_and_league_are_required_and_the_same_game_is_claimed_once() {
        let mut registry = Registry::default();
        let peer = "192.0.2.3".parse().unwrap();
        let epoch = Uuid::new_v4();
        let id = Uuid::new_v4();
        let original = enrollment(epoch, id, 1, 'b');
        assert!(original.valid(epoch, 100));
        let mut repeated = enrollment(epoch, id, 1, 'b');
        repeated.scope = original.scope.clone();
        assert_eq!(
            registry.change_follow(original, peer, 100),
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            registry.change_follow(repeated, peer, 100),
            StatusCode::NO_CONTENT
        );
        let mut other = game();
        other.league = "nhl".into();
        assert!(
            registry
                .claim_starts(&other, &mut HashSet::new(), 100)
                .is_empty()
        );
        other.league = "nfl".into();
        other.home_id = "111".into();
        assert!(
            registry
                .claim_starts(&other, &mut HashSet::new(), 100)
                .is_empty()
        );
        let starts = registry.claim_starts(&game(), &mut HashSet::new(), 100);
        assert_eq!(starts.len(), 1);
        assert_eq!(starts[0].id, id);
        assert!(
            registry
                .claim_starts(&game(), &mut HashSet::new(), 101)
                .is_empty()
        );

        let rotated = enrollment(epoch, id, 2, 'c');
        assert_eq!(
            registry.change_follow(rotated, peer, 102),
            StatusCode::NO_CONTENT
        );
        assert!(*starts[0].cancelled.borrow());
        assert!(
            registry
                .claim_starts(&game(), &mut HashSet::new(), 102)
                .is_empty()
        );
        let mut second = game();
        second.id = "124".into();
        let newer = registry.claim_starts(&second, &mut HashSet::new(), 102);
        assert_eq!(newer.len(), 1);
        assert_eq!(newer[0].token, "c".repeat(64));
    }

    #[test]
    fn retired_scope_cancels_queued_delivery_and_cannot_be_reopened_by_a_late_request() {
        let mut registry = Registry::default();
        let peer = "192.0.2.3".parse().unwrap();
        let epoch = Uuid::new_v4();
        let id = Uuid::new_v4();
        let early = enrollment(epoch, id, 1, 'b');
        let repeated_scope = early.scope.clone();
        assert_eq!(
            registry.change_follow(early, peer, 100),
            StatusCode::NO_CONTENT
        );
        let starts = registry.claim_starts(&game(), &mut HashSet::new(), 100);
        let mut removal = enrollment(epoch, id, 2, 'b');
        removal.scope = None;
        assert_eq!(
            registry.change_follow(removal, peer, 101),
            StatusCode::NO_CONTENT
        );
        assert!(*starts[0].cancelled.borrow());

        let mut replay = enrollment(epoch, id, 1, 'b');
        replay.scope = repeated_scope;
        assert_eq!(
            registry.change_follow(replay, peer, 102),
            StatusCode::CONFLICT
        );
        let mut wrong_secret = enrollment(epoch, id, 3, 'c');
        wrong_secret.secret = "d".repeat(64);
        assert_eq!(
            registry.change_follow(wrong_secret, peer, 102),
            StatusCode::NOT_FOUND
        );
        let mut other = game();
        other.id = "124".into();
        assert!(
            registry
                .claim_starts(&other, &mut HashSet::new(), 103)
                .is_empty()
        );
        let replay_after_tombstone = enrollment(epoch, id, 1, 'b');
        assert!(!replay_after_tombstone.valid(epoch, 101 + REQUEST_SECONDS + 5));
    }

    #[test]
    fn expiry_and_shared_peer_quota_are_enforced() {
        let mut registry = Registry::default();
        let peer = "192.0.2.3".parse().unwrap();
        let epoch = Uuid::new_v4();
        let mut short = enrollment(epoch, Uuid::new_v4(), 1, 'a');
        short.expires_at = 105;
        assert_eq!(
            registry.change_follow(short, peer, 100),
            StatusCode::NO_CONTENT
        );
        let lease = registry.claim_starts(&game(), &mut HashSet::new(), 100);
        assert_eq!(lease.len(), 1);
        registry.expire(105);
        assert!(*lease[0].cancelled.borrow());

        for (index, token) in ['b', 'c', 'd'].into_iter().enumerate() {
            let change = enrollment(epoch, Uuid::new_v4(), 1, token);
            assert_eq!(
                registry.change_follow(change, peer, 106),
                StatusCode::NO_CONTENT,
                "{index}"
            );
        }
        let mut update = super::super::tests::change_for(epoch, Uuid::new_v4(), 1, Some('e'));
        update.expires_at = 106 + super::super::LEASE_SECONDS;
        assert_eq!(
            registry.change(update, peer, 106),
            StatusCode::TOO_MANY_REQUESTS
        );
        registry.expire(100 + LIVE_GAME_SECONDS);
        assert!(registry.has_capacity(peer));
    }

    #[test]
    fn scoreboards_ignore_stale_scheduled_or_substituted_candidates() {
        let fixture = serde_json::from_value::<Feed<Scoreboard>>(json!({
            "schema":1, "provider":"ESPN", "league":"nfl", "fetchedAt":"2026-11-29T20:01:00Z",
            "stale":false, "events":[{
                "league":"nfl", "id":"123", "name":"Away at Home", "date":"2026-11-29T20:00:00Z",
                "status":{"state":"in"}, "home":{"id":"11", "name":"Home", "score":"7"},
                "away":{"id":"12", "name":"Away", "score":"3"}, "broadcasts":[], "stats":[], "plays":[]
            }]
        })).unwrap();
        let time = feed_time("2026-11-29T20:01:00Z").unwrap();
        assert!(fresh(&fixture, "nfl", time));
        assert!(!fresh(&fixture, "nhl", time));
        assert!(!fresh(&fixture, "nfl", time + 46));
        let mut event = fixture.data.events[0].clone();
        assert!(live_game(&event, "nfl", time).is_some_and(|value| value == game()));
        assert!(live_game(&event, "nfl", time + LIVE_GAME_SECONDS).is_none());
        event.status.state = Some("pre".into());
        assert!(live_game(&event, "nfl", time).is_none());
        event.status.state = Some("post".into());
        assert!(live_game(&event, "nfl", time).is_none());
        assert!(team_key("espn:nfl:11:12").is_none());
    }
}
