# Sports discovery and typed contests — additive contract

Base: 95ce98cb7ce293cf7a3b91434899e0c7f8e51642. This is an implementation contract, not a qualification or worldwide-coverage claim.

All operations are anonymous reads through the existing shared Sports dispatch. They accept no server URL, account, token, cookie, media URL or entitlement. The native bridge may supply its existing relay decoration, which is validated and ignored. The public HTTP route rejects that decoration.

## Operations

| Operation | Exact fields after operation | Result |
| --- | --- | --- |
| publicSportsDirectory | sport?, cursor? | kind sports or competitions; items[≤20], total, nextCursor |
| publicSportsCompetitionInfo | competitionId | competition metadata and provider-reported capability flags |
| publicSportsCompetition | competitionId, date YYYY-MM-DD, cursor? | events[≤20], total, nextCursor |
| publicSportsEventContests | competitionId, date, eventId, cursor? | event, contests[≤20], total, nextCursor, event-scoped coverage |
| publicSportsContest | competitionId, date, eventId, contestId, participantIds?, cursor?, detail? | event, contest with participants[≤20], nextCursor, identity, event-scoped coverage |

A competition ID is espn:<sport>:<providerLeagueSlug>. The seven old aliases remain accepted and the original four Sports operations are unchanged. Event/contest/participant IDs preserve the exact provider strings, including observed hyphenated tournament and doubles-roster IDs. Each segment is bounded and never contains a URL, slash, query or percent escape.

participantIds is the exact ordered two-participant ID array (canonical home-then-away order for team matches; provider order for athlete/roster matches) for teamMatch and athleteMatch. It is required when reading those matches. It must be omitted for a leaderboard; there is no invented opponent.

Directory rows provide id, providerId espn, sport, name, sourceUrl, dataAuthorization operatorEvidenceRequired. Competition rows additionally provide slug, nameStatus publisherName|providerKey, abbreviation?, legacyLeague?. Core index pages often contain references only. Resolve visible competition names with CompetitionInfo using bounded client concurrency/cache; the fallback provider key is explicit, not a guessed publisher name. Selecting a competition also returns its real name from the scoreboard league envelope.

## Common envelope

schema 1; provider ESPN; fetchedAt RFC3339; competition record (where applicable); date request (where applicable); availability ready|empty|partial|unsupported; stale false for a freshly completed response; sourceUrl is the exact fixed provider request; dataAuthorization operatorEvidenceRequired. unsupportedRecords counts identity-less upstream placeholders. Transport/shape/identity failure is an error, not an empty-day result.

Cursor is opaque, at most 1024 characters. It is bound to the exact operation/competition/date/event/contest/participant selection. Result-page cursors bind ordered provider identities; a changed list requires explicit refresh. A resident UI window should retain at most four 20-row pages.

## Event

id, kind teamMatch|athleteMatch|leaderboard|tournament|unsupported, name, date?, endDate?, status, sourceUrl?, contestCount, participantCount?, participants (at most two preview rows for a single-contest event).

A tournament includes an event with multiple real sessions, bouts or grouped matches. Clients open EventContests and then Contest; a one-contest event can open its single contest directly after retrieving its exact identity. A tournament is not a two-team game.

## Contest

id, kind teamMatch|athleteMatch|leaderboard|unsupported, name?, grouping? {id?,name?}, date?, endDate?, status, round?, participantCount, participants, state, playByPlayAvailable?.

EventContests returns at most two participant previews per contest. Contest returns a complete participant page and nextCursor. A golf field of 147 players is paged without replacing it with a fabricated two-player match.

Status: state pre|in|post|unknown, detail?, period?, clock?, completed?. Raw provider state and clocks are preserved; no state is inferred from a planned start time.

State: optional exact reported possessionParticipantId, downAndDistance, yardsToEndzone, balls, strikes, outs, onFirst/onSecond/onThird. It is empty outside the provider's in-progress state. Null base occupancy is unknown; false is explicitly empty. No player coordinates or animation paths are invented.

## Participant

id, kind team|athlete|roster, name, abbreviation?, shortName?, side? home|away, order?, score?, winner?, segments[], metrics[], members[], logo?.

order is provider display order, not an asserted rank or race position. A metric with a real provider label can establish a position. Roster members have name and optional provider-verified id; no individual ID is invented from a name.

A segment has period?, label?, value, tiebreak?, winner?, children[]. Period and label come from the actual provider record, not array index. Nested round/hole scores are retained to a bounded depth. Metrics have name, label, value. At most 20 named metrics and 256 score-segment nodes are retained per participant, and at most 512 participants/contests are normalized from a 2MiB provider body.

## Coverage

Coverage is event-scoped: event {providerId,competitionId,eventId}, scope event, observedAt, playback sourceOnly, offers[≤32].

Offer: stable id, broadcaster, medium television|radio|online|unknown, reportedCountry?, market?, language?, territory unverified, carriage providerListing, entitlement unknown, playback sourceOnly, sourceUrl. URLs are provider-returned HTTPS ESPN event pages bound to the selected parent event, never extracted streams. An event broadcast listing does not prove every session or bout is carried, regional eligibility, subscription access or a playable radio right.

## Optional detailed team summary

Contest accepts detail:true for the reviewed football/basketball/baseball/hockey/soccer two-team summary format. It requires identical eventId/contestId and exact home-then-away participantIds. Its fixed request is /summary?event=<contestId> on the same validated site.api.espn.com provider path. The existing shared team summary parser is reused with validated sport/league components.

Every contest carries detailCapabilities {summary:boolean, stats:available|notReported, plays:available|notReported|unsupported, state:available|notReported, source:scoreboard|summary}. summary means an adapter is supported for this exact format and selection (numeric parent event equals numeric contest, with two numeric team IDs), not a guarantee of current upstream availability. Unsupported formats must not show a dead play-by-play action. Keep the base contest and resident window visible while details load; retain it with Retry on failure.

Optional detailed fields are stats[] {name,label,home?,away?}, plays[] {id,text,period?,clock?,homeScore?,awayScore?,scoring,teamId?}, latestPlay (exact last emitted play or null), reportedState (the existing bounded SportState DTO), football (the existing FootballPosition DTO), and drives[] (existing FootballDrive DTO). Statistics remain paired to the exact participants. At most 1,000 recent plays, 50 paired statistics and 64 drives are retained under the complete 2MiB response bound. Actual period labels/scores remain in each participant's segments.

## Following and remote activity seam

Shared FollowTarget: {competitionId,participantKind:team|athlete|roster,participantId}. Validation and exact participant matching are provided by Rust. Legacy espn:<legacyLeague>:<teamId> scopes can be converted explicitly.

The existing remote Activity registration model still has a two-team Game and seven-league loop. Its owner must add typed target scopes and typed event/contest activity identity and discover only selected competitions. Widening a string allowlist cannot represent leaderboards or roster matches. This seam remains an implementation task until the API/Island adapter is integrated.

## Source evidence and current limits

Primary observations are retained privately with exact request URLs, timestamps and hashes. Provider discovery currently lists 17 sport categories and 360 competition records; records can be historical. Cricket's directory is empty. A present metadata record does not establish current live coverage.

Observed team formats include NCAA football, women's NCAA basketball, LaLiga, rugby and AFL. ATP returns tournament/grouping/match records and doubles rosters. F1 returns multiple sessions and 22 drivers. UFC returns multiple separate athlete bouts. PGA returns fields up to 147 in the observed sample. Volleyball currently returned identity-less placeholders; those must show unsupported data, not no games.

No endpoint response grants data redistribution or media playback rights. Existing operator-evidence requirements remain. Worldwide regional TV/radio coverage needs a separately evidenced carriage/territory/entitlement source; these provider labels do not supply it.


## Exact envelope and nesting reference

All fields shown below are present unless marked optional. Nullable fields are emitted as JSON null; consumers may decode them as optional. Arrays are emitted even when empty.

- Directory: {schema,provider,kind,sport:null|string,items,total,nextCursor:null|string,availability,fetchedAt,stale:false,sourceUrl,dataAuthorization}. kind is sports or competitions. items use the directory row shapes above.
- CompetitionInfo: {schema,provider,competition,availability,fetchedAt,stale:false,sourceUrl,dataAuthorization,capabilities:{teams:boolean,athletes:boolean,standings:null|boolean,stats:null|boolean,eventShape:"providerDetermined",playback:"sourceOnly"}}. Those flags are metadata reported by the provider, not additional implemented endpoint operations.
- Shared board/detail base: {schema,provider,competition,date:string,fetchedAt,stale:boolean,sourceUrl,dataAuthorization,unsupportedRecords:integer,availability}.
- Competition adds {events:Event[],total:integer,nextCursor:null|string}.
- EventContests adds {event:Event,coverage:Coverage,contests:Contest[],total:integer,nextCursor:null|string}. A known scheduled tournament with no reported contests returns availability empty and reason contestsNotReported; an unrecognized event format returns unsupported.
- Contest adds {event:Event,coverage:Coverage,contest:Contest,identity:{providerId:"espn",competitionId,eventId,contestId,participantIds:null|string[2]},nextCursor:null|string}.
- Detail additions, including detailCapabilities, stats, plays, latestPlay, reportedState, football and drives, live inside contest. They do not replace the event or envelope identity.
- Event has {id,kind,name,date:null|string,endDate:null|string,status,sourceUrl:null|string,contestCount:integer,participantCount:null|integer,participants:Participant[]}.
- Contest has {id,kind,name:null|string,grouping:null|{id:null|string,name:null|string},date:null|string,endDate:null|string,status,round:null|string,participantCount:integer,participants:Participant[],state,playByPlayAvailable:null|boolean,stats:EventStat[],plays:Play[],latestPlay:null|Play,reportedState:null|SportState,football:null|FootballPosition,drives:FootballDrive[],detailCapabilities}.
- Status has {state,detail:null|string,period:null|integer,clock:null|string,completed:null|boolean}. Its key is state, not phase.
- Participant has {id,kind,name,abbreviation:null|string,shortName:null|string,side:null|"home"|"away",order:null|integer,score:null|string,winner:null|boolean,segments:Segment[],metrics:Metric[],members:{id:null|string,name:string}[],logo:null|string}.
- Segment has {period:null|integer,label:null|string,value:string,tiebreak:null|string,winner:null|boolean,children:Segment[]}.
- Coverage has {observedAt,offers:Offer[],scope:"event",playback:"sourceOnly",event:{providerId:"espn",competitionId,eventId}}. It does not claim exact contest-level carriage.


Internal followed discovery uses sports::discovery::followed_contests(input,rawBytes,targets,now), or async sports_http::followed_contests(competitionId,date,targets). It accepts only a no-cursor Competition request and 1–48 unique typed targets for that same canonical competition. It normalizes the complete bounded field and returns at most 32 exact in-progress matching contest envelopes. Unlike public UI pages, this internal service result retains the full bounded participant field so a followed driver/player outside the first 20 entries is not omitted. The service must still project a small typed Activity payload, preserve freshness/expiry/owner fences and obtain optional summary detail where supported. This helper grants no media access and is not a new public operation.
