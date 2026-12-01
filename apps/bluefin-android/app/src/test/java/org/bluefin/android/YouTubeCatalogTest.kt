package org.bluefin.android

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class YouTubeCatalogTest {
    private fun source(kind: String="channel", id: String="UCK8sQmJBp8GCxrOtXWBpyEA", url: String="https://www.youtube.com/channel/UCK8sQmJBp8GCxrOtXWBpyEA") =
        JSONObject().put("schemaVersion",1).put("kind",kind).put("id",id).put("watchUrl",url)
    private fun selected(id: String="M7lc1UVf-VE") = JSONObject().put("schemaVersion",1).put("kind","video").put("id",id)
        .put("startSeconds",0).put("watchUrl","https://www.youtube.com/watch?v="+id)
    private fun eligible(id: String="M7lc1UVf-VE") = JSONObject().put("schemaVersion",1).put("kind","video").put("id",id)
        .put("availability","ready").put("videos",JSONArray().put(JSONObject().put("videoId",id).put("madeForKids",false)))
        .put("checkedAt",1000).put("expiresAt",1300)
    private fun row(title: String="Checked public video", id: String="M7lc1UVf-VE") = JSONObject().put("title",title)
        .put("selection",selected(id)).put("eligibility",eligible(id))
    private fun page(count: Int=1, next: String?=null) = JSONObject().put("schemaVersion",1).put("source",source())
        .put("availability","ready").put("items",JSONArray().apply { repeat(count) { put(row("Title "+it)) } })
        .put("nextCursor",next ?: JSONObject.NULL)
    private fun decode(value: JSONObject) = YouTubeCatalogPage.parse(value,YouTubeCatalogSource.parse(source()),1000)
    private fun rejects(body: () -> Unit) {
        try { body();fail("The invalid public catalog must be rejected.") } catch (_: IllegalArgumentException) {}
    }
    private fun cursor(n: Int) = n.toString(16).padStart(32,'0')

    @Test fun canonicalSourceDtoPreservesChannelsPlaylistsAndUnicodeHandles() {
        assertEquals("channel",YouTubeCatalogSource.parse(source()).kind)
        assertEquals("café",YouTubeCatalogSource.parse(source("handle","café","https://www.youtube.com/@caf%C3%A9")).id)
        assertEquals("playlist",YouTubeCatalogSource.parse(source("playlist","PLC77007E23FF423C6","https://www.youtube.com/playlist?list=PLC77007E23FF423C6")).kind)
    }
    @Test fun sourceDtoRejectsDifferentOriginsDecorationsAndMalformedIdentities() {
        for (value in listOf(source().put("watchUrl","https://other.example.org/channel/UCK8sQmJBp8GCxrOtXWBpyEA"),
            source().put("token","synthetic"),source().put("id","UCshort"),
            source("handle","../bad","https://www.youtube.com/@../bad"),
            source("handle","💙","https://www.youtube.com/@%F0%9F%92%99"))) rejects { YouTubeCatalogSource.parse(value) }
    }
    @Test fun pagePreservesProviderOrderAndLegitimatePlaylistDuplicates() {
        val value=page(0).put("items",JSONArray().put(row("First")).put(row("Second","dQw4w9WgXcQ")).put(row("Repeat")))
        val result=decode(value)
        assertEquals(listOf("First","Second","Repeat"),result.items.map { it.title })
        assertEquals(listOf("M7lc1UVf-VE","dQw4w9WgXcQ","M7lc1UVf-VE"),result.items.map { it.selection.id })
    }
    @Test fun pageRejectsWrongSourceExpiredEligibilityAndUncheckedVideoIdentity() {
        rejects { decode(page().put("source",source("handle","YouTube","https://www.youtube.com/@YouTube"))) }
        rejects { decode(page().apply { getJSONArray("items").getJSONObject(0).getJSONObject("eligibility").put("expiresAt",999) }) }
        rejects { decode(page().apply { getJSONArray("items").getJSONObject(0).getJSONObject("selection").put("id","dQw4w9WgXcQ") }) }
        rejects { decode(page().apply { getJSONArray("items").getJSONObject(0).getJSONObject("eligibility").getJSONArray("videos").getJSONObject(0).remove("madeForKids") }) }
    }
    @Test fun pageEnforcesBoundsOpaqueCursorsAndControlFreeTitles() {
        rejects { decode(page(21)) };rejects { decode(page(next="provider-page-token")) }
        rejects { decode(page().put("apiKey","synthetic")) }
        for (title in listOf(" ","x".repeat(641),"x\nprivate")) rejects {
            decode(page().apply { getJSONArray("items").getJSONObject(0).put("title",title) })
        }
    }
    @Test fun unavailablePagesCannotCarryUsableRowsCursorsOrEligibility() {
        for (state in listOf("notConfigured","notFound","unavailable","cursorExpired")) {
            val unavailable=page(0).put("availability",state)
            assertEquals(state,decode(unavailable).availability)
            rejects { decode(page().put("availability",state)) }
            rejects { decode(page(0,cursor(1)).put("availability",state)) }
        }
        rejects { decode(page().apply {
            getJSONArray("items").getJSONObject(0).getJSONObject("eligibility").put("availability","unavailable")
        }) }
    }
    @Test fun boundedWindowRestoresActualUnevenPagePositionsWithoutSortingVideos() {
        val window=YouTubeCatalogWindow(YouTubeCatalogSource.parse(source()))
        val sizes=listOf(17,20,2,20,1,20)
        for ((index,size) in sizes.withIndex()) {
            val point=if (index==0) window.first else requireNotNull(window.next)
            window.accept(point,decode(page(size,cursor(index+1))))
        }
        assertEquals(4,window.pages.size);assertEquals(38,window.rows.first().number);assertEquals(80,window.rows.last().number)
        assertTrue(window.rows.size<=80)
        val previous=requireNotNull(window.earlier)
        window.accept(previous,decode(page(20,cursor(2))))
        assertEquals(18,window.rows.first().number);assertEquals(60,window.rows.last().number)
        assertEquals(cursor(5),window.next?.cursor)
    }
    @Test fun repeatedCursorsAndChangedPageGeometryCannotShiftDiscoveredOccurrences() {
        val window=YouTubeCatalogWindow(YouTubeCatalogSource.parse(source()))
        window.accept(window.first,decode(page(2,cursor(1))))
        val next=requireNotNull(window.next)
        rejects { window.accept(next,decode(page(2,cursor(1)))) }
        window.accept(next,decode(page(2,cursor(2))))
        rejects { window.accept(window.first,decode(page(1,cursor(9)))) }
        assertEquals(2,window.pages.size);assertEquals(cursor(2),window.next?.cursor)
        assertEquals(listOf(1,2,3,4),window.rows.map { it.number })
    }
    @Test fun renewedBackfillCursorsPreserveForwardDiscoveryAndTerminalRange() {
        val window=YouTubeCatalogWindow(YouTubeCatalogSource.parse(source()))
        val sizes=listOf(17,20,2,20,1,20)
        for ((index,size) in sizes.withIndex()) {
            val point=if (index==0) window.first else requireNotNull(window.next)
            window.accept(point,decode(page(size,if (index==sizes.lastIndex) null else cursor(index+1))))
        }
        assertNull(window.next)
        val previous=requireNotNull(window.earlier)
        window.accept(previous,decode(page(20,cursor(99))))
        assertEquals(4,window.pages.size)
        assertEquals(18,window.rows.first().number);assertEquals(60,window.rows.last().number)
        val terminal=requireNotNull(window.next)
        assertEquals(cursor(5),terminal.cursor)
        // A changed opaque continuation from reloading the terminal page also
        // cannot silently extend a range that was already observed as complete.
        window.accept(terminal,decode(page(20,cursor(100))))
        assertEquals(80,window.rows.last().number);assertNull(window.next)
        assertTrue(window.rows.size<=80)
    }
    @Test fun emptyProviderPagesContinueAutomaticallyBeforePublishingUsableRows(): Unit = runBlocking {
        val window=YouTubeCatalogWindow(YouTubeCatalogSource.parse(source()))
        val calls=mutableListOf<String?>()
        loadYouTubeCatalogPages(window,window.first,{true},{ token ->
            calls+=token
            decode(page(if (calls.size==3) 2 else 0,if (calls.size==3) null else cursor(calls.size)))
        },{})
        assertEquals(listOf(null,cursor(1),cursor(2)),calls)
        assertEquals(listOf(1,2),window.rows.map { it.number });assertNull(window.next)
    }
    @Test fun emptyProviderContinuationHasFiniteBudgetWithoutFalseTerminal(): Unit = runBlocking {
        val window=YouTubeCatalogWindow(YouTubeCatalogSource.parse(source()))
        var calls=0
        try {
            loadYouTubeCatalogPages(window,window.first,{true},{ calls++;decode(page(0,cursor(calls))) },{})
            fail("An unbounded empty source must require an explicit retry.")
        } catch (failure: IllegalStateException) {
            assertTrue(failure.message.orEmpty().contains("empty pages"))
        }
        assertEquals(5,calls);assertTrue(window.rows.isEmpty());assertNotNull(window.next)
        assertEquals(4,window.pages.size)
    }
    @Test fun sourceRetirementDuringAnEmptyReadCannotInstallOrFollowItsReply(): Unit = runBlocking {
        val window=YouTubeCatalogWindow(YouTubeCatalogSource.parse(source()))
        var active=true;var calls=0;var published=0
        try {
            loadYouTubeCatalogPages(window,window.first,{active},{
                calls++;active=false;decode(page(0,cursor(1)))
            },{published++})
            fail("A retired source must reject its completed request.")
        } catch (_: CancellationException) {}
        assertEquals(1,calls);assertEquals(0,published);assertTrue(window.pages.isEmpty())
    }
    private class Store(owner: Account?=null): CleanupStore {
        var state=CleanupState(owner=owner)
        override fun load()=state
        override fun begin() {}
        override fun write(state: CleanupState) { this.state=state }
        override fun end() {}
    }
    @Test fun publicCatalogOperationsNeverReceiveConnectedAuthority() = runBlocking {
        val owner=Account("https://private.invalid","viewer","private-token","device")
        val calls=mutableListOf<String>()
        val core=legacyProtocolFixture(Store(owner)) { operation,fields,account ->
            assertNull(account);calls+=operation
            for (key in listOf("token","server","userId","headers","apiKey","deviceId","iroh")) assertFalse(fields.has(key))
            if (operation=="youtubePublicSourcePrepare") source() else page()
        }
        val parsed=core.youtubePublicSource("UCK8sQmJBp8GCxrOtXWBpyEA")
        val reply=core.publicYouTubeCall("youtubePublicBrowse",JSONObject().put("input",parsed.watchUrl)
            .put("publicOrigin","https://publisher.example.org").put("cursor",cursor(1)))
        assertEquals("ready",decode(reply).availability);assertEquals(owner,core.account)
        assertEquals(listOf("youtubePublicSourcePrepare","youtubePublicBrowse"),calls)
        for (field in listOf("token","server","headers","apiKey")) rejects {
            publicYouTubeRequestFields("youtubePublicBrowse",JSONObject().put("input",parsed.watchUrl)
                .put("publicOrigin","https://publisher.example.org").put(field,"synthetic"))
        }
        rejects { publicYouTubeRequestFields("youtubePublicBrowse",JSONObject().put("input",parsed.watchUrl)
            .put("publicOrigin","https://publisher.example.org").put("cursor","raw-provider-token")) }
    }
    @Test fun retiredCatalogSourceRejectsItsLateReply() = runBlocking {
        var current=true
        val core=legacyProtocolFixture(Store()) { _,_,_ -> current=false;page() }
        try {
            core.publicYouTubeCall("youtubePublicBrowse",JSONObject().put("input","@YouTube")
                .put("publicOrigin","https://publisher.example.org")) { current }
            fail("A retired source must not publish its page.")
        } catch (_: CancellationException) {}
    }
    @Test fun unconfiguredPackageNeverFallsBackToSignedInServer() = runBlocking {
        var calls=0
        val core=legacyProtocolFixture(Store(Account("https://private.invalid","viewer","private-token","device"))) { _,_,_ -> calls++;page() }
        try { core.youtubePublicCatalog(YouTubeCatalogSource.parse(source()));fail("Missing package configuration must fail.") }
        catch (failure: IllegalStateException) { assertTrue(failure.message.orEmpty().contains("unavailable in this package")) }
        assertEquals(0,calls)
    }
}
