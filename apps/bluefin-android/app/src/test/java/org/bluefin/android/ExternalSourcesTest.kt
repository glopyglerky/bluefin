package org.bluefin.android

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class ExternalSourcesTest {
    private val sourceId = "custom-" + "a".repeat(24)
    private val itemId = "entry-" + "b".repeat(32)
    private val cursor = "external:eyJ1IjoiaHR0cHM6Ly9tZWRpYS5leGFtcGxlLm9yZy9mZWVkIiwibyI6MjB9"
    private class Store : CleanupStore {
        override fun load() = CleanupState()
        override fun begin() {}
        override fun write(state: CleanupState) {}
        override fun end() {}
    }
    private fun record(): ExternalSourceRecord = ExternalSourceRecord.parse(JSONObject()
        .put("descriptor", JSONObject().put("kind", "rss").put("url", "https://media.example.org/feed?language=en"))
        .put("source", JSONObject().put("id", sourceId).put("title", "Publisher feed")
            .put("description", "Explicitly added public feed").put("mediaTypes", JSONArray(listOf("audio", "book")))
            .put("defaultEnabled", true).put("requiresAccount", false).put("supportsSearch", true)
            .put("permittedActions", JSONArray(listOf("browse", "openSource")))
            .put("eligibility", JSONObject().put("kind", "publisher").put("eligible", true).put("allowedCountries", JSONArray()))))
    private fun access() = FreeLibraryAccess(true, emptySet(), "unselected", customSources = mapOf(sourceId to record()))
    private fun row(id: String = itemId, kind: String = "audio", children: Boolean = false): JSONObject =
        JSONObject().put("sourceId", sourceId).put("id", id).put("title", "Selected publisher item")
            .put("kind", kind).put("creator", "Publisher").put("description", "The publisher's feed description")
            .put("durationSeconds", JSONObject.NULL).put("artwork", JSONObject.NULL)
            .put("sourceUrl", "https://media.example.org/title?id=20&lang=en")
            .put("license", JSONObject().put("name", "Publisher terms").put("url", "https://media.example.org/terms")
                .put("label", "Publisher-provided source"))
            .put("attribution", "Publisher · Original source").put("allowedCountries", JSONArray())
            .put("permittedActions", JSONArray(if (children) listOf("browse", "openSource")
                else if (kind == "book") listOf("read", "download", "openSource") else listOf("play", "openSource")))
            .put("hasChildren", children).put("catalogCursor", cursor)
    private fun page(item: JSONObject = row()) = JSONObject().put("schema", 1).put("sourceId", sourceId)
        .put("items", JSONArray().put(item)).put("nextCursor", JSONObject.NULL)

    @Test fun explicitDescriptorsPersistWithoutAccountFieldsOrChangingPublisherEligibility() {
        val value = record()
        val restored = ExternalSourceRecord.saved(JSONArray().put(value.json()).toString())
        assertEquals(value, restored[sourceId])
        assertEquals("publisher", restored[sourceId]!!.source.eligibilityKind)
        assertTrue(access().permits(sourceId))
        assertFalse(access().copy(masterEnabled = false).permits(sourceId))
        assertFalse(access().copy(disabledSources = setOf(sourceId)).permits(sourceId))
        assertFalse(access().copy(customSources = emptyMap()).permits(sourceId))
        assertThrows(IllegalArgumentException::class.java) {
            ExternalSourceDescriptor.parse(value.descriptor.json().put("token", "private"))
        }
    }

    @Test fun customUrlsAreSeparateFromFixedBuiltinProviderRoutes() {
        assertTrue(externalSourceHttps("https://media.example.org/Book%20One?language=en"))
        assertFalse(freeLibraryHttps("https://media.example.org/Book%20One?language=en"))
        for (url in listOf("http://media.example.org/feed", "https://user:secret@media.example.org/feed",
            "https://127.0.0.1/feed", "https://device.local/feed", "https://metadata.internal/feed", "https://media.example.org/feed#hidden")) {
            assertThrows(IllegalArgumentException::class.java) { ExternalSourceDescriptor.input("rss", url, null) }
        }
        assertThrows(IllegalArgumentException::class.java) {
            FreeLibraryItem.parse(row().put("sourceId", "blender").put("id", "sample-bunny"), "blender")
        }
    }

    @Test fun navigationAndLaterPageRecordsKeepOpaqueCoreCursors() {
        val navigation = row("nav-" + "c".repeat(32), "book", true)
        val parsed = FreeLibraryPage.parse(page(navigation), sourceId, null, external = true)
        assertTrue(parsed.items.single().hasChildren)
        assertEquals(cursor, parsed.items.single().catalogCursor)
        assertEquals(setOf("browse", "openSource"), parsed.items.single().permittedActions)
        assertThrows(IllegalArgumentException::class.java) {
            FreeLibraryPlayback(parsed.items.single(), access())
        }
        val longTitle = "A".repeat(1024)
        assertEquals(longTitle, FreeLibraryItem.parse(row().put("title", longTitle), sourceId, true).title)
    }

    @Test fun selectedExternalItemUsesExactDescriptorAndCursorWithoutCallerMediaOrPrivateAuthority() = runBlocking {
        val selected = FreeLibraryItem.parse(row(), sourceId, true)
        val core = CoreClient(Store()) { operation, fields, owner ->
            assertNull(owner)
            assertEquals("externalSourcePlan", operation)
            assertEquals(sourceId, fields.getString("sourceId"))
            assertEquals(itemId, fields.getString("itemId"))
            assertEquals(cursor, fields.getString("cursor"))
            assertEquals("rss", fields.getJSONObject("source").getString("kind"))
            assertFalse(fields.has("streamUrl")); assertFalse(fields.has("url")); assertFalse(fields.has("token"))
            JSONObject().put("schema", 1).put("sourceId", sourceId).put("itemId", itemId)
                .put("streamUrl", "https://cdn.example.org/chapter.mp3?version=2").put("mimeType", "audio/mpeg").put("item", row())
        }
        assertEquals("https://cdn.example.org/chapter.mp3?version=2",
            core.freeLibraryPlan(selected, access(), current = { true }).streamUrl)
    }

    @Test fun removedCustomItemsCannotBeReplayedOrReappearAfterSourceRefresh() = runBlocking {
        val selected = FreeLibraryItem.parse(row(), sourceId, true)
        val removed = access().copy(removedItems = setOf(selected.key))
        val core = CoreClient(Store()) { operation, _, _ ->
            assertEquals("externalSourceBrowse", operation)
            page()
        }
        assertFalse(removed.permits(selected))
        assertTrue(core.freeLibraryBrowse(sourceId, removed, current = { true }).items.isEmpty())
        try { core.freeLibraryPlan(selected, removed, current = { true }); fail("Removed item must not get a plan") }
        catch (_: IllegalArgumentException) {}
        assertEquals(setOf(selected.key), freeLibraryRemovalKeys(setOf(selected.key), null))
    }

    @Test fun publicRequestEnvelopeRejectsPrivateAndCallerStreamFields() {
        for (field in listOf("token", "server", "account", "headers", "streamUrl", "iroh", "cacheRoot")) {
            assertThrows(IllegalArgumentException::class.java) {
                freeLibraryRequestFields("externalSourcePlan", JSONObject().put(field, "private"))
            }
        }
        assertThrows(IllegalArgumentException::class.java) {
            freeLibraryRequestFields("externalSourceInspect", JSONObject().put("source", "x".repeat(17000)))
        }
    }

    @Test fun nativeCancelIsSentWhileTheSynchronousOriginalCallIsStillBlocked() = runBlocking {
        val entered = CompletableDeferred<String>()
        val cancelled = CompletableDeferred<String>()
        val release = CountDownLatch(1)
        val core = CoreClient(Store()) { operation, fields, owner ->
            assertNull(owner)
            when (operation) {
                "externalSourceBrowse" -> {
                    entered.complete(fields.getString("requestId"))
                    check(release.await(5, TimeUnit.SECONDS))
                    page()
                }
                "freeLibraryCancel" -> {
                    assertEquals(1, release.count.toInt())
                    cancelled.complete(fields.getString("requestId"))
                    JSONObject().put("cancelled", true)
                }
                else -> error("Unexpected request")
            }
        }
        val work = launch(Dispatchers.Default) { core.freeLibraryBrowse(sourceId, access(), current = { true }) }
        try {
            val id = withTimeout(3000) { entered.await() }
            work.cancel()
            assertEquals(id, withTimeout(3000) { cancelled.await() })
            assertEquals(1, release.count.toInt())
        } finally { release.countDown(); work.cancelAndJoin() }
    }

    @Test fun bookReadPlanKeepsPermissionAndFormatWhileRejectingIdentityOrCredentials() {
        val selected = FreeLibraryItem.parse(row(kind = "book"), sourceId, true)
        val raw = JSONObject().put("schema", 1).put("sourceId", sourceId).put("itemId", itemId)
            .put("item", row(kind = "book")).put("streamUrl", "https://media.example.org/book.pdf").put("mimeType", "application/pdf")
        assertEquals("application/pdf", FreeLibraryPlan.parse(raw, selected, access(), "read").mimeType)
        assertThrows(IllegalArgumentException::class.java) {
            FreeLibraryPlan.parse(JSONObject(raw.toString()).put("headers", JSONObject()), selected, access(), "read")
        }
        assertThrows(IllegalArgumentException::class.java) {
            FreeLibraryPlan.parse(JSONObject(raw.toString()).put("itemId", "entry-" + "d".repeat(32)), selected, access(), "read")
        }
    }
}
