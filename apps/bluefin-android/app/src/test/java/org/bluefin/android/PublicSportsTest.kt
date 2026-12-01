package org.bluefin.android

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

/** Normalized shared-contract examples derived from the reviewed NHL provider fixtures. */
class PublicSportsTest {
    private class Store(owner: Account? = null) : CleanupStore {
        var state = CleanupState(owner = owner)
        override fun load() = state
        override fun begin() {}
        override fun write(state: CleanupState) { this.state = state }
        override fun end() {}
    }
    private fun team(home: Boolean = true) = JSONObject().put("id", if (home) "4" else "30")
        .put("name", if (home) "Chicago Blackhawks" else "Minnesota Wild")
        .put("shortName", if (home) "Blackhawks" else "Wild").put("abbreviation", if (home) "CHI" else "MIN")
        .put("score", "0").put("record", JSONObject.NULL).put("color", JSONObject.NULL)
        .put("logo", "https://a.espncdn.com/i/teamlogos/nhl/500/scoreboard/" + if (home) "chi.png" else "min.png")
    private fun event() = JSONObject().put("id", "401892823").put("league", "nhl")
        .put("name", "Minnesota Wild at Chicago Blackhawks").put("shortName", "MIN @ CHI")
        .put("date", "2026-11-29T19:00:00Z")
        .put("status", JSONObject().put("state", "pre").put("detail", "Sun, November 29th at 2:00 PM EST")
            .put("period", 0).put("clock", "0:00"))
        .put("home", team()).put("away", team(false)).put("venue", "United Center")
        .put("broadcasts", JSONArray()).put("stats", JSONArray()).put("plays", JSONArray())
    private fun envelope() = JSONObject().put("schema", 1).put("provider", "ESPN").put("league", "nhl")
        .put("fetchedAt", "2026-11-29T13:00:00Z").put("stale", false)
    private fun scoreboard(rows: JSONArray = JSONArray().put(event())) = envelope().put("events", rows)
    private fun standings() = envelope().put("groups", JSONArray().put(JSONObject().put("id", "7").put("name", "Eastern Conference")
        .put("entries", JSONArray().put(JSONObject().put("team", team()).put("rank", JSONObject.NULL)
            .put("stats", JSONObject().put("wins", "10").put("losses", "5").put("points", "23"))))))

    @Test fun allPublicReadsIgnoreConnectedAuthorityAndRetainExactNormalizedIdentities() = runBlocking {
        val owner = Account("https://private.invalid", "viewer", "private-token", "device")
        val seen = mutableListOf<String>()
        val core = legacyProtocolFixture(Store(owner)) { operation, fields, account ->
            seen += operation
            assertNull(account)
            assertFalse(fields.has("server")); assertFalse(fields.has("token")); assertFalse(fields.has("cacheRoot"))
            assertFalse(fields.has("headers")); assertFalse(fields.has("iroh"))
            assertEquals("nhl", fields.getString("league"))
            when (operation) {
                "publicSportsScoreboard" -> { assertEquals("2026-11-29", fields.getString("date")); scoreboard() }
                "publicSportsEvent" -> {
                    assertEquals("4", fields.getJSONObject("event").getString("homeId"))
                    assertEquals("30", fields.getJSONObject("event").getString("awayId"))
                    assertFalse(fields.getJSONObject("event").has("url"))
                    envelope().put("event", event())
                }
                "publicSportsTeams" -> envelope().put("teams", JSONArray().put(team()).put(team(false)))
                "publicSportsStandings" -> standings()
                else -> error("Unexpected authenticated operation")
            }
        }
        val game = core.publicSportsScoreboard(PublicSportsLeague.NHL, "2026-11-29").data.single()
        assertTrue(core.publicSportsEvent(game).data.sameGame(game))
        assertEquals(2, core.publicSportsTeams(PublicSportsLeague.NHL).data.size)
        assertEquals("23", core.publicSportsStandings(PublicSportsLeague.NHL).data.single().entries.single().stats["points"])
        assertEquals(listOf("publicSportsScoreboard", "publicSportsEvent", "publicSportsTeams", "publicSportsStandings"), seen)
        assertEquals(owner, core.account)
    }

    @Test fun invalidSelectorsAndPrivateFieldsFailBeforeDispatch() = runBlocking {
        var calls = 0
        val core = legacyProtocolFixture(Store()) { _, _, _ -> calls++; scoreboard() }
        for (date in listOf("2026-02-30", "2026-1-1", "https://private.invalid/", "1899-12-31")) {
            try { core.publicSportsScoreboard(PublicSportsLeague.NHL, date); fail("Invalid date must fail") }
            catch (_: IllegalArgumentException) {}
        }
        for (field in listOf("token", "server", "headers", "account", "eventId", "url", "cacheRoot")) {
            val input = JSONObject().put("league", "nhl").put("date", "2026-11-29").put(field, "private")
            try { core.publicSportsCall("publicSportsScoreboard", input); fail("Private fields must fail") }
            catch (_: IllegalArgumentException) {}
        }
        assertEquals(0, calls)
        assertTrue(publicSportsDate("2028-02-29")); assertFalse(publicSportsDate("2027-02-29"))
    }

    @Test fun retiredViewAndSignOutDiscardLatePublicReplies() = runBlocking {
        var current = true
        val core = legacyProtocolFixture(Store()) { _, _, _ -> current = false; scoreboard() }
        try { core.publicSportsScoreboard(PublicSportsLeague.NHL, "2026-11-29") { current }; fail("Retired view must not accept data") }
        catch (_: CancellationException) {}
        lateinit var connected: CoreClient
        connected = legacyProtocolFixture(Store(Account("https://private.invalid", "viewer", "token", "device"))) { _, _, _ ->
            runBlocking { connected.beginSignOut() }
            scoreboard()
        }
        try { connected.publicSportsScoreboard(PublicSportsLeague.NHL, "2026-11-29"); fail("Previous account lifetime must retire") }
        catch (_: CancellationException) {}
        assertNull(connected.account)
    }

    @Test fun emptyDayIsAValidFeedWhileProviderFailureRemainsAnError() = runBlocking {
        val core = legacyProtocolFixture(Store()) { _, _, _ -> scoreboard(JSONArray()) }
        val empty = core.publicSportsScoreboard(PublicSportsLeague.NHL, "2026-11-29")
        assertTrue(empty.data.isEmpty()); assertFalse(empty.stale)
        val failed = legacyProtocolFixture(Store()) { _, _, _ -> error("Provider unavailable") }
        try { failed.publicSportsScoreboard(PublicSportsLeague.NHL, "2026-11-29"); fail("Failure cannot become an empty day") }
        catch (_: IllegalStateException) {}
    }

    @Test fun gameDetailsCannotReplaceLeagueEventOrHomeAwayIdentity() {
        val expected = PublicSportsEvent.parse(event(), PublicSportsLeague.NHL)
        for (mutation in listOf(
            event().put("id", "401000001"), event().put("league", "nba"),
            event().put("home", team(false)).put("away", team())
        )) assertThrows(IllegalArgumentException::class.java) {
            PublicSportsFeed.event(envelope().put("event", mutation), expected)
        }
        val selected = expected.selection()
        selected.put("homeId", selected.getString("awayId"))
        assertThrows(IllegalArgumentException::class.java) {
            publicSportsRequestFields("publicSportsEvent", JSONObject().put("league", "nhl").put("event", selected))
        }
    }

    @Test fun normalizedScoresKeepReportedTimeAndNeverInventStandingRank() {
        val game = PublicSportsFeed.scoreboard(scoreboard(), PublicSportsLeague.NHL).data.single()
        assertEquals("2026-11-29T19:00:00Z", game.date)
        assertEquals("0", game.home.score)
        assertEquals("4", game.home.id)
        val standing = PublicSportsFeed.standings(standings(), PublicSportsLeague.NHL).data.single().entries.single()
        assertNull(standing.rank)
        assertEquals(mapOf("wins" to "10", "losses" to "5", "points" to "23"), standing.stats)
    }

    @Test fun duplicateAndOversizedFeedsCannotEnterTheUi() {
        for (value in listOf(
            scoreboard(JSONArray().put(event()).put(event())),
            scoreboard(JSONArray((1..101).map { event().put("id", it.toString()) })),
            scoreboard().put("provider", "Other"),
            scoreboard().put("league", "nba"),
            scoreboard().put("headers", JSONObject().put("Authorization", "private"))
        )) assertThrows(IllegalArgumentException::class.java) {
            PublicSportsFeed.scoreboard(value, PublicSportsLeague.NHL)
        }
        assertThrows(IllegalArgumentException::class.java) {
            PublicSportsFeed.teams(envelope().put("teams", JSONArray().put(team()).put(team())), PublicSportsLeague.NHL)
        }
    }

    @Test fun playByPlayAndStatsRemainBoundToTheSelectedTeams() {
        val fixture = event().put("stats", JSONArray().put(JSONObject().put("name", "shots").put("label", "Shots")
            .put("home", "30").put("away", "25")))
            .put("plays", JSONArray().put(JSONObject().put("id", "120").put("text", "Reported scoring play")
                .put("period", 2).put("clock", "10:30").put("homeScore", "2").put("awayScore", "1")
                .put("scoring", true).put("teamId", "4")))
        val expected = PublicSportsEvent.parse(event(), PublicSportsLeague.NHL)
        val result = PublicSportsFeed.event(envelope().put("event", fixture), expected).data
        assertEquals("30", result.stats.single().home); assertEquals("25", result.stats.single().away)
        assertTrue(result.plays.single().scoring); assertEquals("4", result.plays.single().teamId)
        fixture.getJSONArray("plays").put(fixture.getJSONArray("plays").getJSONObject(0))
        assertThrows(IllegalArgumentException::class.java) { PublicSportsEvent.parse(fixture, PublicSportsLeague.NHL) }
    }

    @Test fun logoDeliveryOnlyAllowsExactAnonymousEspnPngRoutes() {
        assertTrue(publicSportsLogo("https://a.espncdn.com/i/teamlogos/nhl/500/scoreboard/chi.png"))
        for (url in listOf(
            "https://a.espncdn.com.attacker.invalid/i/teamlogos/nhl/chi.png",
            "https://secret@a.espncdn.com/i/teamlogos/nhl/chi.png",
            "https://a.espncdn.com/i/teamlogos/nhl/chi.png?token=private",
            "https://a.espncdn.com/i/teamlogos/../private.png",
            "https://a.espncdn.com/i/teamlogos/nhl/chi.svg",
            "http://a.espncdn.com/i/teamlogos/nhl/chi.png"
        )) assertFalse(publicSportsLogo(url))
    }

    @Test fun deviceFollowsKeepProviderLeagueAndExactTeamIdentity() {
        val game = PublicSportsEvent.parse(event(), PublicSportsLeague.NHL)
        val own = game.home.followKey(PublicSportsLeague.NHL)
        assertEquals("ESPN/nhl/team/4", own)
        assertTrue(game.follows(setOf(own)))
        assertFalse(game.follows(setOf(game.home.followKey(PublicSportsLeague.NBA))))
        assertFalse(game.follows(setOf("ESPN/nhl/team/40")))
        assertTrue(validPublicSportsFollowKey(own))
        assertFalse(validPublicSportsFollowKey("Other/nhl/team/4"))
        assertFalse(validPublicSportsFollowKey("ESPN/nhl/team/4/extra"))
    }

    private fun reportedBaseballResponse(): JSONObject {
        val play = JSONObject().put("id", "123").put("text", "Reported pitch")
            .put("period", 4).put("clock", JSONObject.NULL).put("homeScore", "2")
            .put("awayScore", "3").put("scoring", false).put("teamId", "30")
        val game = event().put("league", "mlb").put("plays", JSONArray().put(play))
        game.getJSONObject("status").put("state", "in")
        val state = JSONObject().put("sport", "baseball").put("phase", "in")
            .put("latestPlay", JSONObject(play.toString())).put("metrics", JSONArray())
            .put("baseball", JSONObject().put("playId", "123")
                .put("inning", 4).put("half", "bottom").put("balls", 0).put("onFirst", true).put("onSecond", false))
        return envelope().put("league", "mlb").put("event", game)
            .put("progression", JSONObject().put("periods", JSONArray()).put("state", state))
    }

    @Test fun reportedBaseballStatePreservesUnknownCountsAndExplicitEmptyBases() {
        val response = reportedBaseballResponse()
        val expected = PublicSportsEvent.parse(response.getJSONObject("event"), PublicSportsLeague.MLB)
        val rows = PublicSportsFeed.event(response, expected).detail!!.rows.toMap()
        assertEquals("0", rows["Balls"]); assertEquals("Occupied", rows["First base"])
        assertEquals("Empty", rows["Second base"]); assertFalse(rows.containsKey("Third base"))
        assertFalse(rows.containsKey("Strikes")); assertFalse(rows.containsKey("Outs"))
    }

    @Test fun reportedStateRejectsAnotherPossessionTeamAndNeverInventsMissingPeriods() {
        val game = event()
        game.getJSONObject("status").put("state", "in")
        val expected = PublicSportsEvent.parse(game, PublicSportsLeague.NHL)
        val response = envelope().put("event", game).put("progression", JSONObject()
            .put("periods", JSONArray().put(JSONObject().put("away", "2").put("home", JSONObject.NULL)))
            .put("state", JSONObject().put("sport", "hockey").put("phase", "in")
                .put("metrics", JSONArray()).put("possessionTeamId", "4")))
        val rows = PublicSportsFeed.event(response, expected).detail!!.rows.toMap()
        assertTrue(rows["Period 1"]!!.contains("Not reported")); assertFalse(rows.containsKey("Period 2"))
        response.getJSONObject("progression").getJSONObject("state").put("possessionTeamId", "99")
        try { PublicSportsFeed.event(response, expected); fail("Another team must not be promoted") }
        catch (_: IllegalStateException) {}
    }

    @Test fun reportedStateRejectsPhasePlayAndBaseballIdentitySubstitution() {
        val mutations = listOf<(JSONObject) -> Unit>(
            { it.put("phase", "post") },
            { it.getJSONObject("latestPlay").put("id", "999") },
            { it.getJSONObject("latestPlay").put("text", "A different reported play") },
            { it.getJSONObject("latestPlay").put("period", 5) },
            { it.getJSONObject("latestPlay").put("clock", "0:30") },
            { it.getJSONObject("latestPlay").put("homeScore", "9") },
            { it.getJSONObject("latestPlay").put("awayScore", "9") },
            { it.getJSONObject("latestPlay").put("scoring", true) },
            { it.getJSONObject("latestPlay").put("teamId", "4") },
            { it.getJSONObject("baseball").put("playId", "999") }
        )
        for (mutate in mutations) {
            val response = reportedBaseballResponse()
            val expected = PublicSportsEvent.parse(response.getJSONObject("event"), PublicSportsLeague.MLB)
            mutate(response.getJSONObject("progression").getJSONObject("state"))
            assertThrows(IllegalArgumentException::class.java) { PublicSportsFeed.event(response, expected) }
        }
    }

    @Test fun completedGamesCannotPromoteCurrentPossession() {
        val response = reportedBaseballResponse()
        response.getJSONObject("event").getJSONObject("status").put("state", "post")
        val state = response.getJSONObject("progression").getJSONObject("state")
        state.put("phase", "post").put("possessionTeamId", "4")
        val expected = PublicSportsEvent.parse(response.getJSONObject("event"), PublicSportsLeague.MLB)
        assertThrows(IllegalArgumentException::class.java) { PublicSportsFeed.event(response, expected) }
        state.remove("possessionTeamId")
        assertFalse(PublicSportsFeed.event(response, expected).detail!!.rows.any { it.first == "Possession" })
    }

    private fun coverageResponse(): JSONObject {
        val game = event()
        return envelope().put("event", game).put("coverage", JSONObject()
            .put("event", JSONObject().put("providerId", "espn").put("league", "nhl")
                .put("id", game.getString("id")).put("homeId", "4").put("awayId", "30"))
            .put("sourceUrl", "https://site.api.espn.com/apis/site/v2/sports/hockey/nhl/summary?event=401892823")
            .put("observedAt", "2026-11-29T13:00:00Z")
            .put("offers", JSONArray().put(JSONObject().put("id", "radio-listing").put("broadcaster", "Reported radio")
                .put("medium", "radio").put("reportedCountry", "US").put("territory", "unverified")
                .put("carriage", "providerListing").put("entitlement", "unknown").put("playback", "sourceOnly")
                .put("sourceUrl", "https://www.espn.com/nhl/game/_/gameId/401892823"))))
    }

    @Test fun exactGameCoverageKeepsRadioAsSourceOnlyAndCountryUnverified() {
        val response = coverageResponse()
        val expected = PublicSportsEvent.parse(response.getJSONObject("event"), PublicSportsLeague.NHL)
        val offer = PublicSportsFeed.event(response, expected).detail!!.offers.single()
        assertEquals("radio", offer.medium)
        assertTrue(offer.note.contains("Reported region: US")); assertTrue(offer.note.contains("unverified"))
        assertEquals("https://www.espn.com/nhl/game/_/gameId/401892823", offer.sourceUrl)
    }

    @Test fun coverageCannotPromoteAnotherGameOrAnArbitraryPlaybackLink() {
        for (mutation in listOf<(JSONObject) -> Unit>(
            { it.getJSONObject("event").put("homeId", "99") },
            { it.getJSONArray("offers").getJSONObject(0).put("sourceUrl", "https://private.invalid/stream") },
            { it.getJSONArray("offers").getJSONObject(0).put("playback", "play") },
            { it.getJSONArray("offers").getJSONObject(0).put("territory", "worldwide") }
        )) {
            val response = coverageResponse()
            val expected = PublicSportsEvent.parse(response.getJSONObject("event"), PublicSportsLeague.NHL)
            mutation(response.getJSONObject("coverage"))
            try { PublicSportsFeed.event(response, expected); fail("Unverified coverage must stay source-only") }
            catch (_: IllegalArgumentException) {}
        }
    }
}
