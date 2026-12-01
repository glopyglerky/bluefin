package org.bluefin.android

import android.content.Intent
import android.graphics.Bitmap
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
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
import java.util.concurrent.TimeUnit

/** Actual shared Rust eligibility plus OS WebView playback on the explicitly owned disposable device.
 * A missing operator configuration or provider refusal leaves a failed receipt, never a success substitute.
 */
@RunWith(AndroidJUnit4::class)
class NativeYouTubeTest {
    private val instrumentation get() = InstrumentationRegistry.getInstrumentation()
    private val context get() = instrumentation.targetContext
    private fun find(predicate: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo? {
        var visited = 0
        fun walk(node: AccessibilityNodeInfo?, depth: Int): AccessibilityNodeInfo? {
            if (node == null || depth > 40 || ++visited > 1500) return null
            if (predicate(node)) return node
            for (index in 0 until node.childCount) walk(node.getChild(index), depth + 1)?.let { return it }
            return null
        }
        return walk(instrumentation.uiAutomation.rootInActiveWindow, 0)
    }
    private fun click(label: String): Boolean {
        var node = find { it.text?.toString() == label || it.contentDescription?.toString() == label }
        var attempts = 0
        while (node != null && !node.isClickable && attempts++ < 8) node = node.parent
        return node?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true
    }
    private fun clickOrScroll(label: String): Boolean {
        if (click(label)) return true
        find { it.isScrollable }?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
        return false
    }
    private fun text(label: String): String? = find { it.contentDescription?.toString() == label }?.let { node ->
        node.text?.toString()?.takeIf { it.isNotBlank() } ?: (0 until node.childCount).mapNotNull {
            node.getChild(it)?.text?.toString()
        }.joinToString(" ").takeIf { it.isNotBlank() }
    }
    private fun eventually(message: String, seconds: Long = 30, condition: () -> Boolean) {
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(seconds)
        while (System.nanoTime() < end) {
            if (condition()) return
            Thread.sleep(100)
        }
        fail(message)
    }
    private fun evidence(name: String, report: JSONObject) {
        val root = File(context.getExternalFilesDir(null), "youtube-acceptance").apply { mkdirs() }
        val nodes = JSONArray()
        find {
            if (nodes.length() < 400 && (!it.text.isNullOrBlank() || !it.contentDescription.isNullOrBlank())) {
                nodes.put(JSONObject().put("text", it.text?.toString()?.take(1024) ?: "")
                    .put("label", it.contentDescription?.toString()?.take(1024) ?: "").put("clickable", it.isClickable))
            }
            false
        }
        report.put("nodes", nodes).put("capturedAt", java.time.Instant.now().toString())
        File(root, name + ".json").writeText(report.toString(2))
        instrumentation.uiAutomation.takeScreenshot()?.let { bitmap ->
            File(root, name + ".png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
            bitmap.recycle()
        }
    }

    @Test fun publicEligibilityAndOfficialPlayerShowActualProgressThenStop(): Unit = runBlocking {
        val args = InstrumentationRegistry.getArguments()
        assumeTrue(args.getString("bluefinDisposableDevice") == "true")
        assumeTrue(args.getString("bluefinYouTubeFixture") == "true")
        val commit = args.getString("bluefinSourceCommit", "").orEmpty()
        val nativeHash = args.getString("bluefinNativeCoreSha256", "").orEmpty()
        assertTrue(commit.matches(Regex("[0-9a-f]{40}"))); assertTrue(nativeHash.matches(Regex("[0-9a-f]{64}")))
        assertTrue(NativeCore.available)
        val core = BluefinRuntime.core(context)
        assertNull(core.account); assertFalse(core.cleanupPending)
        val access = FreeLibraryPreferences.read(context)
        assertTrue("Use the disposable default public source configuration.", access.masterEnabled)
        val input = args.getString("bluefinYouTubeInput") ?: "https://www.youtube.com/watch?v=M7lc1UVf-VE"
        val selected = core.youtubePublicSelection(input)
        val report = JSONObject().put("schema", 1).put("passed", false).put("sourceCommit", commit)
            .put("nativeCoreSha256", nativeHash).put("selectionKind", selected.kind).put("selectionId", selected.id)
            .put("configuredPublicOrigin", youtubePublicOrigin(context.getString(R.string.bluefin_public_catalog_origin)) != null)
            .put("connectedAccount", false).put("realProviderRequired", true)
        var activity: MainActivity? = null
        val started = System.nanoTime()
        try {
            val opened = instrumentation.startActivitySync(Intent(context, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)) as MainActivity
            activity = opened
            instrumentation.runOnMainSync {
                opened.setContent {
                    MaterialTheme(colorScheme = bluefinColorScheme()) {
                        YouTubeSourceScreen(core, input, done = {
                            opened.setContent { MaterialTheme(colorScheme = bluefinColorScheme()) { Text("YouTube player closed") } }
                        })
                    }
                }
            }
            eventually("The actual YouTube source screen must expose its explicit agreement action.") {
                clickOrScroll("Agree and continue with YouTube")
            }
            eventually("A live eligibility result and official player must resolve, or show an explicit failure.", 45) {
                text("YouTube playback status") != null || text("YouTube eligibility status") != null
            }
            val eligibilityFailure = text("YouTube eligibility status")
            report.put("eligibilityFailure", eligibilityFailure ?: JSONObject.NULL)
            if (eligibilityFailure != null) {
                evidence("provider-unavailable", report)
                fail("Actual YouTube eligibility did not resolve: " + eligibilityFailure)
            }
            eventually("The actual official player must report Ready to play; error UI is not playback.", 25) {
                text("YouTube playback status") == "Ready to play"
            }
            report.put("playerReadyMilliseconds", TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - started))
            evidence("ready", JSONObject(report.toString()))
            eventually("The real player must accept an explicit Play action.") { clickOrScroll("Play on YouTube") }
            eventually("The real YouTube player must report playing with advancing position.", 40) {
                val state = text("YouTube playback status")
                val value = text("YouTube playback position").orEmpty().substringBefore(" / ")
                val parts = value.split(':')
                val seconds = if (parts.size == 2) (parts[0].toLongOrNull() ?: 0) * 60 + (parts[1].toLongOrNull() ?: 0) else 0
                state == "Playing on YouTube" && seconds >= selected.startSeconds.toLong() + 2
            }
            report.put("observedPosition", text("YouTube playback position")).put("providerState", text("YouTube playback status"))
            evidence("playing", JSONObject(report.toString()))
            eventually("The owned player must expose Close.") { clickOrScroll("Close player") }
            eventually("Closing the production player must remove its WebView.") {
                find { it.contentDescription?.toString() == "Official YouTube embedded player" } == null
            }
            instrumentation.runOnMainSync { assertFalse("The stopped player must release its foreground lease.", foregroundVideoReaders.isActive) }
            assertNull(core.account)
            assertEquals(access, FreeLibraryPreferences.read(context))
            report.put("passed", true).put("closedAndLeaseReleased", true)
        } finally {
            evidence("result", report)
            instrumentation.runOnMainSync { activity?.finish() }
        }
    }
    @Test fun sharedChannelCatalogRejectsPrivateAuthorityBeforeNetwork() {
        assertTrue(NativeCore.available)
        fun invoke(operation: String, fields: JSONObject): JSONObject = JSONObject(NativeCore.invoke(
            JSONObject(fields.toString()).put("operation",operation).put("clientPlatform","android").toString()))
        val source=invoke("youtubePublicSourcePrepare",JSONObject().put("input","https://www.youtube.com/@YouTube/videos"))
        assertTrue(source.toString(),source.getBoolean("ok"))
        assertEquals("https://www.youtube.com/@YouTube",source.getJSONObject("value").getString("watchUrl"))
        for (extra in listOf(JSONObject().put("token","synthetic"),JSONObject().put("cursor","provider-secret-token"))) {
            val fields=JSONObject().put("input","@YouTube").put("publicOrigin","https://example.invalid")
            extra.keys().forEach { fields.put(it,extra.get(it)) }
            assertFalse(invoke("youtubePublicBrowse",fields).getBoolean("ok"))
        }
    }

    @Test fun publicChannelCatalogAndSelectedVideoShowActualProviderPlayback(): Unit = runBlocking {
        val arguments=InstrumentationRegistry.getArguments()
        assumeTrue(arguments.getString("bluefinDisposableDevice")=="true")
        assumeTrue(arguments.getString("bluefinYouTubeCatalogFixture")=="true")
        val commit=arguments.getString("bluefinSourceCommit","").orEmpty()
        val native=arguments.getString("bluefinNativeCoreSha256","").orEmpty()
        assertTrue(commit.matches(Regex("[a-f0-9]{40}")));assertTrue(native.matches(Regex("[a-f0-9]{64}")))
        val core=BluefinRuntime.core(context)
        assertTrue(NativeCore.available);assertNull(core.account);assertFalse(core.cleanupPending)
        val access=FreeLibraryPreferences.read(context);assertTrue(access.masterEnabled)
        val input=arguments.getString("bluefinYouTubeSource") ?: "https://www.youtube.com/@YouTube"
        val report=JSONObject().put("schema",1).put("passed",false).put("sourceCommit",commit)
            .put("nativeCoreSha256",native).put("realCatalogRequired",true).put("realProviderPlaybackRequired",true)
        var activity: MainActivity?=null
        try {
            val source=core.youtubePublicSource(input)
            report.put("sourceKind",source.kind).put("sourceId",source.id)
            val opened=instrumentation.startActivitySync(Intent(context,MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)) as MainActivity
            activity=opened
            instrumentation.runOnMainSync {
                opened.setContent { MaterialTheme(colorScheme=bluefinColorScheme()) {
                    YouTubeSourceScreen(core,input,done={
                        opened.setContent { MaterialTheme(colorScheme=bluefinColorScheme()) { Text("YouTube source closed") } }
                    })
                } }
            }
            eventually("The real source screen must expose explicit agreement.") { clickOrScroll("Agree and continue with YouTube") }
            eventually("The real catalog must return checked rows or its provider failure.",45) {
                text("YouTube catalog status").orEmpty().startsWith("Showing videos") ||
                    find { it.contentDescription?.toString()?.startsWith("YouTube catalog video ")==true }!=null ||
                    text("YouTube eligibility status")!=null
            }
            val failure=text("YouTube eligibility status")
            if (failure!=null) {
                evidence("catalog-provider-unavailable",JSONObject(report.toString()).put("providerFailure",failure))
                fail("Actual YouTube catalog did not resolve: "+failure)
            }
            val first=core.youtubePublicCatalog(source)
            assertEquals("ready",first.availability);assertTrue(first.items.isNotEmpty());assertTrue(first.items.size<=20)
            val row=first.items.firstOrNull { it.eligibility.availability=="ready" }
            assertNotNull("The reviewed source must supply at least one officially eligible public video.",row)
            val selected=requireNotNull(row)
            report.put("firstPageItems",first.items.size).put("selectedVideo",selected.selection.id)
                .put("providerOrder",JSONArray(first.items.map { it.selection.id }))
            evidence("catalog-loaded",JSONObject(report.toString()))
            eventually("A checked provider row must offer its own explicit video action.") {
                clickOrScroll("Check YouTube video "+selected.selection.id)
            }
            eventually("Selected video must recheck official eligibility and expose the OS player.",40) {
                text("YouTube playback status")!=null || text("YouTube eligibility status")!=null
            }
            assertNull("A catalog row must not bypass a failed fresh eligibility check.",text("YouTube eligibility status"))
            eventually("The official player must become ready for this checked video.",25) { text("YouTube playback status")=="Ready to play" }
            eventually("Catalog selection still requires explicit Play.") { clickOrScroll("Play on YouTube") }
            eventually("Catalog-selected media must actually advance inside the official player.",40) {
                val value=text("YouTube playback position").orEmpty().substringBefore(" / ").split(':')
                val seconds=if (value.size==2) (value[0].toLongOrNull() ?: 0)*60+(value[1].toLongOrNull() ?: 0) else 0
                text("YouTube playback status")=="Playing on YouTube" && seconds>=2
            }
            evidence("catalog-playing",JSONObject(report.toString()).put("position",text("YouTube playback position")))
            eventually("The official player must close back to its source.") { clickOrScroll("Close player") }
            eventually("Closing a catalog video must restore the source list.") {
                (text("YouTube catalog status")!=null ||
                    find { it.contentDescription?.toString()?.startsWith("YouTube catalog video ")==true }!=null) &&
                    find { it.contentDescription?.toString()=="Official YouTube embedded player" }==null
            }
            if (first.nextCursor!=null) {
                val next=core.youtubePublicCatalog(source,first.nextCursor)
                assertEquals(source,next.source);assertEquals("ready",next.availability);assertTrue(next.items.size<=20)
                report.put("nextPageItems",next.items.size)
                eventually("Scrolling the real source list must load its next provider page.",40) {
                    val laterRow=find {
                        val number=it.contentDescription?.toString()?.removePrefix("YouTube catalog video ")?.toIntOrNull()
                        number!=null && number>first.items.size
                    }
                    if (laterRow!=null) true else {
                        find { it.isScrollable }?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
                        false
                    }
                }
            }
            instrumentation.runOnMainSync { assertFalse(foregroundVideoReaders.isActive) }
            assertNull(core.account);assertEquals(access,FreeLibraryPreferences.read(context))
            report.put("passed",true).put("closedAndLeaseReleased",true)
        } finally {
            evidence("catalog-result",report)
            instrumentation.runOnMainSync { activity?.finish() }
        }
    }

}
