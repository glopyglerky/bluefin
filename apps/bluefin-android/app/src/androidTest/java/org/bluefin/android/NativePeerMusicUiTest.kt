package org.bluefin.android

import android.content.ContextWrapper
import android.content.Intent
import android.graphics.Bitmap
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inspector.WindowInspector
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.media3.ui.PlayerView
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.UUID
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.sin

/** Production share/review/player UI with generated local peers and real JNI ranges.
 * The fixture imports its own WAV through the production coordinator. System-picker
 * discovery and two separately installed devices remain separate runtime cases.
 */
@RunWith(AndroidJUnit4::class)
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class NativePeerMusicUiTest {
    private val instrumentation get() = InstrumentationRegistry.getInstrumentation()
    private val context get() = instrumentation.targetContext

    private fun find(root: AccessibilityNodeInfo? = instrumentation.uiAutomation.rootInActiveWindow,
        predicate: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo? {
        var visited = 0
        fun walk(node: AccessibilityNodeInfo?, depth: Int): AccessibilityNodeInfo? {
            if (node == null || depth > 40 || ++visited > 1800) return null
            if (predicate(node)) return node
            for (index in 0 until node.childCount) walk(node.getChild(index), depth + 1)?.let { return it }
            return null
        }
        return walk(root, 0)
    }

    private fun labelled(label: String) = find {
        it.isVisibleToUser && (it.text?.toString() == label || it.contentDescription?.toString() == label ||
            it.hintText?.toString() == label)
    }

    private fun click(label: String): Boolean {
        var node = labelled(label)
        var attempts = 0
        while (node != null && !node.isClickable && attempts++ < 8) node = node.parent
        return node?.takeIf { it.isEnabled }?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true
    }

    private fun clickOrScroll(label: String): Boolean {
        if (click(label)) return true
        find { it.isVisibleToUser && it.isScrollable }?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
        return false
    }

    private fun enter(label: String, value: String, television: Boolean): Boolean {
        var node = labelled(label)
        if (node == null) {
            find { it.isVisibleToUser && it.isScrollable }?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
            return false
        }
        var field: AccessibilityNodeInfo? = null
        var ancestors = 0
        while (node != null && field == null && ancestors++ < 4) {
            field = find(node) { it.isVisibleToUser && it.isEditable }
            if (field == null && television && node.isFocusable && node.performAction(AccessibilityNodeInfo.ACTION_FOCUS)) {
                instrumentation.sendKeyDownUpSync(KeyEvent.KEYCODE_DPAD_CENTER)
                return false
            }
            node = node.parent
        }
        return field?.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, Bundle().apply {
            putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, value)
        }) == true
    }

    private suspend fun eventually(message: String, seconds: Long = 30, condition: suspend () -> Boolean) {
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(seconds)
        while (System.nanoTime() < end) {
            if (condition()) return
            delay(100)
        }
        fail(message)
    }

    private fun evidence(name: String, report: JSONObject) {
        val root = File(context.getExternalFilesDir(null), "peer-music-ui-acceptance").apply { mkdirs() }
        val nodes = JSONArray()
        fun safe(value: CharSequence?): String {
            val text = value?.toString().orEmpty()
            return if (text.contains("BFM1-")) "[generated song code redacted]" else text.take(1024)
        }
        find {
            if (nodes.length() < 500 && (!it.text.isNullOrBlank() || !it.contentDescription.isNullOrBlank()))
                nodes.put(JSONObject().put("text", safe(it.text)).put("label", safe(it.contentDescription))
                    .put("enabled", it.isEnabled).put("clickable", it.isClickable))
            false
        }
        report.put("nodes", nodes).put("capturedAt", java.time.Instant.now().toString())
        File(root, name + ".json").writeText(report.toString(2))
        instrumentation.uiAutomation.takeScreenshot()?.let { bitmap ->
            File(root, name + ".png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
            bitmap.recycle()
        }
    }

    private fun playerView(root: View?): PlayerView? {
        if (root is PlayerView) return root
        if (root is ViewGroup) for (index in 0 until root.childCount) playerView(root.getChildAt(index))?.let { return it }
        return null
    }

    private fun ownedPlayerView(): PlayerView? = if (Build.VERSION.SDK_INT >= 29) {
        WindowInspector.getGlobalWindowViews().mapNotNull(::playerView).singleOrNull()
    } else null

    @Test fun explicitRecipientShareReviewPlayAndRevokeUseProductionScreens(): Unit = runBlocking {
        val args = InstrumentationRegistry.getArguments()
        assumeTrue(args.getString("bluefinDisposableDevice") == "true")
        assumeTrue(args.getString("bluefinPeerMusicFixture") == "true")
        val commit = args.getString("bluefinSourceCommit", "").orEmpty()
        val nativeHash = args.getString("bluefinNativeCoreSha256", "").orEmpty()
        assertTrue(commit.matches(Regex("[0-9a-f]{40}"))); assertTrue(nativeHash.matches(Regex("[0-9a-f]{64}")))
        val core = BluefinRuntime.core(context)
        assertTrue("This UI fixture needs the owned API 29+ test runtime.", Build.VERSION.SDK_INT >= 29)
        assertTrue(NativeCore.available); assertNull(core.account); assertFalse(core.cleanupPending)
        val appBefore = core.deviceLinks.refresh()
        assertFalse(appBefore.pending); assertTrue(appBefore.peers.isEmpty())
        assertNull(appBefore.music.sharing); assertNull(appBefore.music.reading)
        val accessBefore = FreeLibraryPreferences.read(context)
        val directory = File(context.noBackupFilesDir.canonicalFile, "peer-music-ui-fixture-" + UUID.randomUUID()).apply { check(mkdir()) }
        val library = File(directory, "library").apply { check(mkdir()) }
        val source = File(directory, "generated-ui-tone.wav")
        // Sixty seconds keeps the final seek outside Media3's ordinary initial buffer.
        val frames = 44_100 * 60
        val wave = ByteBuffer.allocate(44 + frames * 2).order(ByteOrder.LITTLE_ENDIAN).apply {
            put("RIFF".toByteArray()); putInt(36 + frames * 2); put("WAVEfmt ".toByteArray()); putInt(16)
            putShort(1.toShort()); putShort(1.toShort()); putInt(44_100); putInt(88_200); putShort(2.toShort()); putShort(16.toShort())
            put("data".toByteArray()); putInt(frames * 2)
            repeat(frames) { putShort((sin(it.toDouble() * 2.0 * Math.PI * 440.0 / 44_100.0) * 1024).toInt().toShort()) }
        }.array()
        source.outputStream().use { it.write(wave) }; wave.fill(0)
        val counts = mutableListOf<Int>()
        fun raw(operation: String, fields: JSONObject): JSONObject {
            val input = JSONObject(fields.toString()).put("operation", operation).put("clientPlatform", "android")
            return decodeNativeReply(operation, JSONObject(NativeCore.invoke(input.toString())))
        }
        fun song(ownedLibrary: File, operation: String, fields: JSONObject): JSONObject {
            val input = devicePeerMusicRequestFields(operation, fields)
            if (operation.startsWith("ownedLibrary") || operation == "peerMediaShare") input.put("libraryRoot", ownedLibrary.absolutePath)
            if (operation == "peerMediaShare" || operation == "peerMediaOpen") input.put("relayAllowlist", JSONArray())
            assertFalse(input.has("server")); assertFalse(input.has("token")); assertFalse(input.has("userId"))
            if (operation == "peerMediaRead") synchronized(counts) { counts += input.getInt("count") }
            return raw(operation, input)
        }
        val hostSeed = raw("meshIdentityCreate", JSONObject()).getString("deviceSeed")
        val recipientSeed = raw("meshIdentityCreate", JSONObject()).getString("deviceSeed")
        val hostPeer = DeviceLinkPeer.parse(raw("peerMediaRecipient", JSONObject().put("deviceSeed", hostSeed)))
        val recipientPeer = DeviceLinkPeer.parse(raw("peerMediaRecipient", JSONObject().put("deviceSeed", recipientSeed)))
        fun coordinator(name: String, seed: String, peer: DeviceLinkPeer): DeviceLinkCoordinator {
            val privateRoot = File(directory, name).apply { check(mkdir()) }
            val wrapped = object : ContextWrapper(context) { override fun getNoBackupFilesDir() = privateRoot }
            val ownedLibrary = if (name == "host") library else File(privateRoot, "library").apply { check(mkdir()) }
            val ledger = DeviceLinkLedger(MeshVault.deviceLinks(wrapped))
            ledger.save(ledger.load(), DeviceLinkProfile(seed, listOf(peer)))
            return DeviceLinkCoordinator(ledger, NativeDeviceLinkPort(::raw), automaticObservation = false,
                music = DevicePeerMusicResources(NativeDevicePeerMusicPort { operation, fields -> song(ownedLibrary, operation, fields) }, System::currentTimeMillis))
        }
        val host = coordinator("host", hostSeed, recipientPeer)
        val recipient = coordinator("recipient", recipientSeed, hostPeer)
        val report = JSONObject().put("schema", 1).put("passed", false).put("sourceCommit", commit)
            .put("nativeCoreSha256", nativeHash).put("syntheticPeers", true).put("realNativeTransport", true)
            .put("systemPickerCovered", false).put("separateInstallationsCovered", false)
        var activity: MainActivity? = null
        var failure: Throwable? = null
        var lastGrant: PeerMusicSharing? = null
        var reading: PeerMusicReader? = null
        var position = 0L
        val television = AtomicBoolean(false)
        fun show(panel: DeviceLinkCoordinator) {
            val currentActivity = checkNotNull(activity)
            val screenOccurrence = Any()
            instrumentation.runOnMainSync {
                currentActivity.setContent {
                    MaterialTheme(colorScheme = bluefinColorScheme()) {
                        Surface(Modifier.fillMaxSize()) {
                            BoxWithConstraints {
                                val tv = bluefinUsesTelevisionLayout(maxWidth.value, maxHeight.value)
                                SideEffect { television.set(tv) }
                                key(panel, screenOccurrence) {
                                    var view by remember { mutableStateOf<DeviceLinkView?>(null) }
                                    LaunchedEffect(panel) { view = panel.refresh() }
                                    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(20.dp),
                                        verticalArrangement = Arrangement.spacedBy(12.dp)) {
                                        DevicePeerMusicPanel(core, panel, view, tv, unavailable = false,
                                            changed = { view = panel.refresh() })
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        try {
            val imported = host.importAudio(source.absolutePath, "Generated UI acceptance tone")
            assertEquals(1, imported.items.size)
            assertTrue(recipient.importedAudio().items.isEmpty())
            activity = instrumentation.startActivitySync(Intent(context, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)) as MainActivity
            show(host)
            eventually("The sender must offer the exact linked recipient.") { clickOrScroll(recipientPeer.label) }
            eventually("The production sender must offer Share for its imported file.") { clickOrScroll("Share") }
            eventually("Sharing requires a separate explicit confirmation.") { labelled("Share this song?") != null }
            assertNull("Opening confirmation alone must not create a grant.", host.refresh().music.sharing)
            eventually("The production confirmation must accept Share song.") { click("Share song") }
            eventually("Explicit sharing must produce a real native grant.") { host.refresh().music.sharing != null }
            lastGrant = host.refresh().music.sharing
            evidence("shared", JSONObject(report.toString()).put("confirmedRecipientSelection", true))
            eventually("The sender must be able to revoke from its production UI.") { clickOrScroll("Stop sharing") }
            eventually("The production Stop sharing action must retire the grant.") { host.refresh().music.sharing == null }
            report.put("senderStopSharingUi", true)
            // Share a new occurrence after explicit revoke, then render the recipient's real review UI.
            show(host)
            eventually("Re-sharing still requires the exact recipient selection.") { clickOrScroll(recipientPeer.label) }
            eventually("Re-sharing requires opening confirmation again.") { clickOrScroll("Share") }
            eventually("Re-sharing requires a new explicit Share song action.") { click("Share song") }
            eventually("The second explicit share must produce a different grant.") {
                host.refresh().music.sharing?.offer?.grantId?.let { it != lastGrant?.offer?.grantId } == true
            }
            lastGrant = checkNotNull(host.refresh().music.sharing)
            val offer = lastGrant!!.offer
            show(recipient)
            eventually("The recipient must accept its generated shared-song code through the real input.") {
                enter("Shared song code", offer.code(), television.get())
            }
            instrumentation.runOnMainSync {
                val window = activity?.window
                (context.getSystemService(android.content.Context.INPUT_METHOD_SERVICE) as android.view.inputmethod.InputMethodManager)
                    .hideSoftInputFromWindow(window?.decorView?.windowToken, 0)
            }
            eventually("The recipient must explicitly review the selected code.") { clickOrScroll("Review shared song") }
            eventually("Review must expose explicit Play without opening a native reader.") { labelled("Play reviewed shared song") != null }
            assertNull(recipient.refresh().music.reading)
            evidence("reviewed", JSONObject(report.toString()).put("readerAbsentBeforeExplicitPlay", true))
            eventually("The recipient must explicitly start the reviewed song.") { clickOrScroll("Play reviewed shared song") }
            eventually("The actual production Media3 player must advance.", 45) {
                instrumentation.runOnMainSync { position = ownedPlayerView()?.player?.currentPosition ?: 0 }
                position >= 250 && labelled("Playing shared song") != null
            }
            reading = checkNotNull(recipient.refresh().music.reading)
            report.put("actualMedia3PositionMs", position).put("televisionLayout", television.get())
            evidence("playing", JSONObject(report.toString()))
            host.stopSharing(offer.grantId)
            val readsBeforeRevokedSeek = synchronized(counts) { counts.size }
            // This is an actual production-player seek, forcing a new native range after remote revocation.
            instrumentation.runOnMainSync { checkNotNull(ownedPlayerView()?.player).seekTo(59_000) }
            eventually("The revoked native range must close the production reader and foreground player.", 30) {
                var active = true
                instrumentation.runOnMainSync { active = foregroundVideoReaders.isActive }
                reading?.closed?.isCompleted == true && !active
            }
            assertFalse(checkNotNull(reading).isActive)
            assertTrue("Revocation must be observed through a new real native range.", synchronized(counts) { counts.size > readsBeforeRevokedSeek })
            report.put("revokedSeekClosedPlayer", true)
            evidence("revoked", JSONObject(report.toString()))
            eventually("The stopped production player must return through its visible Stop control.") { clickOrScroll("Stop shared song") }
            eventually("Closing the player must remove its native PlayerView.") {
                var absent = false
                instrumentation.runOnMainSync { absent = ownedPlayerView() == null }
                absent
            }
            assertEquals(1, host.importedAudio().items.size)
            assertTrue("Received audio must not be imported into the recipient library.", recipient.importedAudio().items.isEmpty())
            assertTrue(source.isFile)
            assertNull(core.account); assertEquals(accessBefore, FreeLibraryPreferences.read(context))
            assertTrue(synchronized(counts) { counts.isNotEmpty() && counts.all { it in 1..peerAudioRangeBytes } })
            report.put("boundedNativeRangeBytes", synchronized(counts) { counts.maxOrNull() ?: 0 })
                .put("originalSourcePreserved", true).put("recipientLibraryStillEmpty", true)
                .put("appDeviceLinksUnchanged", core.deviceLinks.refresh().peers == appBefore.peers)
        } catch (error: Throwable) {
            failure = error
            report.put("failureType", error.javaClass.simpleName).put("failure", error.message?.take(2048))
            runCatching { evidence("failure", JSONObject(report.toString())) }
            throw error
        } finally {
            var cleanupFailure: Throwable? = null
            try {
                instrumentation.runOnMainSync { activity?.finish() }
                (reading ?: recipient.refresh().music.reading)?.let { recipient.closeSong(it.handle) }
                host.refresh().music.sharing?.let { host.stopSharing(it.offer.grantId) }
                assertNull(host.refresh().music.sharing); assertNull(recipient.refresh().music.reading)
                val appAfter = core.deviceLinks.refresh()
                assertEquals(appBefore.peers, appAfter.peers); assertFalse(appAfter.pending)
                assertNull(core.account)
                check(directory.deleteRecursively())
            } catch (cleanup: Throwable) {
                cleanupFailure = cleanup
                report.put("cleanupFailure", cleanup.javaClass.simpleName)
            }
            report.put("passed", failure == null && cleanupFailure == null)
            evidence("result", report)
            if (cleanupFailure != null) {
                if (failure == null) throw cleanupFailure else failure!!.addSuppressed(cleanupFailure)
            }
        }
    }
}
