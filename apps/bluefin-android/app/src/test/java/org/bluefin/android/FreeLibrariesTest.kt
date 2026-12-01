package org.bluefin.android

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class FreeLibrariesTest {
    private val us = FreeLibraryAccess(true, emptySet(), "US", 2)
    private class Store(owner: Account? = null) : CleanupStore {
        var state = CleanupState(owner = owner)
        override fun load() = state
        override fun begin() {}
        override fun write(state: CleanupState) { this.state = state }
        override fun end() {}
    }
    private fun item(source: String = "blender", id: String = "sample-bunny", children: Boolean = false): JSONObject {
        val sourceUrl = when(source) {
            "blender" -> "https://peach.blender.org/about/"
            "incompetech" -> "https://incompetech.com/music/royalty-free/index.html?isrc=USUAN1400037"
            "dvids" -> "https://www.dvidshub.net/video/913532/our-citizen-soldiers-episode-1"
            "librivox" -> "https://librivox.org/pride-and-prejudice-by-jane-austen/"
            "loc" -> "https://www.loc.gov/item/2023602025/"
            "commons" -> "https://commons.wikimedia.org/wiki/File:Spring_-_Blender_Open_Movie.webm"
            "internet-archive" -> "https://archive.org/details/movies"
            "gutenberg" -> "https://www.gutenberg.org/"
            "radio-browser" -> "https://www.radio-browser.info/"
            else -> "https://ccmixter.org/files/gabriel_shelligton/71497"
        }
        return JSONObject().put("sourceId", source).put("id", id).put("title", "Reviewed title")
            .put("kind", if (source == "gutenberg") "book" else if (source == "librivox") "audiobook" else if (source in setOf("ccmixter", "incompetech", "radio-browser")) "audio" else if (source == "dvids") "episode" else "movie")
            .put("creator", "Published creator").put("description", "Bounded description")
            .put("durationSeconds", JSONObject.NULL).put("artwork", JSONObject.NULL)
            .put("sourceUrl", sourceUrl).put("license", JSONObject().put("name", "CC BY 3.0")
                .put("url", "https://creativecommons.org/licenses/by/3.0/").put("label", "Attribution"))
            .put("attribution", "Creator and original source credit")
            .put("allowedCountries", JSONArray(if (source in setOf("librivox", "dvids", "loc", "gutenberg")) listOf("US") else emptyList<String>()))
            .put("permittedActions", JSONArray(if (children || source in setOf("ccmixter", "internet-archive", "gutenberg", "radio-browser")) listOf("openSource") else listOf("play", "openSource")))
            .put("hasChildren", children)
    }
    private fun page(source: String, rows: List<JSONObject>, next: String? = null) = JSONObject()
        .put("schema", 1).put("sourceId", source).put("items", JSONArray(rows))
        .put("nextCursor", next ?: JSONObject.NULL)
    private fun plan(row: JSONObject, url: String = "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8") = JSONObject()
        .put("schema", 1).put("sourceId", row.getString("sourceId")).put("itemId", row.getString("id"))
        .put("streamUrl", url).put("mimeType", "application/vnd.apple.mpegurl").put("item", row)

    @Test fun repeatedPublicPlaybackHasADistinctOccurrenceForLateCompletionFencing() {
        val selected = FreeLibraryItem.parse(item(), "blender")
        val first = FreeLibraryPlayback(selected, us)
        val replacement = FreeLibraryPlayback(selected, us)
        assertNotEquals(first, replacement)
        assertNotEquals(first.key, replacement.key)
    }

    @Test fun worldwideSongPlanKeepsTheExactPublisherAndLicenseSource() {
        val row = item("incompetech", "sample-carefree")
        val selected = FreeLibraryItem.parse(row, "incompetech")
        val access = us.copy(country = "unselected")
        assertTrue(access.permits(selected))
        val url = "https://incompetech.com/music/royalty-free/mp3-royaltyfree/Carefree.mp3"
        val result = FreeLibraryPlan.parse(plan(row, url).put("mimeType", "audio/mpeg"), selected, access, "play")
        assertEquals(url, result.streamUrl)
        assertTrue(freeLibraryHttps(selected.sourceUrl))
        assertFalse(freeLibraryHttps(selected.sourceUrl + "&token=private"))
        assertFalse(freeLibraryHttps(selected.sourceUrl.replace("USUAN1400037", "unknown")))
    }
    @Test fun dvidsPlansRequireTheCurrentUsSelectionAndExactPublicRendition() {
        val row = item("dvids", "sample-citizen-soldiers")
        val selected = FreeLibraryItem.parse(row, "dvids")
        val url = "https://d34w7g4gy10iej.cloudfront.net/video/2402/DOD_110138423/DOD_110138423.mp4"
        assertEquals(url, FreeLibraryPlan.parse(plan(row, url).put("mimeType", "video/mp4"), selected, us, "play").streamUrl)
        assertThrows(IllegalArgumentException::class.java) {
            FreeLibraryPlan.parse(plan(row, url), selected, us.copy(country = "unselected"), "play")
        }
        assertThrows(IllegalArgumentException::class.java) {
            FreeLibraryPlan.parse(plan(row, url.replace("DOD_110138423", "DOD_111358131")), selected, us, "play")
        }
        assertTrue(isFreeLibraryArtwork("https://d1ldvf68ux039x.cloudfront.net/thumbs/frames/video/2402/913532/frame.jpg"))
        assertFalse(isFreeLibraryArtwork("https://other.cloudfront.net/thumbs/frames/video/2402/913532/frame.jpg"))
    }

    @Test fun publicLibraryCallsNeverInheritConnectedAuthority() = runBlocking {
        val owner = Account("https://private.invalid", "viewer", "private-token", "device")
        val selected = FreeLibraryItem.parse(item(), "blender")
        val operations = mutableListOf<String>()
        val core = legacyProtocolFixture(Store(owner)) { operation, fields, account ->
            operations += operation
            assertNull(account)
            assertFalse(fields.has("token")); assertFalse(fields.has("server"))
            assertFalse(fields.has("cacheRoot")); assertFalse(fields.has("iroh"))
            assertTrue(fields.getBoolean("enabled")); assertTrue(fields.getBoolean("freeLibrariesEnabled"))
            assertEquals("US", fields.getString("country"))
            when (operation) {
                "freeLibraryBrowse" -> page("blender", listOf(item()))
                "freeLibraryPlan" -> { assertEquals("sample-bunny", fields.getString("itemId")); plan(item()) }
                else -> error("Unexpected private operation")
            }
        }
        assertEquals(1, core.freeLibraryBrowse("blender", us, current = { true }).items.size)
        assertEquals(selected.id, core.freeLibraryPlan(selected, us, current = { true }).item.id)
        assertEquals(listOf("freeLibraryBrowse", "freeLibraryPlan"), operations)
        assertEquals(owner, core.account)
    }

    @Test fun masterAndSourceOffPreventCallsAndSurviveCountryChanges() = runBlocking {
        var calls = 0
        val core = legacyProtocolFixture(Store()) { _, _, _ -> calls++; page("blender", listOf(item())) }
        for (access in listOf(us.copy(masterEnabled = false), us.copy(disabledSources = setOf("blender")))) {
            try { core.freeLibraryBrowse("blender", access, current = { true }); fail("Off source must fail") }
            catch (_: IllegalArgumentException) {}
            assertFalse(access.copy(country = "GB").permits("blender"))
            assertFalse(access.copy(country = "unselected").permits("blender"))
        }
        assertEquals(0, calls)
    }

    @Test fun lateBrowseAndPlanRepliesAreDiscardedAfterPreferenceChange() = runBlocking {
        var current = true
        val selected = FreeLibraryItem.parse(item(), "blender")
        val core = legacyProtocolFixture(Store()) { operation, _, _ ->
            current = false
            if (operation == "freeLibraryPlan") plan(item()) else page("blender", listOf(item()))
        }
        try { core.freeLibraryBrowse("blender", us, current = { current }); fail("Late rows must be discarded") }
        catch (_: CancellationException) {}
        current = true
        try { core.freeLibraryPlan(selected, us, current = { current }); fail("Late plan must be discarded") }
        catch (_: CancellationException) {}
    }

    @Test fun publicDomainTerritoryMustBeExplicitAndCurrent() {
        assertTrue(us.permits("librivox"))
        for (country in listOf("unselected", "GB", "CA")) {
            val access = us.copy(country = country)
            assertFalse(access.permits("librivox")); assertFalse(access.permits("loc"))
            assertTrue(access.permits("blender")); assertTrue(access.permits("ccmixter"))
        }
        assertNotEquals(us, us.copy(revision = us.revision + 1))
    }

    @Test fun bookIsAContainerAndChapterPagesPreserveAllExactIdentities() {
        val book = FreeLibraryItem.parse(item("librivox", "book-253", true), "librivox")
        assertTrue(book.hasChildren)
        assertTrue(FreeLibraryPlayback(book, us).audio)
        val chapters = (1..37).map { item("librivox", "book-253-section-" + (124134 + it)) }
        val result = FreeLibraryPage.parse(page("librivox", chapters), "librivox", "book-253")
        assertEquals(37, result.items.size)
        assertEquals(37, result.items.map { it.id }.distinct().size)
        assertTrue(result.items.none { it.hasChildren })
        assertThrows(IllegalArgumentException::class.java) {
            FreeLibraryPage.parse(page("librivox", listOf(item("librivox", "book-999-section-124135"))), "librivox", "book-253")
        }
    }

    @Test fun pageBoundsAndDuplicateIdentitiesDoNotEnterTheUi() {
        assertThrows(IllegalArgumentException::class.java) {
            FreeLibraryPage.parse(page("blender", listOf(item(), item())), "blender", null)
        }
        assertThrows(IllegalArgumentException::class.java) {
            FreeLibraryPage.parse(page("librivox", (1..51).map { item("librivox", "book-253-section-$it") }), "librivox", "book-253")
        }
        assertThrows(IllegalArgumentException::class.java) {
            FreeLibraryPage.parse(page("blender", listOf(item()), "https://elsewhere.invalid/page"), "blender", null)
        }
    }

    @Test fun trustedPlanCannotChangeIdentityDestinationOrAddCredentials() {
        val selected = FreeLibraryItem.parse(item(), "blender")
        for (mutation in listOf(
            plan(item()).put("itemId", "sintel"),
            plan(item(), "https://elsewhere.invalid/movie.mp4"),
            plan(item(), "https://private@test-streams.mux.dev/x36xhzz/x36xhzz.m3u8"),
            plan(item()).put("headers", JSONObject().put("Authorization", "private")),
            plan(item()).put("server", "https://private.invalid")
        )) assertThrows(IllegalArgumentException::class.java) { FreeLibraryPlan.parse(mutation, selected, us, "play") }
        assertEquals(selected.id, FreeLibraryPlan.parse(plan(item()), selected, us, "play").item.id)
    }

    @Test fun sourceOnlyItemsCannotStartPlaybackOrNativeDownload() = runBlocking {
        var calls = 0
        val core = legacyProtocolFixture(Store()) { _, _, _ -> calls++; error("Must not dispatch") }
        val sourceOnly = FreeLibraryItem.parse(item("ccmixter", "track-71497"), "ccmixter")
        assertThrows(IllegalArgumentException::class.java) { FreeLibraryPlayback(sourceOnly, us) }
        try { core.freeLibraryPlan(sourceOnly, us, "download", current = { true }); fail("No download plan") }
        catch (_: IllegalArgumentException) {}
        assertEquals(0, calls)
    }

    @Test fun itemAndArtworkReferencesCannotChangeTheirProviderAuthority() {
        assertThrows(IllegalArgumentException::class.java) {
            FreeLibraryItem.parse(item().put("sourceUrl", "https://peach.blender.org.attacker.invalid/about/"), "blender")
        }
        assertThrows(IllegalArgumentException::class.java) {
            FreeLibraryItem.parse(item().put("id", "https://elsewhere.invalid/movie.mp4"), "blender")
        }
        assertTrue(isFreeLibraryArtwork("https://archive.org/download/book/book.jpg"))
        assertTrue(safeFreeLibraryArtworkRedirect("https://archive.org/download/book/book.jpg",
            "https://ia800001.us.archive.org/0/items/book/book.jpg"))
        assertFalse(safeFreeLibraryArtworkRedirect("https://archive.org/download/book/book.jpg",
            "https://ia800001.us.archive.org/0/items/other/book.jpg"))
        assertFalse(isFreeLibraryArtwork("https://archive.org.attacker.invalid/download/book/book.jpg"))
        assertFalse(isFreeLibraryArtwork("https://archive.org/download/book/book.jpg?token=private"))
    }

    @Test fun bookBrowseUsesParentIdentityAndDoesNotSendStreamFields() = runBlocking {
        val core = legacyProtocolFixture(Store()) { operation, fields, account ->
            assertEquals("freeLibraryBrowse", operation); assertNull(account)
            assertEquals("book-253", fields.getString("parentItemId"))
            assertEquals("chapters:50", fields.getString("cursor"))
            assertFalse(fields.has("url")); assertFalse(fields.has("streamUrl"))
            page("librivox", listOf(item("librivox", "book-253-section-124200")))
        }
        assertEquals(1, core.freeLibraryBrowse("librivox", us, "chapters:50", parent = "book-253", current = { true }).items.size)
    }

    @Test fun namespacedRemovalsMigrateSamplesWithoutHidingAnotherSource() {
        val removed = freeLibraryRemovalKeys(setOf("loc/film-2023602025"),
            "sample-bunny,sample-carefree\nsample-citizen-soldiers;unknown")
        assertEquals(setOf("blender/sample-bunny", "incompetech/sample-carefree",
            "dvids/sample-citizen-soldiers", "loc/film-2023602025"), removed)
        assertFalse(us.copy(removedItems = removed).permits(FreeLibraryItem.parse(item(), "blender")))
        assertTrue(us.copy(removedItems = removed).permits(FreeLibraryItem.parse(item("blender", "sintel"), "blender")))
        val chapter = FreeLibraryItem.parse(item("librivox", "book-253-section-124135"), "librivox")
        assertFalse(us.copy(removedItems = setOf("librivox/book-253")).permits(chapter))
        assertTrue(us.copy(removedItems = setOf("loc/book-253")).permits(chapter))
    }

    @Test fun wholeAudiobookLoadsAllMetadataPagesThenResolvesOnlyTheSelectedChapter() = runBlocking {
        val operations = mutableListOf<String>()
        val book = FreeLibraryItem.parse(item("librivox", "book-253", true), "librivox")
        val first = (1..50).map { item("librivox", "book-253-section-$it") }
        val second = item("librivox", "book-253-section-51")
        val core = legacyProtocolFixture(Store(Account("https://private.invalid", "viewer", "token", "device"))) { operation, fields, owner ->
            operations += operation
            assertNull(owner); assertFalse(fields.has("token")); assertFalse(fields.has("server"))
            if (operation == "freeLibraryBrowse") {
                assertEquals("book-253", fields.getString("parentItemId"))
                if (fields.has("cursor")) page("librivox", listOf(second))
                else page("librivox", first, "chapters:50")
            } else {
                assertEquals("freeLibraryPlan", operation)
                assertEquals("book-253-section-51", fields.getString("itemId"))
                plan(second, "https://archive.org/download/book/chapter51.mp3").put("mimeType", "audio/mpeg")
            }
        }
        val queue = core.freeLibraryAudioQueue(FreeLibraryPlayback(book, us), current = { true })
        assertEquals(51, queue.size)
        assertEquals(listOf("freeLibraryBrowse", "freeLibraryBrowse"), operations)
        assertEquals("book-253-section-51", core.freeLibraryPlan(queue.last(), us, current = { true }).item.id)
        assertEquals(1, operations.count { it == "freeLibraryPlan" })
        try { core.freeLibraryPlan(book, us, current = { true }); fail("A book container has no single-track plan") }
        catch (_: IllegalArgumentException) {}
    }

    @Test fun repeatedChapterPagesCannotProduceAnEndlessAudioQueue() = runBlocking {
        var calls = 0
        val book = FreeLibraryItem.parse(item("librivox", "book-253", true), "librivox")
        val core = legacyProtocolFixture(Store()) { _, _, _ ->
            calls++
            page("librivox", listOf(item("librivox", "book-253-section-$calls")), "chapters:50")
        }
        try { core.freeLibraryAudioQueue(FreeLibraryPlayback(book, us), current = { true }); fail("Repeated cursor must stop") }
        catch (_: IllegalStateException) {}
        assertEquals(2, calls)
    }

    @Test fun sourceRevocationDuringChapterFetchCannotStartOrReturnAnAdmittedQueue() = runBlocking {
        var current = true
        var calls = 0
        val book = FreeLibraryItem.parse(item("librivox", "book-253", true), "librivox")
        val core = legacyProtocolFixture(Store()) { operation, _, _ ->
            assertEquals("freeLibraryBrowse", operation)
            calls++; current = false
            page("librivox", listOf(item("librivox", "book-253-section-1")), "chapters:50")
        }
        try { core.freeLibraryAudioQueue(FreeLibraryPlayback(book, us), current = { current }); fail("Revoked queue must be discarded") }
        catch (_: CancellationException) {}
        assertEquals(1, calls)
    }

    @Test fun removedChaptersNeverEnterTheAudioQueueOrAPlayPlan() = runBlocking {
        val access = us.copy(removedItems = setOf("librivox/book-253-section-1"))
        val book = FreeLibraryItem.parse(item("librivox", "book-253", true), "librivox")
        val core = legacyProtocolFixture(Store()) { operation, _, _ ->
            assertEquals("freeLibraryBrowse", operation)
            page("librivox", listOf(item("librivox", "book-253-section-1"), item("librivox", "book-253-section-2")))
        }
        val queue = core.freeLibraryAudioQueue(FreeLibraryPlayback(book, access), current = { true })
        assertEquals(listOf("book-253-section-2"), queue.map { it.id })
    }

    @Test fun commonsPlanAndArtworkRetainOnlyTheReviewedFilmIdentity() {
        val row = item("commons", "commons-spring")
        val selected = FreeLibraryItem.parse(row, "commons")
        val access = us.copy(country = "unselected")
        val url = "https://video.blender.org/object-storage/web_videos/3d95fb3d-c866-42c8-9db1-fe82f48ccb95-720.mp4"
        assertEquals(url, FreeLibraryPlan.parse(plan(row, url).put("mimeType", "video/mp4"), selected, access, "play").streamUrl)
        assertThrows(IllegalArgumentException::class.java) {
            FreeLibraryPlan.parse(plan(row, url.replace("-720.mp4", "-1080.mp4")), selected, access, "play")
        }
        val frame = "https://thumb.wikimedia.org/wikipedia/commons/thumb/a/a5/Spring_-_Blender_Open_Movie.webm/960px-Spring_-_Blender_Open_Movie.webm.jpg"
        assertTrue(isFreeLibraryArtwork(frame))
        assertFalse(isFreeLibraryArtwork(frame.replace("Spring_", "Other_")))
        assertFalse(isFreeLibraryArtwork(frame + "?token=private"))
        assertThrows(IllegalArgumentException::class.java) {
            FreeLibraryItem.parse(row.put("id", "unreviewed-film"), "commons")
        }
    }

    @Test fun fullCatalogDefaultsKeepExplicitOptOutsAndSourceOnlyItemsDoNotGainPlayback() = runBlocking {
        var calls = 0
        val core = legacyProtocolFixture(Store()) { _, _, _ -> calls++; error("Source-only item has no media plan") }
        for (source in freeLibrarySourceIds) {
            assertTrue(freeLibraryDefaultEnabled(source))
            assertFalse(us.copy(disabledSources = setOf(source)).permits(source))
        }
        val row = FreeLibraryItem.parse(item("loc", "loc-2023602025").put("permittedActions", JSONArray(listOf("openSource"))), "loc")
        assertThrows(IllegalArgumentException::class.java) { FreeLibraryPlayback(row, us) }
        try { core.freeLibraryPlan(row, us, "download", current = { true }); fail("Source-only item cannot download media") }
        catch (_: IllegalArgumentException) {}
        assertFalse(us.copy(country = "unselected").permits("gutenberg"))
        assertTrue(us.permits("gutenberg")); assertEquals(0, calls)
    }

    private fun reviewedBook(id: String = "book-11") = item("gutenberg", id)
        .put("sourceUrl", "https://www.gutenberg.org/ebooks/" + id.removePrefix("book-"))
        .put("permittedActions", JSONArray(listOf("read", "download", "openSource")))
        .put("license", JSONObject().put("name", "Public domain in the United States")
            .put("url", "https://www.gutenberg.org/policy/permission.html").put("label", "United States public domain"))

    @Test fun reviewedGutenbergBooksAcceptOnlyExactFullTextReadAndDownloadPlans() {
        for ((id, url) in listOf(
            "book-11" to "https://mirrors.xmission.com/gutenberg/1/11/11-0.txt",
            "book-1342" to "https://mirrors.xmission.com/gutenberg/1/3/4/1342/1342-0.txt")) {
            val row = reviewedBook(id)
            val selected = FreeLibraryItem.parse(row, "gutenberg")
            assertEquals("book", selected.kind)
            assertEquals(setOf("read", "download", "openSource"), selected.permittedActions)
            assertFalse(selected.hasChildren)
            for (action in listOf("read", "download")) {
                val result = FreeLibraryPlan.parse(plan(row, url).put("mimeType", "text/plain"), selected, us, action)
                assertEquals(url, result.streamUrl); assertEquals("text/plain", result.mimeType)
            }
            assertThrows(IllegalArgumentException::class.java) {
                FreeLibraryPlan.parse(plan(row, url).put("mimeType", "text/plain"), selected, us, "play")
            }
            assertThrows(IllegalArgumentException::class.java) { FreeLibraryPlayback(selected, us) }
        }
    }

    @Test fun reviewedBookPlansRejectChangedMirrorIdentityMimeAndCountry() {
        val row = reviewedBook()
        val selected = FreeLibraryItem.parse(row, "gutenberg")
        val url = "https://mirrors.xmission.com/gutenberg/1/11/11-0.txt"
        for (changed in listOf(
            "https://mirrors.xmission.com/gutenberg/1/3/4/1342/1342-0.txt",
            "https://www.gutenberg.org/cache/epub/11/pg11.txt",
            url + "?token=private", url.replace("mirrors.xmission.com", "mirror.invalid"))) {
            assertThrows(IllegalArgumentException::class.java) {
                FreeLibraryPlan.parse(plan(row, changed).put("mimeType", "text/plain"), selected, us, "read")
            }
        }
        for (mime in listOf("video/mp4", "application/pdf", "text/html", "application/epub+zip")) {
            assertThrows(IllegalArgumentException::class.java) {
                FreeLibraryPlan.parse(plan(row, url).put("mimeType", mime), selected, us, "read")
            }
        }
        for (access in listOf(us.copy(country = "unselected"), us.copy(country = "GB"),
            us.copy(masterEnabled = false), us.copy(disabledSources = setOf("gutenberg")),
            us.copy(removedItems = setOf("gutenberg/book-11")))) {
            assertThrows(IllegalArgumentException::class.java) {
                FreeLibraryPlan.parse(plan(row, url).put("mimeType", "text/plain"), selected, access, "read")
            }
        }
        for (id in listOf("book-0011", "book-12", "11", "book-11-section-1")) {
            assertFalse(FreeLibraryItem.validId("gutenberg", id))
        }
    }

    @Test fun reviewedBookReadUsesAnonymousSharedCoreAndDiscardsAStalePreferenceReply(): Unit = runBlocking {
        val owner = Account("https://private.invalid", "viewer", "private-token", "device")
        val row = reviewedBook()
        val selected = FreeLibraryItem.parse(row, "gutenberg")
        var changed = false
        var calls = 0
        val core = legacyProtocolFixture(Store(owner)) { operation, fields, account ->
            calls++
            assertEquals("freeLibraryPlan", operation)
            assertEquals("read", fields.getString("action"))
            assertEquals("book-11", fields.getString("itemId"))
            assertNull(account)
            for (privateField in listOf("server", "token", "userId", "cacheRoot", "streamUrl"))
                assertFalse(fields.has(privateField))
            if (calls == 2) changed = true
            plan(row, "https://mirrors.xmission.com/gutenberg/1/11/11-0.txt").put("mimeType", "text/plain")
        }
        assertEquals("book-11", core.freeLibraryPlan(selected, us, "read", current = { !changed }).item.id)
        try {
            core.freeLibraryPlan(selected, us, "read", current = { !changed })
            fail("A changed source generation must discard the returned text plan.")
        } catch (_: CancellationException) {}
        assertEquals(owner, core.account)
    }
}
