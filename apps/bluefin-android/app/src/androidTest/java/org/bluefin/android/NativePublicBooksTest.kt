package org.bluefin.android

import android.content.Intent
import android.graphics.Bitmap
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.TimeUnit

/** Real shared-core book plans, complete upstream text and the production native reader.
 * The US source selection is a temporary fixture setting on an explicitly disposable app.
 */
@RunWith(AndroidJUnit4::class)
class NativePublicBooksTest {
    private val instrumentation get() = InstrumentationRegistry.getInstrumentation()
    private val context get() = instrumentation.targetContext

    private fun nodes(): List<AccessibilityNodeInfo> {
        val output = mutableListOf<AccessibilityNodeInfo>()
        fun visit(node: AccessibilityNodeInfo?, depth: Int) {
            if (node == null || depth > 40 || output.size >= 1500) return
            output += node
            for (index in 0 until node.childCount) visit(node.getChild(index), depth + 1)
        }
        visit(instrumentation.uiAutomation.rootInActiveWindow, 0)
        return output
    }
    private suspend fun eventually(message: String, seconds: Long = 30, condition: () -> Boolean) {
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(seconds)
        while (System.nanoTime() < end) {
            if (condition()) return
            delay(100)
        }
        fail(message)
    }
    private fun evidence(name: String, report: JSONObject) {
        val root = File(context.getExternalFilesDir(null), "book-reader-acceptance").apply { mkdirs() }
        report.put("capturedAt", java.time.Instant.now().toString())
        report.put("nodes", JSONArray().apply {
            nodes().filter { !it.text.isNullOrBlank() || !it.contentDescription.isNullOrBlank() }.take(400).forEach {
                put(JSONObject().put("text", it.text?.toString()?.take(1024) ?: "")
                    .put("label", it.contentDescription?.toString()?.take(1024) ?: "").put("scrollable", it.isScrollable))
            }
        })
        File(root, name + ".json").writeText(report.toString(2))
        instrumentation.uiAutomation.takeScreenshot()?.let { bitmap ->
            File(root, name + ".png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
            bitmap.recycle()
        }
    }

    private suspend fun completeText(core: CoreClient, item: FreeLibraryItem, access: FreeLibraryAccess): JSONObject {
        val resource = core.freeLibraryResource(item, access, "read") { FreeLibraryPreferences.read(context) == access }
        assertEquals("text/plain", resource.mimeType)
        val text = requireNotNull(resource.text)
        assertTrue(text.contains("*** START OF THE PROJECT GUTENBERG EBOOK"))
        assertTrue(text.contains("*** END OF THE PROJECT GUTENBERG EBOOK"))
        assertTrue(resource.bytes.size > when (item.id) { "ebook-11" -> 140_000; "ebook-1342" -> 700_000; else -> 50_000 })
        return JSONObject().put("itemId", item.id).put("bytes", resource.bytes.size)
            .put("sha256", MessageDigest.getInstance("SHA-256").digest(resource.bytes).joinToString("") { "%02x".format(it.toInt() and 255) })
            .put("completeBookMarkers", true).put("sharedResourceIntegrityVerified", true)
    }

    @Test fun reviewedWholeBooksRenderFromRealTextAndCloseWhenTheirSourceTurnsOff(): Unit = runBlocking {
        val args = InstrumentationRegistry.getArguments()
        assumeTrue(args.getString("bluefinDisposableDevice") == "true")
        assumeTrue(args.getString("bluefinReviewedBooksFixture") == "true")
        val commit = args.getString("bluefinSourceCommit", "").orEmpty()
        val nativeHash = args.getString("bluefinNativeCoreSha256", "").orEmpty()
        assertTrue(commit.matches(Regex("[0-9a-f]{40}"))); assertTrue(nativeHash.matches(Regex("[0-9a-f]{64}")))
        assertTrue(NativeCore.available)
        val core = BluefinRuntime.core(context)
        assertNull(core.account); assertFalse(core.cleanupPending)
        val links = core.deviceLinks.refresh()
        assertFalse(links.pending); assertTrue(links.peers.isEmpty())
        val before = FreeLibraryPreferences.read(context)
        assertTrue(before.masterEnabled); assertEquals("unselected", before.country)
        assertTrue(before.enabled("gutenberg")); assertTrue(before.customSources.isEmpty() && before.removedItems.isEmpty())
        val stores = FreeLibraryPreferences.stores(context)
        val sourcePresent = stores[0].contains("source.gutenberg")
        val sourceBefore = stores[0].getBoolean("source.gutenberg", false)
        val revisionPresent = stores[0].contains("revision")
        val revisionBefore = stores[0].getLong("revision", 0)
        val countryPresent = stores[1].contains("country")
        val countryBefore = stores[1].getString("country", null)
        val results = JSONArray()
        val report = JSONObject().put("schema", 1).put("passed", false).put("sourceCommit", commit)
            .put("nativeCoreSha256", nativeHash).put("temporaryFixtureCountry", "US").put("books", results)
        var activity: MainActivity? = null
        var failure: Throwable? = null
        try {
            FreeLibraryPreferences.country(context, "US")
            activity = instrumentation.startActivitySync(Intent(context, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)) as MainActivity
            val initialAccess = FreeLibraryPreferences.read(context)
            val initialPage = core.freeLibraryBrowse("gutenberg", initialAccess, current = { FreeLibraryPreferences.read(context) == initialAccess })
            assertTrue(initialPage.items.size in 3..32)
            assertNotNull("The real source must expose its full-catalog continuation.", initialPage.nextCursor)
            val books = listOf(
                "ebook-11" to "Alice's Adventures in Wonderland",
                "ebook-1342" to "Pride and Prejudice",
                "ebook-84" to "Frankenstein"
            )
            for ((selectedId, query) in books) {
                FreeLibraryPreferences.source(context, "gutenberg", true)
                val access = FreeLibraryPreferences.read(context)
                val page = core.freeLibraryBrowse("gutenberg", access, query = query,
                    current = { FreeLibraryPreferences.read(context) == access })
                val item = page.items.single { it.id == selectedId }
                val record = completeText(core, item, access)
                val started = System.nanoTime()
                instrumentation.runOnMainSync {
                    checkNotNull(activity).setContent {
                        MaterialTheme(colorScheme = bluefinColorScheme()) {
                            key(item.key, access.revision) {
                                var opened by remember { mutableStateOf(true) }
                                if (opened) FreeLibraryBookReader(core, item, access) { opened = false }
                                else Text("Reviewed book reader closed")
                            }
                        }
                    }
                }
                eventually("The actual whole-book reader must render its matching upstream start marker.", 30) {
                    nodes().any { it.text?.toString()?.contains("START OF THE PROJECT GUTENBERG EBOOK") == true }
                }
                record.put("readerVisibleMilliseconds", TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - started))
                val scroller = nodes().firstOrNull { it.isVisibleToUser && it.isScrollable }
                assertNotNull("The whole book needs a real scrollable native reading area.", scroller)
                assertTrue(scroller!!.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD))
                delay(200)
                evidence(selectedId + "-reading", JSONObject(record.toString()).put("nativeScrollAccepted", true))
                FreeLibraryPreferences.source(context, "gutenberg", false)
                eventually("Turning the source off must dismiss the owned native reader.") {
                    nodes().any { it.text?.toString() == "Reviewed book reader closed" }
                }
                assertNull(core.account)
                record.put("sourceOffClosedReader", true)
                results.put(record)
            }
        } catch (error: Throwable) {
            failure = error
            report.put("failureType", error.javaClass.simpleName).put("failure", error.message?.take(2048))
            runCatching { evidence("failure", JSONObject(report.toString())) }
            throw error
        } finally {
            var cleanupFailure: Throwable? = null
            try {
                instrumentation.runOnMainSync { activity?.finish() }
                assertTrue(stores[0].edit().apply {
                    if (sourcePresent) putBoolean("source.gutenberg", sourceBefore) else remove("source.gutenberg")
                    if (revisionPresent) putLong("revision", revisionBefore) else remove("revision")
                }.commit())
                assertTrue(stores[1].edit().apply {
                    if (countryPresent) putString("country", countryBefore) else remove("country")
                }.commit())
                assertEquals(before, FreeLibraryPreferences.read(context)); assertNull(core.account)
            } catch (cleanup: Throwable) {
                cleanupFailure = cleanup
                report.put("cleanupFailure", cleanup.javaClass.simpleName)
            }
            report.put("passed", failure == null && cleanupFailure == null).put("settingsRestored", cleanupFailure == null)
            evidence("result", report)
            if (cleanupFailure != null) {
                if (failure == null) throw cleanupFailure else failure!!.addSuppressed(cleanupFailure)
            }
        }
    }
}
