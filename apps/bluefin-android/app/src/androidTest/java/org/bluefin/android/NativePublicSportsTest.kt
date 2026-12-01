package org.bluefin.android

import android.content.Intent
import android.graphics.Bitmap
import android.view.accessibility.AccessibilityNodeInfo
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.time.LocalDate
import java.util.concurrent.TimeUnit

/** Owner-admitted disposable-device acceptance, with actual public data and failure screenshots. */
@RunWith(AndroidJUnit4::class)
class NativePublicSportsTest {
    private val instrumentation get() = InstrumentationRegistry.getInstrumentation()
    private val context get() = instrumentation.targetContext
    private fun requireNetworkDevice() {
        val args = InstrumentationRegistry.getArguments()
        assumeTrue("Use only the owner's disposable unconnected device",
            args.getString("bluefinDisposableDevice") == "true")
        assumeTrue("Explicitly admit bounded reads from the public sports feed",
            args.getString("bluefinPublicSportsNetwork") == "true")
        assertTrue(NativeCore.available)
        assertNull(BluefinRuntime.core(context).account)
        assertFalse(BluefinRuntime.core(context).cleanupPending)
    }
    private fun evidence(name: String, value: JSONObject) {
        val root = File(context.getExternalFilesDir(null), "sports-acceptance").apply { mkdirs() }
        val args = InstrumentationRegistry.getArguments()
        value.put("sourceCommit", args.getString("bluefinSourceCommit") ?: JSONObject.NULL)
            .put("nativeCoreSha256", args.getString("bluefinNativeCoreSha256") ?: JSONObject.NULL)
            .put("capturedAt", java.time.Instant.now().toString()).put("accountConnected", BluefinRuntime.core(context).account != null)
        val nodes = JSONArray()
        fun visit(node: AccessibilityNodeInfo?, depth: Int) {
            if (node == null || depth > 40 || nodes.length() >= 400) return
            val text = node.text?.toString().orEmpty()
            val label = node.contentDescription?.toString().orEmpty()
            if (text.isNotBlank() || label.isNotBlank()) nodes.put(JSONObject().put("text", text.take(1024))
                .put("label", label.take(1024)).put("clickable", node.isClickable).put("scrollable", node.isScrollable))
            for (i in 0 until node.childCount) visit(node.getChild(i), depth + 1)
        }
        visit(instrumentation.uiAutomation.rootInActiveWindow, 0)
        value.put("nodes", nodes)
        File(root, name + ".json").writeText(value.toString(2))
        instrumentation.uiAutomation.takeScreenshot()?.let { bitmap ->
            File(root, name + ".png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
            bitmap.recycle()
        }
    }
    @Test fun packagedAnonymousSportsReturnsRealGamesDetailsTeamsAndStandings(): Unit = runBlocking {
        requireNetworkDevice()
        val core = BluefinRuntime.core(context)
        val receipt = JSONObject().put("passed", false)
        try {
            val start = LocalDate.now()
            var found: PublicSportsEvent? = null
            val days = JSONArray()
            for (offset in 0L..6L) {
                val date = start.minusDays(offset).toString()
                val feed = core.publicSportsScoreboard(PublicSportsLeague.NHL, date)
                assertFalse(feed.stale)
                days.put(JSONObject().put("date", date).put("eventCount", feed.data.size).put("fetchedAt", feed.fetchedAt))
                if (feed.data.isNotEmpty()) { found = feed.data.firstOrNull { it.status.state == "post" } ?: feed.data.first(); break }
            }
            receipt.put("scoreboards", days)
            val selected = requireNotNull(found) { "No positive NHL game result in the seven bounded public scoreboards." }
            val detail = core.publicSportsEvent(selected)
            assertTrue(detail.data.sameGame(selected))
            val teams = core.publicSportsTeams(PublicSportsLeague.NHL)
            assertTrue(teams.data.any { it.id == selected.home.id })
            assertTrue(teams.data.any { it.id == selected.away.id })
            val standings = core.publicSportsStandings(PublicSportsLeague.NHL)
            assertTrue("An unavailable provider is not a working standings result", standings.data.isNotEmpty())
            assertTrue(standings.data.any { it.entries.isNotEmpty() })
            assertNull(core.account)
            receipt.put("eventId", selected.id).put("homeId", selected.home.id).put("awayId", selected.away.id)
                .put("stats", detail.data.stats.size).put("plays", detail.data.plays.size)
                .put("teams", teams.data.size).put("standingGroups", standings.data.size).put("passed", true)
        } finally {
            evidence("native-sports-provider", receipt)
        }
    }
    private fun findNode(predicate: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo? {
        fun visit(node: AccessibilityNodeInfo?, depth: Int): AccessibilityNodeInfo? {
            if (node == null || depth > 40) return null
            if (predicate(node)) return node
            for (index in 0 until node.childCount) visit(node.getChild(index), depth + 1)?.let { return it }
            return null
        }
        return visit(instrumentation.uiAutomation.rootInActiveWindow, 0)
    }
    private fun eventually(message: String, seconds: Long = 25, check: () -> Boolean) {
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(seconds)
        while (System.nanoTime() < deadline) {
            if (check()) return
            Thread.sleep(100)
        }
        fail(message)
    }
    private fun click(node: AccessibilityNodeInfo?): Boolean {
        var current = node; var depth = 0
        while (current != null && !current.isClickable && depth++ < 8) current = current.parent
        return current?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true
    }
    private fun clickLabel(label: String) {
        eventually("The production interface must expose " + label) {
            click(findNode { it.text?.toString() == label || it.contentDescription?.toString() == label })
        }
    }
    private fun savedFollowingFields(): DiscoveryFollowingSnapshot {
        val prefs = PublicSportsFollowing.store(context)
        return DiscoveryFollowingSnapshot(
            if (prefs.contains("discoveryTargetsV1")) prefs.getStringSet("discoveryTargetsV1", null)?.toSet() else null,
            if (prefs.contains("teams")) prefs.getStringSet("teams", null)?.toSet() else null,
            if (prefs.contains("discoveryNamesV1")) prefs.getString("discoveryNamesV1", null) else null)
    }
    private fun restoreFollowingFields(saved: DiscoveryFollowingSnapshot) {
        val editor = PublicSportsFollowing.store(context).edit()
        if (saved.typed == null) editor.remove("discoveryTargetsV1") else editor.putStringSet("discoveryTargetsV1", saved.typed)
        if (saved.teams == null) editor.remove("teams") else editor.putStringSet("teams", saved.teams)
        if (saved.names == null) editor.remove("discoveryNamesV1") else editor.putString("discoveryNamesV1", saved.names)
        assertTrue(editor.commit())
        PublicSportsDiscoveryFollowing.read(context)
    }
    @Test fun ordinaryUnconnectedSportsScreenLoadsAndFollowsAnActualTeam() {
        requireNetworkDevice()
        val receipt = JSONObject().put("passed", false)
        val savedFields = savedFollowingFields()
        val saved = PublicSportsFollowing.read(context)
        val started = System.nanoTime()
        try {
            context.startActivity(Intent(context, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
            clickLabel("Sports")
            eventually("The prelogin Sports page must receive actual provider data") {
                findNode { it.text?.toString()?.startsWith("ESPN · updated ") == true } != null
            }
            assertNull("An unavailable feed must not count as working public scores",
                findNode { it.text?.toString()?.contains("ESPN could not be reached") == true })
            receipt.put("scoresVisibleMilliseconds", TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - started))
            evidence("native-sports-scores", JSONObject(receipt.toString()))
            clickLabel("Standings")
            eventually("The standings destination must be visible") { findNode { it.text?.toString() == "NHL standings" } != null }
            eventually("Actual standings must render before login") {
                findNode { it.text?.toString()?.startsWith("ESPN · updated ") == true } != null
            }
            assertNull(findNode { it.text?.toString()?.contains("ESPN could not be reached") == true })
            evidence("native-sports-standings", JSONObject(receipt.toString()))
            clickLabel("Following")
            eventually("Actual provider teams must expose follow controls") {
                findNode { it.text?.toString()?.startsWith("Follow ") == true && it.text?.toString() != "Follow NHL teams" } != null
            }
            assertTrue(click(findNode { it.text?.toString()?.startsWith("Follow ") == true && it.text?.toString() != "Follow NHL teams" }))
            eventually("A team follow must persist using its provider and league identity") {
                PublicSportsFollowing.read(context) != saved
            }
            assertTrue(PublicSportsFollowing.read(context).all(::validPublicSportsFollowKey))
            assertNull(BluefinRuntime.core(context).account)
            receipt.put("followingCount", PublicSportsFollowing.read(context).size).put("passed", true)
        } finally {
            evidence("native-sports-following", receipt)
            restoreFollowingFields(savedFields)
        }
    }

    @Test fun packagedDiscoveryRetainsAllRealDriversAndTypedSessionIdentity(): Unit = runBlocking {
        requireNetworkDevice()
        val core = BluefinRuntime.core(context)
        val receipt = JSONObject().put("passed", false).put("fixtureDate", "2026-11-29")
        try {
            val sports = core.publicSportsDiscovery(PublicSportsDiscoveryRequest())
            assertTrue("The provider must report a real racing category", sports.records.any { it.sport == "racing" })
            val directory = core.publicSportsDiscovery(PublicSportsDiscoveryRequest(sport = "racing"))
            assertTrue(directory.records.any { it.id == "espn:racing:f1" })
            val request = PublicSportsDiscoveryRequest("publicSportsCompetition", competitionId = "espn:racing:f1", date = "2026-11-29")
            val board = core.publicSportsDiscovery(request)
            val event = board.events.first { it.contestCount > 0 }
            val childrenRequest = request.copy(operation = "publicSportsEventContests", eventId = event.id)
            val contests = core.publicSportsDiscovery(childrenRequest)
            val session = contests.contests.first { it.kind == "leaderboard" && it.participantCount > 20 }
            val selected = childrenRequest.copy(operation = "publicSportsContest", contestId = session.id)
            val seen = linkedSetOf<String>()
            var cursor: String? = null
            var pages = 0
            do {
                val result = core.publicSportsDiscovery(selected, cursor)
                val contest = requireNotNull(result.contest)
                assertEquals(event.id, result.event!!.id); assertEquals(session.id, contest.id)
                assertEquals("leaderboard", contest.kind); assertNull(contest.selectionIds)
                contest.participants.forEach { participant ->
                    assertEquals("athlete", participant.kind); assertNull(participant.side)
                    assertTrue("Driver identities must not repeat across pages", seen.add(participant.id))
                }
                cursor = result.nextCursor; pages++
                assertTrue("The bounded field must not continue indefinitely", pages <= 26)
            } while (cursor != null)
            assertEquals(session.participantCount, seen.size)
            assertTrue("This must exercise more than the first UI page", seen.size > 20)
            assertNull(core.account)
            receipt.put("eventId", event.id).put("contestId", session.id).put("participants", seen.size)
                .put("pages", pages).put("passed", true)
        } finally { evidence("native-sports-discovery-field", receipt) }
    }

    private fun discoveryScrollTo(label: String) {
        var lastScroll = 0L
        eventually("The actual discovery interface must expose " + label, 40) {
            if (findNode { it.contentDescription?.toString() == label } != null) true
            else {
                if (System.nanoTime() - lastScroll > TimeUnit.MILLISECONDS.toNanos(500)) {
                    findNode { it.isScrollable }?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
                    lastScroll = System.nanoTime()
                }
                false
            }
        }
        clickLabel(label)
    }

    @Test fun ordinaryDiscoveryScreenBrowsesTypedFieldAndPersistsExactAthleteFollow(): Unit = runBlocking {
        requireNetworkDevice()
        val core = BluefinRuntime.core(context)
        val savedFields = savedFollowingFields()
        val receipt = JSONObject().put("passed", false)
        val started = System.nanoTime()
        try {
            val base = PublicSportsDiscoveryRequest("publicSportsCompetition", competitionId = "espn:racing:f1", date = "2026-11-29")
            val board = core.publicSportsDiscovery(base)
            val event = board.events.first { it.contestCount > 0 }
            val children = core.publicSportsDiscovery(base.copy(operation = "publicSportsEventContests", eventId = event.id))
            val session = children.contests.first { it.kind == "leaderboard" && it.participantCount > 20 }
            val selected = base.copy(operation = "publicSportsContest", eventId = event.id, contestId = session.id)
            val person = core.publicSportsDiscovery(selected).contest!!.participants.first()
            val target = DiscoveryFollowTarget("espn:racing:f1", "athlete", person.id)
            val previouslyFollowed = target in PublicSportsDiscoveryFollowing.read(context)
            context.startActivity(Intent(context, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
            clickLabel("Sports")
            clickLabel("Explore every reported sport and competition")
            discoveryScrollTo("Explore sport racing")
            discoveryScrollTo("Explore competition espn:racing:f1")
            eventually("The competition date must be editable") {
                val input = findNode { it.isEditable }
                input?.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, android.os.Bundle().apply {
                    putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, "2026-11-29")
                }) == true
            }
            clickLabel("Go")
            discoveryScrollTo("Open sports event " + event.id)
            discoveryScrollTo("Open sports contest " + session.id)
            discoveryScrollTo((if (previouslyFollowed) "Unfollow participant " else "Follow participant ") + person.kind + " " + person.id)
            eventually("An exact typed athlete follow must persist") {
                (target in PublicSportsDiscoveryFollowing.read(context)) != previouslyFollowed
            }
            assertNull(core.account)
            receipt.put("competitionId", target.competitionId).put("eventId", event.id).put("contestId", session.id)
                .put("participantKind", target.participantKind).put("participantId", target.participantId)
                .put("visibleMilliseconds", TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - started)).put("passed", true)
        } finally {
            evidence("native-sports-discovery-ui", receipt)
            restoreFollowingFields(savedFields)
        }
    }
}
