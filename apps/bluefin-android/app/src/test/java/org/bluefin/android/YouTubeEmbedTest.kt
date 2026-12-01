package org.bluefin.android

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class YouTubeEmbedTest {
    private fun video(id: String = "M7lc1UVf-VE") = JSONObject().put("schemaVersion", 1).put("kind", "video")
        .put("id", id).put("startSeconds", 0).put("watchUrl", "https://www.youtube.com/watch?v=" + id)
    private fun playlist(id: String = "PLC77007E23FF423C6") = JSONObject().put("schemaVersion", 1).put("kind", "playlist")
        .put("id", id).put("startSeconds", 0).put("watchUrl", "https://www.youtube.com/playlist?list=" + id)
    private fun checked(selection: JSONObject = video()) = JSONObject().put("schemaVersion", 1)
        .put("kind", selection.getString("kind")).put("id", selection.getString("id")).put("availability", "ready")
        .put("checkedAt", 900).put("expiresAt", 1200).put("videos",
            JSONArray().put(JSONObject().put("videoId", "M7lc1UVf-VE").put("madeForKids", false)))
    private fun target(selection: JSONObject = video(), eligibility: JSONObject = checked(selection)): YouTubeEmbedTarget {
        val selected = YouTubePublicSelection.parse(selection)
        return YouTubeEmbedTarget.checked(selected, YouTubeEligibility.parse(eligibility, selected, 1000), 1000)
    }
    private fun fails(block: () -> Unit) { assertTrue(runCatching(block).isFailure) }

    @Test fun pureSharedSelectionDoesNotGrantPlayerAdmission() {
        val one = YouTubePublicSelection.parse(video()); val many = YouTubePublicSelection.parse(playlist())
        assertEquals("M7lc1UVf-VE", one.id); assertEquals("video", one.kind)
        assertEquals("PLC77007E23FF423C6", many.id); assertEquals("playlist", many.kind)
        val unavailable = checked().put("availability", "unavailable").put("videos", JSONArray())
            .put("checkedAt", JSONObject.NULL).put("expiresAt", JSONObject.NULL)
        val response = YouTubeEligibility.parse(unavailable, one, 1000)
        assertFalse(response.allows(one, 1000)); fails { YouTubeEmbedTarget.checked(one, response, 1000) }
    }

    @Test fun canonicalSelectionRejectsOtherHostsAndAmbiguousIdentity() {
        for (url in listOf("https://www.youtube.com.evil.invalid/watch?v=M7lc1UVf-VE",
            "http://www.youtube.com/watch?v=M7lc1UVf-VE", "https://user@www.youtube.com/watch?v=M7lc1UVf-VE",
            "https://www.youtube.com:443/watch?v=M7lc1UVf-VE", "https://www.youtube.com/watch?v=aaaaaaaaaaa",
            "https://www.youtube.com/watch?v=M7lc1UVf-VE&list=PLC77007E23FF423C6")) {
            fails { YouTubePublicSelection.parse(video().put("watchUrl", url)) }
        }
        for (field in listOf("server", "token", "headers", "streamUrl", "account")) {
            fails { YouTubePublicSelection.parse(video().put(field, "private")) }
        }
        fails { YouTubePublicSelection.parse(video().put("startSeconds", 0.5)) }
        fails { YouTubePublicSelection.parse(playlist().put("startSeconds", 1)) }
        fails { YouTubePublicSelection.parse(video().put("id", "<script>")) }
    }

    @Test fun startSecondsMustMatchTheSharedCanonicalWatchUrl() {
        val value = video().put("startSeconds", 62).put("watchUrl", "https://www.youtube.com/watch?v=M7lc1UVf-VE&t=62s")
        assertEquals(62, YouTubePublicSelection.parse(value).startSeconds)
        fails { YouTubePublicSelection.parse(value.put("watchUrl", "https://www.youtube.com/watch?v=M7lc1UVf-VE&t=61s")) }
    }

    @Test fun freshAdmissionRequiresExactSelectionAndExplicitKidsStatus() {
        val one = YouTubePublicSelection.parse(video())
        assertTrue(YouTubeEligibility.parse(checked(), one, 1000).allows(one, 1000))
        assertTrue(YouTubeEligibility.parse(checked().put("videos", JSONArray()
            .put(JSONObject().put("videoId", one.id).put("madeForKids", true))), one, 1000).allows(one, 1000))
        val missing = checked().put("videos", JSONArray().put(JSONObject().put("videoId", one.id)))
        fails { YouTubeEligibility.parse(missing, one, 1000) }
        fails { YouTubeEligibility.parse(checked().put("id", "aaaaaaaaaaa"), one, 1000) }
        fails { YouTubeEligibility.parse(checked().put("videos", JSONArray()
            .put(JSONObject().put("videoId", "aaaaaaaaaaa").put("madeForKids", false))), one, 1000) }
        fails { YouTubeEligibility.parse(checked().put("headers", JSONObject()), one, 1000) }
    }

    @Test fun staleFutureEmptyOrUnboundedAdmissionCannotOpenPlayer() {
        val one = YouTubePublicSelection.parse(video())
        for (value in listOf(checked().put("expiresAt", 1000), checked().put("checkedAt", 1031).put("expiresAt", 1200),
            checked().put("expiresAt", 1201), checked().put("checkedAt", JSONObject.NULL),
            checked().put("expiresAt", JSONObject.NULL), checked().put("videos", JSONArray()),
            checked().put("videos", JSONArray((1..51).map { JSONObject().put("videoId", one.id).put("madeForKids", false) })))) {
            fails { YouTubeEligibility.parse(value, one, 1000) }
        }
        val approved = YouTubeEligibility.parse(checked(), one, 1000)
        assertFalse(approved.allows(one, 1200))
        fails { YouTubeEmbedTarget.checked(one, approved, 1200) }
    }

    @Test fun unavailableStatesRemainTruthfulFailuresWithNoInventedQueue() {
        val one = YouTubePublicSelection.parse(video())
        for (status in listOf("notConfigured", "notFound", "notEmbeddable", "unavailable", "playlistTooLarge")) {
            val response = checked().put("availability", status).put("videos", JSONArray())
                .put("checkedAt", JSONObject.NULL).put("expiresAt", JSONObject.NULL)
            val parsed = YouTubeEligibility.parse(response, one, 1000)
            assertFalse(parsed.allows(one, 1000)); assertTrue(parsed.message.isNotBlank())
        }
        fails { YouTubeEligibility.parse(checked().put("availability", "syntheticSuccess"), one, 1000) }
    }

    @Test fun playlistAdmissionCannotBeReusedForAnotherPlaylist() {
        val selected = YouTubePublicSelection.parse(playlist())
        val admission = YouTubeEligibility.parse(checked(playlist()), selected, 1000)
        val other = YouTubePublicSelection.parse(playlist("PLC77007E23FF423C7"))
        assertFalse(admission.allows(other, 1000))
        fails { YouTubeEmbedTarget.checked(other, admission, 1000) }
    }

    @Test fun generatedPlayerUsesInstalledIdentityPrivacyEnhancedHostAndOfficialControls() {
        val html = youtubePlayerHtml(target(), "org.bluefin.android", "unique-occurrence", true, 1000)
        assertTrue(html.contains("https://www.youtube.com/iframe_api"))
        assertTrue(html.contains("https://www.youtube-nocookie.com/embed/M7lc1UVf-VE?"))
        assertTrue(html.contains("origin=https%3A%2F%2Forg.bluefin.android"))
        assertTrue(html.contains("controls=1")); assertTrue(html.contains("autoplay=0"))
        assertTrue(html.contains("strict-origin-when-cross-origin")); assertTrue(html.contains("min-height:200px"))
        assertTrue(html.contains("#061727")); assertFalse(html.contains("#000"))
        assertFalse(html.contains("controls=0")); assertFalse(html.contains("autoplay=1")); assertFalse(html.contains("modestbranding"))
        assertEquals("https://org.bluefin.android", youtubeAppOrigin("org.bluefin.android"))
    }

    @Test fun playlistHtmlPinsCheckedOrderedMembersInsteadOfMutableRemotePlaylist() {
        val rows = JSONArray().put(JSONObject().put("videoId", "M7lc1UVf-VE").put("madeForKids", false))
            .put(JSONObject().put("videoId", "dQw4w9WgXcQ").put("madeForKids", true))
            .put(JSONObject().put("videoId", "aaaaaaaaaaa").put("madeForKids", false))
        val html = youtubePlayerHtml(target(playlist(), checked(playlist()).put("videos", rows)),
            "org.bluefin.android", "occurrence", false, 1000)
        assertTrue(html.contains("/embed/M7lc1UVf-VE?"))
        assertTrue(html.contains("playlist=dQw4w9WgXcQ%2Caaaaaaaaaaa"))
        assertFalse(html.contains("PLC77007E23FF423C6")); assertFalse(html.contains("listType"))
        assertTrue(html.contains("#CCD0D3"))
        fails { youtubePlayerHtml(target(), "org.bluefin.android", "occurrence", false, 1200) }
    }

    @Test fun publicOriginIsPackageOnlyAndCannotCarryCredentialsPathsOrLocalTransport() {
        assertEquals("https://publisher.example.org", youtubePublicOrigin("https://publisher.example.org:443/"))
        assertNull(youtubePublicOrigin(null)); assertNull(youtubePublicOrigin(""))
        for (origin in listOf("http://publisher.example.org", "https://user:pass@publisher.example.org",
            "https://publisher.example.org/account", "https://publisher.example.org?token=secret",
            "https://127.0.0.1", "https://host.local", "https://publisher.example.org:8443",
            "https://publisher.example.org#fragment", "https://publisher.example.org\\path")) {
            assertNull(origin, youtubePublicOrigin(origin))
        }
        for (field in listOf("server", "token", "headers", "account", "deviceId", "cacheRoot")) {
            fails { publicYouTubeRequestFields("youtubePublicPrepare", JSONObject().put("input", "M7lc1UVf-VE").put(field, "private")) }
            fails { publicYouTubeRequestFields("youtubePublicEligibility", JSONObject().put("input", "M7lc1UVf-VE")
                .put("publicOrigin", "https://publisher.example.org").put(field, "private")) }
        }
    }

    @Test fun untrustedAppIdentityOrObservationOwnerCannotChangeGeneratedHtml() {
        for (app in listOf("https://private.invalid", "org.bluefin.android/path", "org.bluefin.android\";evil", "Org.Bluefin")) {
            fails { youtubeAppOrigin(app) }
        }
        fails { youtubePlayerHtml(target(), "org.bluefin.android", "</script>", false, 1000) }
    }

    @Test fun lateCallbacksCannotResurrectAClosedOrReplacedOccurrence() {
        val one = YouTubePlaybackObservation("one")
        assertFalse(one.event("two", "ready", "{}")); assertFalse(one.ready)
        assertTrue(one.event("one", "ready", "{}")); one.close()
        assertFalse(one.event("one", "state", "{\"state\":1}")); assertFalse(one.ready); assertFalse(one.active)
    }

    @Test fun positivePlaybackRequiresObservedProviderStateAndTime() {
        val one = YouTubePlaybackObservation("one")
        assertEquals(-1, one.state); assertEquals(0.0, one.positionSeconds, 0.0)
        assertTrue(one.event("one", "state", "{\"state\":1}"))
        assertTrue(one.event("one", "progress", "{\"position\":2.5,\"duration\":20.0}"))
        assertEquals(1, one.state); assertEquals(2.5, one.positionSeconds, 0.0)
        assertFalse(one.event("one", "progress", "{\"position\":-1,\"duration\":20}"))
        assertEquals(2.5, one.positionSeconds, 0.0)
    }

    @Test fun providerFailuresRemainSpecificAndNeverBecomePlaybackSuccess() {
        for (code in listOf(2, 5, 100, 101, 150, 153)) {
            val one = YouTubePlaybackObservation("one")
            assertTrue(one.event("one", "error", JSONObject().put("code", code).toString()))
            assertFalse(one.ready); assertEquals(youtubeProviderError(code), one.problem); assertEquals(-1, one.state)
        }
        assertTrue(youtubeProviderError(153).contains("identify")); assertTrue(youtubeProviderError(101).contains("owner"))
    }

    @Test fun oversizedAndUnknownCallbacksCannotModifyPresentation() {
        val one = YouTubePlaybackObservation("one")
        assertFalse(one.event("one", "ready", "x".repeat(2049)))
        assertFalse(one.event("one", "navigate", "{}")); assertFalse(one.ready)
        assertFalse(one.event("one", "state", "{\"state\":99}"))
    }

    @Test fun differentInPlayerContentRetiresPositiveStateAndRequiresNewEligibility() {
        val observed = YouTubePlaybackObservation("checked", setOf("M7lc1UVf-VE"))
        assertTrue(observed.event("checked", "ready", "{}"))
        assertFalse(observed.event("checked", "state", "{\"state\":1}"))
        assertTrue(observed.event("checked", "state", "{\"state\":1,\"videoId\":\"M7lc1UVf-VE\"}"))
        assertEquals(1, observed.state)
        assertTrue(observed.event("checked", "state", "{\"state\":1,\"videoId\":\"dQw4w9WgXcQ\"}"))
        assertFalse(observed.ready); assertEquals(-1, observed.state)
        assertTrue(observed.problem.orEmpty().contains("different video"))
        assertTrue(observed.event("checked", "unchecked", "{}"))
    }

    @Test fun htmlChecksDocumentedActualVideoIdentityWithoutAlteringProviderControls() {
        val html = youtubePlayerHtml(target(), "org.bluefin.android", "checked", false, 1000)
        assertTrue(html.contains("player.getVideoUrl()"))
        assertTrue(html.contains("const admitted=new Set([\"M7lc1UVf-VE\"])"))
        assertTrue(html.contains("if(!admitted.has(id))"))
        assertTrue(html.contains("report('unchecked',{});alive=false"))
        assertTrue(html.contains("onStateChange:function(e){const id=checkedVideo()"))
        assertFalse(html.contains("getVideoData"))
        assertTrue(html.contains("controls=1")); assertFalse(html.contains("controls=0"))
    }

    private class Store(owner: Account? = null) : CleanupStore {
        var state = CleanupState(owner = owner)
        override fun load() = state
        override fun begin() {}
        override fun write(state: CleanupState) { this.state = state }
        override fun end() {}
    }
    @Test fun bothNativePublicOperationsReceiveNoConnectedAuthority() = runBlocking {
        val owner = Account("https://private.invalid", "viewer", "private-token", "device")
        val seen = mutableListOf<String>()
        val core = legacyProtocolFixture(Store(owner)) { operation, fields, account ->
            assertNull(account); seen += operation
            for (key in listOf("server", "token", "headers", "cacheRoot", "deviceId", "iroh")) assertFalse(fields.has(key))
            if (operation == "youtubePublicPrepare") video() else {
                assertEquals("https://publisher.example.org", fields.getString("publicOrigin")); checked()
            }
        }
        val selection = core.youtubePublicSelection("M7lc1UVf-VE")
        assertEquals("M7lc1UVf-VE", selection.id)
        val response = core.publicYouTubeCall("youtubePublicEligibility",
            JSONObject().put("input", selection.watchUrl).put("publicOrigin", "https://publisher.example.org"))
        assertEquals("ready", response.getString("availability"))
        assertEquals(listOf("youtubePublicPrepare", "youtubePublicEligibility"), seen)
        assertEquals(owner, core.account)
    }

    @Test fun retiredSourceDiscardsLatePublicEligibilityWithoutCreatingAPlayer() = runBlocking {
        var current = true
        val core = legacyProtocolFixture(Store()) { _, _, _ -> current = false; checked() }
        try {
            core.publicYouTubeCall("youtubePublicEligibility",
                JSONObject().put("input", "M7lc1UVf-VE").put("publicOrigin", "https://publisher.example.org")) { current }
            fail("The retired source must not accept an eligibility response.")
        } catch (_: CancellationException) {}
    }

    @Test fun unconfiguredPackageNeverGuessesOriginOrUsesSignedInServer() = runBlocking {
        var calls = 0
        val core = legacyProtocolFixture(Store(Account("https://private.invalid", "viewer", "private-token", "device"))) { _, _, _ ->
            calls++; checked()
        }
        try { core.youtubePublicEligibility(YouTubePublicSelection.parse(video())); fail("Missing package origin must fail.") }
        catch (error: IllegalStateException) { assertTrue(error.message.orEmpty().contains("unavailable in this package")) }
        assertEquals(0, calls)
    }
}
