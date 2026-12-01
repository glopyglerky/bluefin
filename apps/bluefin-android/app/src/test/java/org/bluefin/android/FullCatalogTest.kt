package org.bluefin.android

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.security.MessageDigest
import java.util.Base64

class FullCatalogTest {
    private val access = FreeLibraryAccess(true, emptySet(), "US", 3)
    private fun item(source: String, id: String, kind: String = "book", actions: List<String> = listOf("read", "download", "openSource"), children: Boolean = false): JSONObject {
        val sourceURL = when (source) {
            "gutenberg" -> "https://www.gutenberg.org/ebooks/" + id.removePrefix("ebook-")
            "internet-archive" -> "https://archive.org/details/" + id.removePrefix("archive-").substringBefore(':')
            "incompetech" -> "https://incompetech.com/music/royalty-free/index.html?isrc=" + id.removePrefix("isrc-")
            "blender" -> "https://video.blender.org/videos/watch/" + id.removePrefix("video-")
            "commons" -> "https://commons.wikimedia.org/wiki/File:Published_work.jpg"
            "radio-browser" -> "https://broadcaster.example.org/"
            else -> "https://publisher.example.org/source"
        }
        return JSONObject().put("sourceId", source).put("id", id).put("title", "Published work " + id)
            .put("kind", kind).put("creator", "Original publisher").put("description", "Complete licensed work")
            .put("durationSeconds", JSONObject.NULL).put("artwork", JSONObject.NULL).put("sourceUrl", sourceURL)
            .put("license", JSONObject().put("name", "CC BY 4.0").put("label", "Attribution").put("url", "https://creativecommons.org/licenses/by/4.0/"))
            .put("attribution", "Original publisher, title and license").put("allowedCountries", JSONArray(if (source == "gutenberg") listOf("US") else emptyList<String>()))
            .put("permittedActions", JSONArray(actions)).put("hasChildren", children)
    }
    private fun parsed(row: JSONObject, external: Boolean = false) = FreeLibraryItem.parse(row, row.getString("sourceId"), external)
    private fun plan(row: JSONObject, url: String, mime: String) = JSONObject().put("schema", 1)
        .put("sourceId", row.getString("sourceId")).put("itemId", row.getString("id"))
        .put("item", row).put("streamUrl", url).put("mimeType", mime)
    private fun page(count: Int, start: Int, next: String?): FreeLibraryPage {
        val rows = (0 until count).map { parsed(item("gutenberg", "ebook-" + (start + it + 1))) }
        return FreeLibraryPage("gutenberg", rows, next)
    }
    private class Store(owner: Account? = null) : CleanupStore {
        var state = CleanupState(owner = owner)
        override fun load() = state
        override fun begin() {}
        override fun write(state: CleanupState) { this.state = state }
        override fun end() {}
    }
    @Test fun canonicalDynamicIdentitiesRejectUrlsTraversalAndUnknownDirectoryAliases() {
        for ((source, id) in listOf("blender" to "video-3d95fb3d-c866-42c8-9db1-fe82f48ccb95",
            "incompetech" to "isrc-USUAN2600004", "gutenberg" to "ebook-84", "commons" to "commons-42",
            "internet-archive" to ("archive-" + "a".repeat(100) + ":" + "b".repeat(64)),
            "radio-browser" to "station-595687e1-9fa0-49d7-8cb7-d6ed63f6d8b3", "loc" to "loc-2023602025"))
            assertTrue("$source/$id", FreeLibraryItem.validId(source, id))
        for (source in freeLibrarySourceIds) {
            assertFalse(FreeLibraryItem.validId(source, "https://publisher.example.org/file"))
            assertFalse(FreeLibraryItem.validId(source, "directory"))
        }
        assertFalse(FreeLibraryItem.validId("internet-archive", "archive-../secret:" + "a".repeat(64)))
        assertFalse(FreeLibraryItem.validId("gutenberg", "ebook-084"))
    }
    @Test fun dynamicGutenbergUsesExactFullTextMirrorAndCurrentCountry() {
        val row = item("gutenberg", "ebook-1342"); val selected = parsed(row)
        val url = "https://gutenberg.pglaf.org/cache/epub/1342/pg1342.txt"
        assertEquals(url, FreeLibraryPlan.parse(plan(row, url, "text/plain"), selected, access, "read").streamUrl)
        for (bad in listOf(url.replace("1342", "84"), url + "?token=secret", url.replace("gutenberg.pglaf.org", "www.gutenberg.org")))
            assertThrows(IllegalArgumentException::class.java) { FreeLibraryPlan.parse(plan(row, bad, "text/plain"), selected, access, "read") }
        assertThrows(IllegalArgumentException::class.java) { FreeLibraryPlan.parse(plan(row, url, "text/plain"), selected, access.copy(country = "unselected"), "read") }
    }
    @Test fun providerPageSizesAndOffsetsMatchGutenbergAndCommons() {
        val rows = JSONArray((1..32).map { item("gutenberg", "ebook-$it") })
        val value = JSONObject().put("schema", 1).put("sourceId", "gutenberg").put("items", rows).put("nextCursor", "remote:32")
        assertEquals(32, FreeLibraryPage.parse(value, "gutenberg", null).items.size)
        assertThrows(IllegalArgumentException::class.java) { FreeLibraryPage.parse(JSONObject(value.toString()).put("nextCursor", "remote:20"), "gutenberg", null) }
        assertEquals(5, freeLibraryPageLimit("commons", null)); assertEquals(50, freeLibraryPageLimit("internet-archive", "archive-work"))
        assertTrue(freeLibraryCursor("commons", null, "remote:5")); assertFalse(freeLibraryCursor("commons", null, "remote:6"))
    }
    @Test fun encodedPublisherFilenamesRetainTheApprovedMediaHostAndPath() {
        val row = item("incompetech", "isrc-USUAN2600004", "audio", listOf("play", "download", "openSource"))
        val url = "https://incompetech.com/music/royalty-free/mp3-royaltyfree/The%20Britons.mp3"
        assertEquals(url, FreeLibraryPlan.parse(plan(row, url, "audio/mpeg"), parsed(row), access, "play").streamUrl)
        for (bad in listOf(url.replace("The%20Britons", "..%2Fsecret"), url.replace("incompetech.com", "elsewhere.example.org"), url + "?signature=secret"))
            assertThrows(IllegalArgumentException::class.java) { FreeLibraryPlan.parse(plan(row, bad, "audio/mpeg"), parsed(row), access, "play") }
    }
    @Test fun blenderDynamicVideoCannotSelectAnotherMovieAsset() {
        val id = "3d95fb3d-c866-42c8-9db1-fe82f48ccb95"
        val row = item("blender", "video-$id", "movie", listOf("play", "download", "openSource"))
        val url = "https://video.blender.org/object-storage/web_videos/$id-720.mp4"
        assertEquals(url, FreeLibraryPlan.parse(plan(row, url, "video/mp4"), parsed(row), access, "play").streamUrl)
        assertThrows(IllegalArgumentException::class.java) { FreeLibraryPlan.parse(plan(row, url.replace(id, "different"), "video/mp4"), parsed(row), access, "play") }
    }
    @Test fun archiveWorkChildrenRetainExactParentRemovalAndPerFilePermissions() {
        val parent = item("internet-archive", "archive-work", "book", listOf("browse", "openSource"), true)
        val id = "archive-work:" + "a".repeat(64)
        val row = item("internet-archive", id)
        val value = JSONObject().put("schema", 1).put("sourceId", "internet-archive").put("items", JSONArray().put(row)).put("nextCursor", JSONObject.NULL)
        assertEquals(id, FreeLibraryPage.parse(value, "internet-archive", "archive-work").items.single().id)
        assertThrows(IllegalArgumentException::class.java) { FreeLibraryPlayback(parsed(parent), access) }
        assertFalse(access.copy(removedItems = setOf("internet-archive/archive-work")).permits(parsed(row)))
        val url = "https://ia800001.us.archive.org/1/items/work/Full%20Book.pdf"
        assertEquals(url, FreeLibraryPlan.parse(plan(row, url, "application/pdf"), parsed(row), access, "read").streamUrl)
        assertThrows(IllegalArgumentException::class.java) { FreeLibraryPlan.parse(plan(row, url.replace("/items/work/", "/items/other/"), "application/pdf"), parsed(row), access, "read") }
    }
    @Test fun radioPlanRetainsBroadcastRightsAndNeverAddsDownload() {
        val row = item("radio-browser", "station-595687e1-9fa0-49d7-8cb7-d6ed63f6d8b3", "audio", listOf("play", "openSource"))
        val url = "https://stream.broadcaster.example.org/live.aac?channel=music"
        assertEquals(url, FreeLibraryPlan.parse(plan(row, url, "audio/aac"), parsed(row), access, "play").streamUrl)
        assertThrows(IllegalArgumentException::class.java) { FreeLibraryPlan.parse(plan(row, url, "audio/aac"), parsed(row), access, "download") }
        for (bad in listOf("https://192.168.1.1/live.aac", url + "&token=secret", "https://speaker.local/live.aac"))
            assertThrows(IllegalArgumentException::class.java) { FreeLibraryPlan.parse(plan(row, bad, "audio/aac"), parsed(row), access, "play") }
    }
    @Test fun fullCatalogWindowKeepsFourPagesAndReloadsItsImmediateEmptyBackfillSuccessor() = runBlocking {
        val window = FreeLibraryWindow("gutenberg"); val sizes = listOf(1,0,2,3,4,5)
        sizes.forEachIndexed { index, count -> window.accept(window.known[index], page(count,index*32,if (index < 5) "remote:" + (index+1)*32 else null)) }
        assertEquals(listOf(2,3,4,5), window.residentIndices)
        val markers = window.known.toList(); val requests = mutableListOf<String?>()
        loadFreeLibraryPages(window, window.known[1], { true }, { cursor ->
            requests += cursor
            if (cursor == "remote:32") page(0,32,"remote:320") else {
                assertEquals("remote:64",cursor); page(2,64,"remote:640")
            }
        }, {})
        assertEquals(listOf("remote:32","remote:64"),requests)
        assertEquals(listOf(1,2,3,4),window.residentIndices); assertEquals(markers,window.known)
        assertEquals(0,window.earlier?.index); assertEquals(5,window.next?.index)
    }
    @Test fun emptyCatalogLoopAndRetiredReplyNeverPublishUnboundedRows() = runBlocking {
        val window = FreeLibraryWindow("gutenberg"); var calls = 0
        try { loadFreeLibraryPages(window,window.known[0],{true},{page(0,0,"remote:" + (++calls)*32)},{}) ; fail("Empty loop must stop") }
        catch (expected: IllegalStateException) { assertTrue(expected.message!!.contains("five empty")) }
        assertEquals(5,calls); assertEquals(4,window.residentIndices.size)
        val retired = FreeLibraryWindow("gutenberg"); var current = true; var publications = 0
        try { loadFreeLibraryPages(retired,retired.known[0],{current},{current=false;page(1,0,null)},{publications++}); fail("Retired reply") }
        catch (_: CancellationException) {}
        assertEquals(0,publications); assertTrue(retired.items.isEmpty())
    }
    private fun resource(row: JSONObject, mime: String, bytes: ByteArray): JSONObject = JSONObject()
        .put("schema",1).put("sourceId",row.getString("sourceId")).put("itemId",row.getString("id")).put("item",row)
        .put("mimeType",mime).put("byteCount",bytes.size).put("contentSha256",MessageDigest.getInstance("SHA-256").digest(bytes).joinToString(""){"%02x".format(it.toInt() and 255)})
        .apply { if (mime == "text/plain") put("text",bytes.toString(Charsets.UTF_8)) else put("base64",Base64.getEncoder().encodeToString(bytes)) }
    @Test fun completeTextResourceKeepsAllTextAndSurrogateSafeLazyRows() {
        val row=item("gutenberg","ebook-1342"); val text="a".repeat(4095)+"\uD83C\uDF0A"+"\n\n"+"b".repeat(6000)
        val result=FreeLibraryResource.parse(resource(row,"text/plain",text.toByteArray()),parsed(row),access,"read")
        assertEquals(text,result.text); val chunks=sourceTextChunks(result.text!!)
        assertEquals(text,chunks.joinToString("")); assertTrue(chunks.all { it.length <= 4096 && !it.last().isHighSurrogate() })
    }
    @Test fun resourceRejectsChangedIdentityDigestLengthMixedPayloadAndPrivateFields() {
        val row=item("gutenberg","ebook-1342"); val original=resource(row,"text/plain","Complete book".toByteArray())
        val invalid=listOf(JSONObject(original.toString()).put("itemId","ebook-84"),JSONObject(original.toString()).put("contentSha256","0".repeat(64)),
            JSONObject(original.toString()).put("byteCount",1),JSONObject(original.toString()).put("base64","YQ=="),JSONObject(original.toString()).put("token","private"))
        invalid.forEach { assertThrows(IllegalArgumentException::class.java) { FreeLibraryResource.parse(it,parsed(row),access,"read") } }
    }
    @Test fun commonsImageResourceRequiresExplicitDownloadGrantAndExactBodyFormat() {
        val row=item("commons","commons-42","image",listOf("download","openSource"))
        val bytes=Base64.getDecoder().decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aSp0AAAAASUVORK5CYII=")
        assertArrayEquals(bytes,FreeLibraryResource.parse(resource(row,"image/png",bytes),parsed(row),access,"download").bytes)
        assertThrows(IllegalArgumentException::class.java) { FreeLibraryResource.parse(resource(row,"image/jpeg",bytes),parsed(row),access,"download") }
        assertThrows(IllegalArgumentException::class.java) { FreeLibraryResource.parse(resource(row,"image/png",bytes),parsed(row),access,"read") }
    }
    @Test fun resourceRequestsUseOnlyIdentityAndDiscardLatePreferenceChanges() = runBlocking<Unit> {
        val row=item("gutenberg","ebook-1342"); var current=true; var calls=0
        val core=CoreClient(Store(Account("https://private.example.org","viewer","private-token","device"))) { operation, fields, owner ->
            assertEquals("freeLibraryResource",operation); assertNull(owner)
            assertEquals(setOf("sourceId","itemId","country","enabled","freeLibrariesEnabled","action","requestId"),fields.keys().asSequence().toSet())
            calls++;current=false;resource(row,"text/plain","Complete book".toByteArray())
        }
        try { core.freeLibraryResource(parsed(row),access,"read"){current};fail("Changed source cannot return a book") }
        catch (_: CancellationException) {}
        assertEquals(1,calls)
        assertThrows(IllegalArgumentException::class.java) { freeLibraryRequestFields("freeLibraryResource",JSONObject().put("streamUrl","https://publisher.example.org/book.txt")) }
    }
    @Test fun m3uDescriptorAndSourceOnlyCapabilitiesDoNotCreateDownloadRights() {
        val descriptor=ExternalSourceDescriptor.input("m3u","https://publisher.example.org/channels.m3u",null)
        assertEquals("m3u",descriptor.kind)
        assertTrue(freeLibraryKinds.contains("tvChannel"))
        assertThrows(IllegalArgumentException::class.java) { ExternalSourceDescriptor.input("m3u","https://secret@publisher.example.org/channels.m3u",null) }
        assertThrows(IllegalArgumentException::class.java) { freeLibraryRequestFields("externalSourceResource",JSONObject().put("headers",JSONObject())) }
    }
    @Test fun archiveAudioCollectionLoadsEveryFileBeforeResolvingOnlyTheChosenTrack() = runBlocking {
        val book=parsed(item("internet-archive","archive-work","audiobook",listOf("browse","openSource"),true))
        var browses=0;var plans=0
        fun chapter(index:Int)=item("internet-archive","archive-work:"+"%064x".format(index),"audio",listOf("play","download","openSource"))
        val core=CoreClient(Store()){operation,fields,owner->
            assertNull(owner)
            if(operation=="freeLibraryBrowse") {
                browses++;assertEquals("archive-work",fields.getString("parentItemId"))
                val second=fields.optString("cursor")=="chapters:50"
                JSONObject().put("schema",1).put("sourceId","internet-archive")
                    .put("items",JSONArray(if(second)listOf(chapter(51)) else (1..50).map(::chapter)))
                    .put("nextCursor",if(second)JSONObject.NULL else "chapters:50")
            } else {
                assertEquals("freeLibraryPlan",operation);plans++
                assertEquals(chapter(51).getString("id"),fields.getString("itemId"))
                plan(chapter(51),"https://ia800001.us.archive.org/1/items/work/51.mp3","audio/mpeg")
            }
        }
        val queue=core.freeLibraryAudioQueue(FreeLibraryPlayback(book,access)){true}
        assertEquals(51,queue.size);assertEquals(2,browses);assertEquals(0,plans)
        core.freeLibraryPlan(queue.last(),access,current={true});assertEquals(1,plans)
    }


    @Test fun failedEarlierCatalogPageRetriesItsExactCursorWithoutLosingTheWindow() = runBlocking {
        val window = FreeLibraryWindow("gutenberg")
        repeat(6) { index -> window.accept(window.known[index],
            page(1, index * 32, if (index < 5) "remote:" + (index + 1) * 32 else null)) }
        val markers = window.known.toList()
        val resident = window.residentIndices
        var retryPoint = requireNotNull(window.earlier)
        val requested = mutableListOf<String?>()
        try {
            loadFreeLibraryPages(window, retryPoint, { true }, { cursor ->
                requested += cursor
                throw java.io.IOException("Temporary publisher failure")
            }, {}, { retryPoint = it })
            fail("The failed earlier page must stay retryable")
        } catch (_: java.io.IOException) {}
        assertEquals("remote:32", retryPoint.cursor)
        assertEquals(resident, window.residentIndices)
        assertEquals(markers, window.known)
        loadFreeLibraryPages(window, retryPoint, { true }, { cursor ->
            requested += cursor
            page(1, 32, "remote:64")
        }, {}, { retryPoint = it })
        assertEquals(listOf("remote:32", "remote:32"), requested)
        assertEquals(listOf(1, 2, 3, 4), window.residentIndices)
        assertEquals(markers, window.known)
        assertEquals(5, window.next?.index)
    }
    @Test fun failedPageAfterEmptyBackfillRetriesTheActualAttemptedSuccessor() = runBlocking {
        val window = FreeLibraryWindow("gutenberg")
        val sizes = listOf(1, 0, 2, 3, 4, 5)
        sizes.forEachIndexed { index, count -> window.accept(window.known[index],
            page(count, index * 32, if (index < 5) "remote:" + (index + 1) * 32 else null)) }
        val markers = window.known.toList()
        var retryPoint = window.known[1]
        val requested = mutableListOf<String?>()
        try {
            loadFreeLibraryPages(window, retryPoint, { true }, { cursor ->
                requested += cursor
                if (cursor == "remote:32") page(0, 32, "remote:64")
                else throw java.io.IOException("Failed after the empty page")
            }, {}, { retryPoint = it })
            fail("The actual failing successor must be exposed")
        } catch (_: java.io.IOException) {}
        assertEquals("remote:64", retryPoint.cursor)
        loadFreeLibraryPages(window, retryPoint, { true }, { cursor ->
            requested += cursor
            page(2, 64, "remote:96")
        }, {}, { retryPoint = it })
        assertEquals(listOf("remote:32", "remote:64", "remote:64"), requested)
        assertEquals(markers, window.known)
        assertEquals(listOf(1, 2, 3, 4), window.residentIndices)
    }
    @Test fun emptyCatalogBudgetContinuesOnlyAtTheNextUnfetchedCursorAfterExplicitRetry() = runBlocking {
        val window = FreeLibraryWindow("gutenberg")
        var retryPoint = window.known.first()
        var calls = 0
        try {
            loadFreeLibraryPages(window, retryPoint, { true }, {
                page(0, 0, "remote:" + (++calls) * 32)
            }, {}, { retryPoint = it })
            fail("The five-empty-page budget must stop automatic work")
        } catch (expected: IllegalStateException) {
            assertTrue(expected.message!!.contains("five empty"))
        }
        assertEquals(5, calls)
        assertEquals(5, retryPoint.index)
        assertEquals("remote:160", retryPoint.cursor)
        loadFreeLibraryPages(window, retryPoint, { true }, { cursor ->
            calls++
            assertEquals("remote:160", cursor)
            page(1, 160, null)
        }, {}, { retryPoint = it })
        assertEquals(6, calls)
        assertEquals("ebook-161", window.items.single().id)
        assertNull(window.next)
    }
}
