package org.bluefin.android

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.time.Instant
import java.util.concurrent.atomic.AtomicInteger

/** Normalized contract examples use the identities/shapes retained in shared discovery fixtures.
 * Paging and failure sequences below are deliberately synthetic boundary cases, not provider passes. */
class PublicSportsDiscoveryTest {
    private class Store(owner: Account? = null) : CleanupStore {
        var value = CleanupState(owner = owner)
        override fun load() = value
        override fun begin() {}
        override fun write(state: CleanupState) { value = state }
        override fun end() {}
    }
    private fun reject(action: () -> Unit) {
        try { action(); fail("This malformed or mismatched response must be rejected.") }
        catch (_: Exception) {}
    }
    private fun source(request: PublicSportsDiscoveryRequest, page: Int = 1): String {
        if (request.operation == "publicSportsDirectory") return "https://sports.core.api.espn.com/v2/sports" +
            (request.sport?.let { "/" + it + "/leagues" } ?: "") + "?limit=20&page=" + page
        val key = DiscoveryContract.competition(requireNotNull(request.competitionId))
        if (request.operation == "publicSportsCompetitionInfo") return "https://sports.core.api.espn.com/v2/sports/" +
            key[1] + "/leagues/" + key[2] + "?lang=en&region=us"
        val route = "https://site.api.espn.com/apis/site/v2/sports/" + key[1] + "/" + key[2]
        return if (request.detail) route + "/summary?event=" + request.contestId
            else route + "/scoreboard?dates=" + request.date?.replace("-", "")
    }
    private fun envelope(request: PublicSportsDiscoveryRequest) = JSONObject().put("schema", 1).put("provider", "ESPN")
        .put("fetchedAt", Instant.now().toString()).put("stale", false).put("sourceUrl", source(request))
        .put("dataAuthorization", "operatorEvidenceRequired").put("availability", "ready")
        .put("unsupportedRecords", 0).put("nextCursor", JSONObject.NULL)
    private fun record(id: String, name: String = "Provider competition"): JSONObject {
        val parts = id.split(':')
        val sport = parts[1]
        val row = JSONObject().put("id", id).put("providerId", "espn").put("sport", sport).put("name", name)
            .put("dataAuthorization", "operatorEvidenceRequired")
        if (parts.size == 2) return row.put("sourceUrl", "https://sports.core.api.espn.com/v2/sports/" + sport)
        return row.put("slug", parts[2]).put("nameStatus", "publisherName")
            .put("sourceUrl", "https://sports.core.api.espn.com/v2/sports/" + sport + "/leagues/" + parts[2] + "?lang=en&region=us")
    }
    private fun directory(request: PublicSportsDiscoveryRequest = PublicSportsDiscoveryRequest(), ids: List<String> = listOf("espn:football")) =
        envelope(request).put("kind", if (request.sport == null) "sports" else "competitions")
            .put("sport", request.sport ?: JSONObject.NULL).put("items", JSONArray(ids.map { record(it) })).put("total", ids.size)
    private fun status(state: String = "in") = JSONObject().put("state", state).put("detail", "Reported state")
        .put("period", 1).put("clock", "10:00").put("completed", state == "post")
    private fun participant(id: String, kind: String = "team", side: String? = null) = JSONObject()
        .put("id", id).put("kind", kind).put("name", "Participant " + id).put("abbreviation", JSONObject.NULL)
        .put("shortName", JSONObject.NULL).put("side", side ?: JSONObject.NULL).put("order", JSONObject.NULL)
        .put("score", "1").put("winner", JSONObject.NULL).put("segments", JSONArray()).put("metrics", JSONArray())
        .put("members", JSONArray()).put("logo", JSONObject.NULL)
    private fun event(request: PublicSportsDiscoveryRequest, entries: JSONArray, kind: String = "teamMatch") =
        JSONObject().put("id", request.eventId ?: "401856879").put("kind", kind).put("name", "Current provider event")
            .put("date", "2026-11-29T18:00:00Z").put("endDate", JSONObject.NULL).put("status", status())
            .put("sourceUrl", JSONObject.NULL).put("contestCount", 1).put("participantCount", entries.length())
            .put("participants", JSONArray((0 until minOf(2, entries.length())).map(entries::getJSONObject)))
    private fun play(id: String = "401856879101") = JSONObject().put("id", id).put("text", "Fixture play")
        .put("period", 1).put("clock", "10:00").put("homeScore", "7").put("awayScore", "0")
        .put("scoring", true).put("teamId", "4")
    private fun stat() = JSONObject().put("name", "totalYards").put("label", "Total yards").put("home", "42").put("away", "20")
    private fun contest(request: PublicSportsDiscoveryRequest, entries: JSONArray,
        kind: String = "teamMatch", count: Int = entries.length()): JSONObject {
        val rich = request.detail
        return JSONObject().put("id", request.contestId ?: request.eventId ?: "401856879").put("kind", kind)
            .put("name", "Current provider contest").put("grouping", JSONObject.NULL).put("date", "2026-11-29T18:00:00Z")
            .put("endDate", JSONObject.NULL).put("round", JSONObject.NULL).put("status", status())
            .put("participantCount", count).put("participants", entries).put("state", JSONObject())
            .put("detailCapabilities", JSONObject().put("summary", kind == "teamMatch" &&
                request.competitionId?.substringAfter("espn:")?.substringBefore(':') in setOf("football", "basketball", "baseball", "hockey", "soccer"))
                .put("stats", if (rich) "available" else "notReported").put("plays", if (rich) "available" else "notReported")
                .put("state", if (rich) "available" else "notReported").put("source", if (rich) "summary" else "scoreboard"))
            .put("stats", if (rich) JSONArray().put(stat()) else JSONArray())
            .put("plays", if (rich) JSONArray().put(play()) else JSONArray()).put("latestPlay", if (rich) play() else JSONObject.NULL)
            .put("reportedState", if (rich) JSONObject().put("sport", DiscoveryContract.competition(requireNotNull(request.competitionId))[1])
                .put("phase", "in").put("possessionTeamId", "4").put("latestPlay", play()).put("metrics", JSONArray().put(stat()))
                .put("baseball", JSONObject.NULL) else JSONObject.NULL)
            .put("football", JSONObject.NULL).put("drives", JSONArray())
    }
    private fun selected(competition: String = "espn:football:college-football", detail: Boolean = false) =
        PublicSportsDiscoveryRequest("publicSportsContest", competitionId = competition, date = "2026-11-29",
            eventId = "401856879", contestId = "401856879", participantIds = listOf("4", "30"), detail = detail)
    private fun detail(request: PublicSportsDiscoveryRequest = selected(),
        entries: JSONArray = JSONArray().put(participant("4", side = "home")).put(participant("30", side = "away")),
        kind: String = "teamMatch", count: Int = entries.length()): JSONObject {
        val event = event(request, entries, kind)
        return envelope(request).put("competition", record(requireNotNull(request.competitionId))).put("date", request.date)
            .put("event", event).put("contest", contest(request, entries, kind, count))
            .put("coverage", JSONObject().put("observedAt", Instant.now().toString()).put("scope", "event").put("playback", "sourceOnly")
                .put("offers", JSONArray()).put("event", JSONObject().put("providerId", "espn")
                    .put("competitionId", request.competitionId).put("eventId", request.eventId)))
            .put("identity", JSONObject().put("providerId", "espn").put("competitionId", request.competitionId)
                .put("eventId", request.eventId).put("contestId", request.contestId)
                .put("participantIds", request.participantIds?.let { JSONArray(it) } ?: JSONObject.NULL))
    }
    private fun parse(value: JSONObject, request: PublicSportsDiscoveryRequest = selected()) = PublicSportsDiscoveryPage.parse(value, request)
    private fun jsonComparisonValue(value: Any?): Any? = when (value) {
        is JSONObject -> value.keys().asSequence().associateWith { key -> jsonComparisonValue(value.get(key)) }
        is JSONArray -> (0 until value.length()).map { index -> jsonComparisonValue(value.get(index)) }
        else -> value
    }
    private fun page(index: Int, count: Int = 20, next: Boolean = true, version: String = "", total: Int = 120): PublicSportsDiscoveryPage {
        val request = PublicSportsDiscoveryRequest()
        val ids = (0 until count).map { "espn:sport" + version + (index * 20 + it) }
        val value = directory(request, ids).put("total", total).put("sourceUrl", source(request, index + 1))
            .put("nextCursor", if (next) "cursor" + (index + 1) else JSONObject.NULL)
        return parse(value, request)
    }

    @Test fun discoveryRequestsRejectAccountTransportAndUnsupportedFieldsBeforeDispatch(): Unit = runBlocking {
        var calls = 0
        val core = CoreClient(Store()) { _, _, _ -> calls++; directory() }
        val requests = listOf(PublicSportsDiscoveryRequest(),
            PublicSportsDiscoveryRequest("publicSportsCompetitionInfo", competitionId = "espn:tennis:atp"),
            PublicSportsDiscoveryRequest("publicSportsCompetition", competitionId = "espn:racing:f1", date = "2026-11-29"),
            PublicSportsDiscoveryRequest("publicSportsEventContests", competitionId = "espn:mma:ufc", date = "2026-11-29", eventId = "600062700"),
            selected())
        for (request in requests) for (field in listOf("server", "token", "url", "headers", "relayAllowlist", "clientPlatform")) {
            try { core.publicSportsCall(request.operation, request.fields().put(field, "private")); fail("Private authority must be rejected") }
            catch (_: IllegalArgumentException) {}
        }
        assertEquals(0, calls)
        val leagueCup = PublicSportsDiscoveryRequest("publicSportsCompetition",
            competitionId = "espn:soccer:eng.league_cup", date = "2026-11-29")
        assertEquals("espn:soccer:eng.league_cup", leagueCup.fields().getString("competitionId"))
        DiscoveryContract.source("https://site.api.espn.com/apis/site/v2/sports/soccer/eng.league_cup/scoreboard?dates=20261129", leagueCup)
        val soccer = PublicSportsDiscoveryRequest(sport = "soccer")
        parse(directory(soccer, listOf("espn:soccer:eng.league_cup")), soccer)
        reject { PublicSportsDiscoveryRequest(sport = "soc_cer").fields() }
        reject { selected().copy(competitionId = "espn:soccer:../eng.1").fields() }
        reject { selected().copy(date = "2026-02-29").fields() }
        reject { selected().copy(participantIds = listOf("4", "4")).fields() }
        reject { selected().copy(contestId = "different", detail = true).fields() }
    }

    @Test fun publicDiscoveryUsesAnonymousCoreTransportWithExactSelection(): Unit = runBlocking {
        val owner = Account("https://private.invalid", "viewer", "secret", "device")
        val request = selected(detail = true)
        val core = legacyProtocolFixture(Store(owner)) { op, fields, authority ->
            assertEquals(request.operation, op); assertNull(authority)
            assertEquals(jsonComparisonValue(request.fields()), jsonComparisonValue(fields))
            detail(request)
        }
        val result = core.publicSportsDiscovery(request)
        assertEquals("4", result.contest!!.participants[0].id)
        assertEquals("summary", result.contest.capabilities.source)
        assertEquals(owner, core.account)
    }

    @Test fun exactEventContestCompetitionAndOrderedParticipantFieldsCannotBeSubstituted() {
        val request = selected()
        for (mutate in listOf<(JSONObject) -> Unit>(
            { it.getJSONObject("identity").put("eventId", "401000000") },
            { it.getJSONObject("contest").put("id", "401000000") },
            { it.put("competition", record("espn:football:nfl")) },
            { it.getJSONObject("identity").put("participantIds", JSONArray(listOf("30", "4"))) },
            { it.getJSONObject("contest").put("participants", JSONArray().put(participant("30", side = "away")).put(participant("4", side = "home"))) }
        )) { val value = detail(); mutate(value); reject { parse(value, request) } }
    }

    @Test fun typedTennisRosterPreservesVerifiedMemberIdsAndUnnumberedSetScores() {
        val request = selected("espn:tennis:atp").copy(eventId = "339-2026", contestId = "187505",
            participantIds = listOf("2725-2434", "12657-2375"))
        fun roster(id: String, first: String, second: String) = participant(id, "roster").put("members", JSONArray()
            .put(JSONObject().put("id", first).put("name", "First athlete"))
            .put(JSONObject().put("id", second).put("name", "Second athlete")))
            .put("segments", JSONArray().put(JSONObject().put("period", JSONObject.NULL).put("label", JSONObject.NULL)
                .put("value", "3").put("tiebreak", "4").put("winner", false).put("children", JSONArray())))
        val result = parse(detail(request, JSONArray().put(roster("2725-2434", "2725", "2434"))
            .put(roster("12657-2375", "12657", "2375")), "athleteMatch"), request)
        val participant = result.contest!!.participants.first()
        assertNull(participant.side); assertNull(participant.segments.first().period)
        assertEquals("2725", participant.members.first().id)
        assertTrue(DiscoveryFollowTarget(request.competitionId!!, "athlete", "2725").matches(request.competitionId, participant))
        assertFalse(DiscoveryFollowTarget("espn:tennis:wta", "athlete", "2725").matches(request.competitionId, participant))
        assertFalse(DiscoveryFollowTarget(request.competitionId, "team", "2725-2434").matches(request.competitionId, participant))
    }

    @Test fun leaderboardRemainsAFieldWithoutInventedHomeAwayOrTwoParticipantSelection() {
        val request = selected("espn:racing:f1").copy(eventId = "600057450", contestId = "401839138", participantIds = null)
        val rows = JSONArray((1..20).map { participant(it.toString(), "athlete") })
        val result = parse(detail(request, rows, "leaderboard", 22), request)
        assertEquals(22, result.contest!!.participantCount); assertEquals(20, result.contest.participants.size)
        assertNull(result.contest.selectionIds); assertTrue(result.contest.participants.all { it.side == null })
        assertFalse(result.contest.capabilities.summary)
        reject { parse(detail(request, rows, "leaderboard", 22), request.copy(participantIds = listOf("1", "2"))) }
    }

    @Test fun exactSourceOnlyCoverageRejectsWrongSportAndPlaybackAuthority() {
        val request = selected()
        val url = "https://www.espn.com/college-football/game/_/gameId/401856879"
        val value = detail().also { it.getJSONObject("event").put("sourceUrl", url) }
        val offer = JSONObject().put("id", "espn-listing:" + "a".repeat(64)).put("broadcaster", "Reported radio")
            .put("medium", "radio").put("reportedCountry", "US").put("market", "national").put("language", "en")
            .put("territory", "unverified").put("carriage", "providerListing").put("entitlement", "unknown")
            .put("playback", "sourceOnly").put("sourceUrl", url)
        value.getJSONObject("coverage").put("offers", JSONArray().put(offer))
        assertEquals("radio", parse(value).coverage!!.offers.single().medium)
        reject { DiscoveryContract.eventURL(url.replace("college-football", "soccer"), request.competitionId!!, request.eventId!!) }
        offer.put("playback", "playable"); reject { parse(value) }
        offer.put("playback", "sourceOnly").put("reportedCountry", "us"); reject { parse(value) }
    }

    @Test fun latestPlayMustMatchEveryEmittedFieldAndCurrentPhase() {
        val request = selected(detail = true)
        val substitutions = mapOf<String, Any>("id" to "999", "text" to "Other play", "period" to 2, "clock" to "9:59",
            "homeScore" to "8", "awayScore" to "2", "scoring" to false, "teamId" to "30")
        for ((field, replacement) in substitutions) {
            val value = detail(request)
            value.getJSONObject("contest").getJSONObject("reportedState").getJSONObject("latestPlay").put(field, replacement)
            reject { parse(value, request) }
        }
        val phase = detail(request)
        phase.getJSONObject("contest").getJSONObject("reportedState").put("phase", "post")
        reject { parse(phase, request) }
        val possession = detail(request)
        possession.getJSONObject("contest").getJSONObject("reportedState").put("possessionTeamId", "99")
        reject { parse(possession, request) }
    }

    @Test fun baseballFalseAndUnknownRemainDistinctAndRequireCurrentPlayIdentity() {
        val request = selected("espn:baseball:mlb", true)
        val value = detail(request)
        val baseball = JSONObject().put("playId", "401856879101").put("inning", 7).put("half", "top")
            .put("balls", 2).put("strikes", 1).put("outs", 2).put("onFirst", false)
            .put("onSecond", JSONObject.NULL).put("onThird", true)
        value.getJSONObject("contest").getJSONObject("reportedState").put("baseball", baseball)
        val parsed = parse(value, request).contest!!.reported!!.baseball!!
        assertEquals(false, parsed.first); assertNull(parsed.second); assertEquals(true, parsed.third)
        baseball.put("playId", "999"); reject { parse(value, request) }
        baseball.put("playId", "401856879101").put("inning", 51); reject { parse(value, request) }
    }

    @Test fun sharedSummaryAndDisplayedScalarBoundsAreEnforced() {
        val request = selected(detail = true)
        val value = detail(request)
        value.getJSONObject("contest").put("stats", JSONArray((0..50).map { stat().put("name", "metric" + it) }))
        reject { parse(value, request) }
        val plays = detail(request)
        plays.getJSONObject("contest").put("plays", JSONArray((0..1000).map { play((1000 + it).toString()) }))
        reject { parse(plays, request) }
        val scalar = detail()
        scalar.getJSONObject("contest").getJSONArray("participants").getJSONObject(0).put("shortName", "x".repeat(129))
        reject { parse(scalar) }
        val state = detail()
        state.getJSONObject("contest").put("status", status("post")).put("state", JSONObject().put("onFirst", false))
        reject { parse(state) }
    }

    @Test fun retainedWindowBoundsPayloadsAndRestoresEarlierPositionsWithoutMovingLaterMarkers() {
        val window = PublicSportsDiscoveryWindow(PublicSportsDiscoveryRequest())
        for (index in 0..5) window.accept(requireNotNull(window.point(index)), page(index, next = index < 5))
        assertEquals(4, window.pageCount); assertEquals(80, window.retainedRowCount); assertEquals(120, window.rowCount)
        assertNull(window.row(0)); assertNotNull(window.row(100)); assertNull(window.frontier)
        val earlier = requireNotNull(window.point(1))
        window.accept(earlier, page(1))
        assertEquals("espn:sport20", window.row(20)!!.row.id)
        assertEquals(120, window.rowCount); assertEquals("cursor5", window.point(5)!!.cursor); assertNull(window.frontier)
        assertTrue(window.pageCount <= 4 && window.retainedRowCount <= 80)
    }

    @Test fun failedEarlierPageRetriesItsExactCursorAndKeepsTerminalGeometry(): Unit = runBlocking {
        val state = PublicSportsDiscoveryLoad(PublicSportsDiscoveryRequest())
        for (index in 0..5) state.load(requireNotNull(state.window.point(index)), current = { true }) { _, _, _ -> page(index, next = index < 5) }
        val earlier = requireNotNull(state.window.point(1))
        state.load(earlier, current = { true }) { _, cursor, _ -> assertEquals("cursor1", cursor); error("Network failure") }
        assertEquals(earlier, state.retryPoint); assertEquals(120, state.window.rowCount); assertNotNull(state.problem)
        state.load(requireNotNull(state.retryPoint), current = { true }) { _, cursor, _ ->
            assertEquals("cursor1", cursor); page(1)
        }
        assertNull(state.problem); assertNotNull(state.window.row(20)); assertEquals("cursor5", state.window.point(5)!!.cursor)
        assertNull(state.window.frontier)
    }

    @Test fun emptyEarlierBackfillContinuesItsImmediateSuccessorNotTheLastResidentPage(): Unit = runBlocking {
        val state = PublicSportsDiscoveryLoad(PublicSportsDiscoveryRequest())
        for (index in 0..5) state.window.accept(requireNotNull(state.window.point(index)),
            page(index, count = if (index == 1) 0 else 20, next = index < 5, total = 100))
        val requested = mutableListOf<String?>()
        state.load(requireNotNull(state.window.point(1)), current = { true }) { _, cursor, _ ->
            requested += cursor
            when (cursor) { "cursor1" -> page(1, 0, total = 100); "cursor2" -> page(2, total = 100); else -> error("Skipped the immediate page") }
        }
        assertEquals(listOf("cursor1", "cursor2"), requested)
        assertEquals(100, state.window.rowCount); assertNull(state.window.frontier)
    }

    @Test fun fiveEmptyBudgetRetainsNextUnconsumedPointForExplicitContinuation(): Unit = runBlocking {
        val state = PublicSportsDiscoveryLoad(PublicSportsDiscoveryRequest())
        var calls = 0
        state.load(state.window.first, current = { true }) { _, _, _ -> page(calls++, 0, total = 1) }
        assertEquals(5, calls); assertEquals(5, state.retryPoint!!.index); assertEquals("cursor5", state.retryPoint!!.cursor)
        assertTrue(state.continueEmpty); assertNotNull(state.problem); assertFalse(state.retryReset)
        state.load(requireNotNull(state.retryPoint), current = { true }) { _, cursor, _ ->
            assertEquals("cursor5", cursor); page(5, 1, false, total = 1)
        }
        assertNull(state.problem); assertEquals(1, state.window.rowCount)
    }

    @Test fun failedRefreshRetainsOldRowsAndRetriesItsPrivateCandidate(): Unit = runBlocking {
        val state = PublicSportsDiscoveryLoad(PublicSportsDiscoveryRequest())
        state.load(state.window.first, current = { true }) { _, _, _ -> page(0, 2, false, total = 2) }
        val old = state.window
        state.load(state.window.first, reset = true, current = { true }) { _, _, _ -> error("Offline") }
        assertSame(old, state.window); assertTrue(state.retryReset)
        state.retry(current = { true }) { _, _, _ -> page(0, 2, false, "new", total = 2) }
        assertNotSame(old, state.window); assertEquals("espn:sportnew0", state.window.row(0)!!.row.id)
        assertNull(state.problem); assertFalse(state.retryReset)
    }

    @Test fun retiredViewCannotPublishReplyOrFetchItsContinuation(): Unit = runBlocking {
        val state = PublicSportsDiscoveryLoad(PublicSportsDiscoveryRequest())
        var current = true; var calls = 0
        try {
            state.load(state.window.first, current = { current }) { _, _, _ ->
                calls++; current = false; page(0, 0)
            }
            fail("The retired view must cancel.")
        } catch (_: CancellationException) {}
        assertEquals(1, calls); assertNull(state.response); assertEquals(0, state.window.rowCount)
    }

    @Test fun accountSwitchAfterPublicReadCannotPublishDiscoveredData(): Unit = runBlocking {
        lateinit var core: CoreClient
        core = legacyProtocolFixture(Store(Account("https://private.invalid", "viewer", "secret", "device"))) { _, _, authority ->
            assertNull(authority); runBlocking { core.beginSignOut() }; directory()
        }
        try { core.publicSportsDiscovery(PublicSportsDiscoveryRequest()); fail("The old account context must retire.") }
        catch (_: CancellationException) {}
        assertNull(core.account)
    }

    @Test fun currentSummarySurvivesBasePollingAndDetailFailure(): Unit = runBlocking {
        val request = selected()
        val state = PublicSportsDiscoveryLoad(request)
        state.load(state.window.first, current = { true }) { _, _, _ -> parse(detail(request), request) }
        state.loadDetails({ true }) { selected, _, _ -> parse(detail(selected), selected) }
        val previous = state.details
        assertNotNull(previous)
        state.load(state.window.first, current = { true }) { _, _, _ ->
            val fresh = detail(request)
            fresh.getJSONObject("contest").getJSONArray("participants").getJSONObject(0).put("score", "10")
            parse(fresh, request)
        }
        assertSame(previous, state.details)
        state.loadDetails({ true }) { _, _, _ -> error("Summary failed") }
        assertSame(previous, state.details); assertNotNull(state.detailProblem); assertTrue(state.detailsStale)
        assertEquals("10", state.response!!.contest!!.participants.first().score)
        assertEquals("1", state.details!!.contest!!.participants.first().score)
    }

    @Test fun detailReplyAfterInvalidationIsDiscarded(): Unit = runBlocking {
        val request = selected()
        val state = PublicSportsDiscoveryLoad(request)
        state.load(state.window.first, current = { true }) { _, _, _ -> parse(detail(request), request) }
        state.loadDetails({ true }) { selected, _, _ -> state.invalidate(); parse(detail(selected), selected) }
        assertNull(state.details)
    }

    @Test fun typedFollowingKeepsKindsVerifiedMembersAndLegacyPreferenceAuthority() {
        val roster = DiscoveryParticipant.parse(participant("2725-2434", "roster").put("members", JSONArray()
            .put(JSONObject().put("id", "2725").put("name", "First athlete"))
            .put(JSONObject().put("id", JSONObject.NULL).put("name", "Unverified member"))))
        val target = DiscoveryFollowTarget("espn:tennis:atp", "athlete", "2725")
        assertEquals(target, DiscoveryFollowTarget.fromKey(target.key))
        assertTrue(target.matches("espn:tennis:atp", roster))
        assertFalse(target.copy(participantId = "2434").matches("espn:tennis:atp", roster))
        val old = DiscoveryFollowTarget.legacy("ESPN/nhl/team/4")!!
        assertEquals("espn:hockey:nhl", old.competitionId); assertEquals("ESPN/nhl/team/4", old.legacyKey())
        assertNull(target.legacyKey()); assertNull(DiscoveryFollowTarget.fromKey("espn:tennis:atp|athlete|../1"))
    }

    @Test fun metadataHydrationHasTwoGlobalSlotsEvenAcrossSeparateCallers(): Unit = runBlocking {
        val entered = Channel<Unit>(Channel.UNLIMITED)
        val release = CompletableDeferred<Unit>()
        val active = AtomicInteger(); val peak = AtomicInteger(); val calls = AtomicInteger()
        val core = CoreClient(Store()) { operation, fields, authority ->
            assertNull(authority); assertEquals("publicSportsCompetitionInfo", operation)
            val n = active.incrementAndGet(); peak.updateAndGet { maxOf(it, n) }; calls.incrementAndGet()
            try {
                runBlocking { entered.send(Unit); release.await() }
                val request = PublicSportsDiscoveryRequest(operation, competitionId = fields.getString("competitionId"))
                envelope(request).put("competition", record(requireNotNull(request.competitionId)))
            } finally { active.decrementAndGet() }
        }
        val jobs = (0..3).map { index -> async {
            core.publicSportsDiscovery(PublicSportsDiscoveryRequest("publicSportsCompetitionInfo", competitionId = "espn:soccer:league" + index))
        } }
        try {
            withTimeout(5000) { entered.receive(); entered.receive() }
            assertEquals(2, calls.get())
        } finally { release.complete(Unit) }
        jobs.awaitAll(); assertEquals(2, peak.get()); assertEquals(4, calls.get())
    }

    @Test fun exactPublisherLeagueUnderscoreIsAcceptedOnlyInsideCompetitionSlug() {
        val key = "espn:soccer:eng.league_cup"
        val request = PublicSportsDiscoveryRequest("publicSportsCompetitionInfo", competitionId = key)
        assertEquals(key, request.fields().getString("competitionId"))
        val info = parse(envelope(request).put("competition", record(key)), request)
        assertEquals(key, info.competition!!.id)
        val directoryRequest = PublicSportsDiscoveryRequest(sport = "soccer")
        assertEquals(key, parse(directory(directoryRequest, listOf(key)), directoryRequest).records.single().id)
        assertEquals(key, DiscoveryFollowTarget.fromKey(key + "|team|359")!!.competitionId)
        for (invalid in listOf("espn:soc_cer:eng.1", "espn:soccer:_eng", "espn:soccer:eng..1",
            "espn:soccer:eng.", "espn:soccer:eng/1", "espn:soccer:eng%2f1", "espn:soccer:eng\\n",
            "espn:soccer:engé", "espn:soccer:" + "a".repeat(65))) {
            reject { PublicSportsDiscoveryRequest("publicSportsCompetitionInfo", competitionId = invalid).fields() }
            assertNull(DiscoveryFollowTarget.fromKey(invalid + "|team|359"))
        }
    }

    @Test fun optionalReportedLatestMayBeAbsentButAnySuppliedPlayMustMatch() {
        val request = selected(detail = true)
        val input = detail(request)
        input.getJSONObject("contest").getJSONObject("reportedState").remove("latestPlay")
        assertNull(parse(input, request).contest!!.reported!!.latest)
        input.getJSONObject("contest").getJSONObject("reportedState").put("latestPlay", play().put("text", "Substituted"))
        reject { parse(input, request) }
    }

    @Test fun driveMembershipIsFootballOnlyAndUniqueWithinTheEmittedPlaySet() {
        val request = selected(detail = true)
        fun drive(id: String = "9") = JSONObject().put("id", id).put("teamId", "4")
            .put("description", "Reported drive").put("result", "Touchdown").put("scoring", true)
            .put("playIds", JSONArray().put("401856879101"))
        val valid = detail(request)
        valid.getJSONObject("contest").put("drives", JSONArray().put(drive()))
        assertEquals(listOf("401856879101"), parse(valid, request).contest!!.drives.single().plays)
        val duplicateWithin = JSONObject(valid.toString())
        duplicateWithin.getJSONObject("contest").getJSONArray("drives").getJSONObject(0)
            .put("playIds", JSONArray().put("401856879101").put("401856879101"))
        reject { parse(duplicateWithin, request) }
        val duplicateAcross = JSONObject(valid.toString())
        duplicateAcross.getJSONObject("contest").getJSONArray("drives").put(drive("10"))
        reject { parse(duplicateAcross, request) }
        val foreign = JSONObject(valid.toString())
        foreign.getJSONObject("contest").getJSONArray("drives").getJSONObject(0).put("playIds", JSONArray().put("999"))
        reject { parse(foreign, request) }
        val hockey = selected("espn:hockey:nhl", detail = true)
        val wrongSport = detail(hockey)
        wrongSport.getJSONObject("contest").put("drives", JSONArray().put(drive()))
        reject { parse(wrongSport, hockey) }
    }

    @Test fun pageTotalsAndTerminalBoundariesCannotMoveAnAcceptedWindow() {
        val request = PublicSportsDiscoveryRequest()
        val window = PublicSportsDiscoveryWindow(request)
        window.accept(window.first, page(0, total = 40))
        val next = requireNotNull(window.point(1))
        reject { window.accept(next, page(1, 20, false, total = 50)) }
        reject { window.accept(next, page(1, 20, true, total = 40)) }
        reject { window.accept(next, page(1, 20, false, total = 30)) }
        reject { window.accept(window.first, page(0, total = 60)) }
        assertEquals(20, window.rowCount); assertEquals(1, window.pageCount)
        window.accept(next, page(1, 20, false, total = 40))
        assertEquals(40, window.rowCount); assertNull(window.frontier)
    }

    @Test fun emptyRefreshThenFailureKeepsOldWindowAndRetriesTheFailedContinuation(): Unit = runBlocking {
        val state = PublicSportsDiscoveryLoad(PublicSportsDiscoveryRequest())
        state.load(state.window.first, current = { true }) { _, _, _ -> page(0, 2, false, total = 2) }
        val oldWindow = state.window; val oldResponse = state.response
        val seen = mutableListOf<String?>()
        state.load(state.window.first, reset = true, current = { true }) { _, cursor, _ ->
            seen += cursor
            if (cursor == null) page(0, 0, total = 1) else error("Continuation failed")
        }
        assertEquals(listOf(null, "cursor1"), seen)
        assertSame(oldWindow, state.window); assertSame(oldResponse, state.response)
        assertEquals("cursor1", state.retryPoint!!.cursor); assertTrue(state.retryReset)
        state.retry(current = { true }) { _, cursor, _ ->
            assertEquals("cursor1", cursor); page(1, 1, false, "new", total = 1)
        }
        assertNotSame(oldWindow, state.window); assertEquals(1, state.window.rowCount)
        assertNull(state.problem); assertFalse(state.retryReset)
    }

    @Test fun fiveEmptyRefreshPagesKeepOldContentUntilExplicitContinuationSucceeds(): Unit = runBlocking {
        val state = PublicSportsDiscoveryLoad(PublicSportsDiscoveryRequest())
        state.load(state.window.first, current = { true }) { _, _, _ -> page(0, 2, false, total = 2) }
        val previous = state.window; var calls = 0
        state.load(state.window.first, reset = true, current = { true }) { _, _, _ -> page(calls++, 0, total = 1) }
        assertSame(previous, state.window); assertEquals(5, calls); assertTrue(state.continueEmpty)
        assertEquals("cursor5", state.retryPoint!!.cursor); assertTrue(state.retryReset)
        state.retry(current = { true }) { _, cursor, _ ->
            assertEquals("cursor5", cursor); page(5, 1, false, "new", total = 1)
        }
        assertNotSame(previous, state.window); assertNull(state.problem)
        assertEquals("espn:sportnew100", state.window.row(0)!!.row.id)
    }

    @Test fun routeAuthorityDoesNotAdoptAnAccountDuringRecomposition() {
        val first = Account("https://first.invalid", "viewer", "token", "device")
        val second = Account("https://second.invalid", "viewer", "different", "device")
        val route = DiscoveryRoute("Explore sports", PublicSportsDiscoveryRequest(), first)
        route.firstIndex = 19; route.offset = 8
        assertTrue(route.accepts(first)); assertFalse(route.accepts(second)); assertFalse(route.accepts(null))
        assertEquals(first, route.owner); assertEquals(19, route.firstIndex); assertEquals(8, route.offset)
        val guest = DiscoveryRoute("Explore sports", PublicSportsDiscoveryRequest(), null)
        assertTrue(guest.accepts(null)); assertFalse(guest.accepts(first))
    }

    @Test fun metadataHydrationSelectionContainsOnlyCurrentlyVisibleRecords() {
        val window = PublicSportsDiscoveryWindow(PublicSportsDiscoveryRequest())
        window.accept(window.first, page(0))
        val visible = window.recordsAt(listOf(7, 8, 8, 90, -1))
        assertEquals(listOf("espn:sport7", "espn:sport8"), visible.map { it.id })
        assertTrue(window.recordsAt(emptyList()).isEmpty())
    }

    private class FollowStore(initial: DiscoveryFollowingSnapshot) : DiscoveryFollowingStorage {
        var value = initial
        var failures = 0
        var writes = 0
        var listener: (() -> Unit)? = null
        override fun read() = value
        override fun write(value: DiscoveryFollowingSnapshot): Boolean {
            writes++; this.value = value
            listener?.invoke()
            return if (failures > 0) { failures--; false } else true
        }
    }

    @Test fun invalidOrOverLimitFollowsArePreservedAndCannotBeOverwrittenFromEmptyState() {
        val valid = DiscoveryFollowTarget("espn:tennis:atp", "athlete", "1")
        for (raw in listOf(setOf("not-a-target"), (0..256).map { valid.copy(participantId = it.toString()).key }.toSet())) {
            val before = DiscoveryFollowingSnapshot(raw, null, null)
            val store = FollowStore(before); val owner = DiscoveryFollowingOwner(store)
            assertTrue(owner.read().isEmpty()); assertNotNull(owner.problem)
            owner.set(valid, true, "Observed participant")
            assertEquals(0, store.writes); assertEquals(before, store.value); assertNotNull(owner.problem)
        }
    }

    @Test fun legacyTypedTargetsMigrateWithoutDisappearingOrRevivingAfterUnfollow() {
        val legacy = DiscoveryFollowTarget("espn:hockey:nhl", "team", "4")
        val athlete = DiscoveryFollowTarget("espn:tennis:atp", "athlete", "2725")
        val store = FollowStore(DiscoveryFollowingSnapshot(setOf(legacy.key), null, null))
        val owner = DiscoveryFollowingOwner(store)
        assertEquals(setOf(legacy), owner.read())
        owner.set(athlete, true, "Observed athlete")
        assertEquals(setOf(legacy.legacyKey()), store.value.teams)
        assertEquals(setOf(athlete.key), store.value.typed)
        owner.set(legacy, false, null)
        assertEquals(setOf(athlete), owner.read())
        assertTrue(store.value.teams.orEmpty().isEmpty()); assertFalse(legacy.key in store.value.typed.orEmpty())
    }

    @Test fun failedCommitListenersAndRollbackKeepTheExactPreviousThreeValues() {
        val legacy = DiscoveryFollowTarget("espn:hockey:nhl", "team", "4")
        val added = DiscoveryFollowTarget("espn:tennis:atp", "athlete", "2725")
        val before = DiscoveryFollowingSnapshot(null, setOf(requireNotNull(legacy.legacyKey())), null)
        val store = FollowStore(before); val owner = DiscoveryFollowingOwner(store)
        assertEquals(setOf(legacy), owner.read())
        val observed = mutableListOf<Set<DiscoveryFollowTarget>>()
        store.listener = { observed += owner.read() }
        store.failures = 1; owner.set(added, true, "Observed athlete")
        assertEquals(2, store.writes); assertEquals(before, store.value)
        assertTrue(observed.all { it == setOf(legacy) }); assertEquals(setOf(legacy), owner.read())
        assertNotNull(owner.problem)
        owner.set(added, true, "Observed athlete")
        assertEquals(setOf(legacy, added), owner.read()); assertNull(owner.problem)
    }

    @Test fun repeatedRollbackFailureKeepsPublishedSelectionAndDoesNotOverwriteAnotherEditor() {
        val old = DiscoveryFollowTarget("espn:tennis:atp", "athlete", "1")
        val added = old.copy(participantId = "2")
        val store = FollowStore(DiscoveryFollowingSnapshot(setOf(old.key), null, null))
        val owner = DiscoveryFollowingOwner(store); owner.read()
        store.failures = 2; owner.set(added, true, null)
        assertEquals(setOf(old), owner.read()); assertNotNull(owner.problem)
        val foreign = DiscoveryFollowingSnapshot(setOf(old.copy(participantId = "3").key), null, null)
        store.value = foreign
        owner.set(added, true, null)
        assertEquals(2, store.writes); assertEquals(foreign, store.value)
        assertEquals(setOf(old), owner.read())
    }

    @Test fun combinedLegacyAndTypedLimitRejectsThe257thSelectionWithoutTruncation() {
        val base = DiscoveryFollowTarget("espn:tennis:atp", "athlete", "0")
        val typed = (0..254).map { base.copy(participantId = it.toString()).key }.toSet()
        val team = DiscoveryFollowTarget("espn:hockey:nhl", "team", "4")
        val store = FollowStore(DiscoveryFollowingSnapshot(typed, setOf(requireNotNull(team.legacyKey())), null))
        val owner = DiscoveryFollowingOwner(store)
        assertEquals(256, owner.read().size)
        owner.set(base.copy(participantId = "999"), true, null)
        assertEquals(0, store.writes); assertNotNull(owner.problem); assertEquals(256, owner.read().size)
        owner.set(team, false, null)
        assertEquals(255, owner.read().size); assertFalse(team in owner.read())
    }


    @Test fun summarySourceAndCapabilityCannotBeDowngradedOrAttachedToScoreboardData() {
        val detailed = selected(detail = true)
        val value = detail(detailed)
        value.getJSONObject("contest").getJSONObject("detailCapabilities").put("summary", false)
        reject { parse(value, detailed) }
        val wrongSource = detail(detailed)
        wrongSource.getJSONObject("contest").getJSONObject("detailCapabilities").put("source", "scoreboard")
        reject { parse(wrongSource, selected()) }
        val repeatedMetric = detail(detailed)
        repeatedMetric.getJSONObject("contest").getJSONObject("reportedState").put("metrics", JSONArray().put(stat()).put(stat()))
        reject { parse(repeatedMetric, detailed) }
    }

    @Test fun reportedFootballFirstDownKeepsTheSharedTextAndPositionBounds() {
        val request = selected(detail = true)
        val input = detail(request)
        val position = JSONObject().put("possessionTeamId", "4").put("yardsToEndzone", 70)
            .put("downAndDistance", "x".repeat(256))
            .put("firstDown", JSONObject().put("yardsToGain", 10).put("yardsToEndzone", 60))
        input.getJSONObject("contest").put("football", position)
        assertEquals(60, parse(input, request).contest!!.football!!.firstDown)
        position.getJSONObject("firstDown").put("yardsToEndzone", 61)
        reject { parse(input, request) }
        position.getJSONObject("firstDown").put("yardsToEndzone", 60)
        position.put("downAndDistance", "x".repeat(257))
        reject { parse(input, request) }
    }

}
