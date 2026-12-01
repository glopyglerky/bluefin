package org.bluefin.android

import android.content.ComponentName
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Rect
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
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
import java.util.concurrent.TimeUnit

/** Real MainActivity, native Media3 and injected touch input; only packaged synthetic audio. */
@RunWith(AndroidJUnit4::class)
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class NativeMusicCollapseTest {
    private val instrumentation get() = InstrumentationRegistry.getInstrumentation()
    private val context get() = instrumentation.targetContext
    private fun node(label: String): AccessibilityNodeInfo? {
        var visited = 0
        fun walk(value: AccessibilityNodeInfo?, depth: Int): AccessibilityNodeInfo? {
            if (value == null || depth > 40 || ++visited > 2000) return null
            if (value.isVisibleToUser && (value.contentDescription?.toString() == label || value.text?.toString() == label)) return value
            for (index in 0 until value.childCount) walk(value.getChild(index), depth + 1)?.let { return it }
            return null
        }
        return walk(instrumentation.uiAutomation.rootInActiveWindow, 0)
    }
    private fun click(label: String): Boolean {
        var value = node(label)
        var depth = 0
        while (value != null && !value.isClickable && depth++ < 8) value = value.parent
        return value?.takeIf { it.isEnabled }?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true
    }
    private fun bounds(label: String): Rect {
        val result = Rect()
        requireNotNull(node(label)) { "Missing actual UI node: " + label }.getBoundsInScreen(result)
        check(result.width() > 0 && result.height() > 0)
        return result
    }
    private suspend fun eventually(message: String, seconds: Long = 15, condition: () -> Boolean) {
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(seconds)
        while (System.nanoTime() < end) {
            if (condition()) return
            delay(100)
        }
        fail(message)
    }
    private fun drag(startX: Float, startY: Float, endX: Float, endY: Float, duration: Long = 350) {
        val down = SystemClock.uptimeMillis()
        fun send(action: Int, x: Float, y: Float) {
            val event = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, x, y, 0)
            event.source = InputDevice.SOURCE_TOUCHSCREEN
            try { assertTrue("The owned device must accept actual touch input.", instrumentation.uiAutomation.injectInputEvent(event, true)) }
            finally { event.recycle() }
        }
        send(MotionEvent.ACTION_DOWN, startX, startY)
        for (step in 1..12) {
            Thread.sleep(duration / 12)
            val t = step / 12f
            send(MotionEvent.ACTION_MOVE, startX + (endX-startX)*t, startY + (endY-startY)*t)
        }
        send(MotionEvent.ACTION_UP, endX, endY)
        instrumentation.waitForIdleSync()
    }
    private fun swipeDown() {
        val area = bounds("Expanded Now Playing")
        drag(area.centerX().toFloat(), area.top + area.height()*.22f,
            area.centerX().toFloat()+2f, area.top + area.height()*.65f)
    }
    private fun evidence(name: String, report: JSONObject) {
        val output = File(context.getExternalFilesDir(null), "music-collapse-acceptance").apply { mkdirs() }
        val rows = JSONArray()
        for (label in listOf("Expanded Now Playing", "Bottom music mini-player", "Collapse Now Playing",
            "Open Now Playing", "Music position", "Music volume", "Pause music", "Play music")) {
            node(label)?.let {
                val rect = Rect();it.getBoundsInScreen(rect)
                rows.put(JSONObject().put("label",label).put("bounds",rect.toShortString())
                    .put("enabled",it.isEnabled).put("clickable",it.isClickable))
            }
        }
        report.put("nodes",rows).put("capturedAt",java.time.Instant.now().toString())
        File(output,name+".json").writeText(report.toString(2))
        instrumentation.uiAutomation.takeScreenshot()?.let { bitmap ->
            File(output,name+".png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG,100,it) }
            bitmap.recycle()
        }
    }

    @Test fun downwardSwipeAndArrowRetainServiceQueueSeekAndVolume(): Unit = runBlocking {
        val arguments = InstrumentationRegistry.getArguments()
        assumeTrue(arguments.getString("bluefinDisposableDevice") == "true")
        assumeTrue(arguments.getString("bluefinMusicGestureFixture") == "true")
        val source = arguments.getString("bluefinSourceCommit","").orEmpty()
        val native = arguments.getString("bluefinNativeCoreSha256","").orEmpty()
        assertTrue(source.matches(Regex("[a-f0-9]{40}")));assertTrue(native.matches(Regex("[a-f0-9]{64}")))
        val core = BluefinRuntime.core(context)
        assertNull(core.account);assertFalse(core.cleanupPending);assertTrue(NativeCore.available)
        val access = FreeLibraryPreferences.read(context)
        val report = JSONObject().put("schema",1).put("sourceCommit",source).put("nativeCoreSha256",native)
            .put("syntheticAudio",true).put("actualTouchInjection",true).put("passed",false)
        var activity: MainActivity? = null
        var controller: MediaController? = null
        var future: com.google.common.util.concurrent.ListenableFuture<MediaController>? = null
        try {
            assertNull("The owned test installation must not have an active music owner.", MusicService.current())
            activity = instrumentation.startActivitySync(Intent(context,MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)) as MainActivity
            instrumentation.runOnMainSync {
                future = MediaController.Builder(context,SessionToken(context,ComponentName(context,MusicService::class.java))).buildAsync()
            }
            controller = requireNotNull(future).get(15,TimeUnit.SECONDS)
            val player = requireNotNull(controller)
            val tone = Demo.items.single { it.audio }
            instrumentation.runOnMainSync {
                MusicService.start(context,List(100) { tone.copy(name="Gesture fixture "+(it+1)) },false,null)
            }
            var original: MusicService? = null
            eventually("The real synthetic Media3 queue must start.") {
                var ready = false
                instrumentation.runOnMainSync { original=MusicService.current();ready=player.isPlaying&&player.currentPosition>250 }
                ready
            }
            eventually("The actual app must expose its bottom music mini-player.") { node("Bottom music mini-player") != null }
            val mini = bounds("Bottom music mini-player")
            val screen = Rect();instrumentation.uiAutomation.rootInActiveWindow.getBoundsInScreen(screen)
            assertTrue("The mini-player must sit at the bottom, above native navigation.", mini.centerY()>screen.top+screen.height()*.6f)
            eventually("The mini-player must reopen the existing service.") { click("Open Now Playing") }
            eventually("The production expanded player must be visible.") { node("Expanded Now Playing") != null }
            eventually("Pause must remain a real player command.") { click("Pause music") }
            eventually("The actual native player must pause.") {
                var paused=false;instrumentation.runOnMainSync { paused=!player.isPlaying };paused
            }
            val seek = bounds("Music position")
            drag(seek.left+seek.width()*.2f,seek.exactCenterY(),seek.left+seek.width()*.65f,seek.exactCenterY()+1f)
            assertNotNull("Horizontal seek must not dismiss the player.",node("Expanded Now Playing"))
            var seeked = 0L
            eventually("A horizontal seek must update the real Media3 position.") {
                instrumentation.runOnMainSync { seeked=player.currentPosition };seeked>1000
            }
            val volume = bounds("Music volume")
            drag(volume.left+volume.width()*.9f,volume.exactCenterY(),volume.left+volume.width()*.35f,volume.exactCenterY()+1f)
            assertNotNull("Horizontal volume adjustment must not dismiss the player.",node("Expanded Now Playing"))
            eventually("Volume must change on the real native player.") {
                var changed=false;instrumentation.runOnMainSync { changed=player.volume<.6f&&player.volume>.15f };changed
            }
            evidence("expanded-controls",JSONObject(report.toString()).put("seekPosition",seeked))
            swipeDown()
            eventually("A downward drag anywhere on expanded content must collapse to the mini-player.") {
                node("Expanded Now Playing")==null&&node("Bottom music mini-player")!=null
            }
            instrumentation.runOnMainSync {
                assertSame(original,MusicService.current());assertFalse(player.isPlaying)
                assertTrue("Collapse must preserve the paused position.",kotlin.math.abs(player.currentPosition-seeked)<300)
            }
            evidence("swipe-collapsed",JSONObject(report.toString()))
            eventually("Reopening must preserve the exact existing music service.") { click("Open Now Playing") }
            eventually("Reopened expanded controls must be visible.") { node("Collapse Now Playing")!=null }
            instrumentation.runOnMainSync {
                assertSame(original,MusicService.current())
                assertTrue(kotlin.math.abs(player.currentPosition-seeked)<300)
            }
            eventually("The arrow uses the same presentation collapse.") { click("Collapse Now Playing") }
            eventually("The arrow must return to the same bottom mini-player.") { node("Bottom music mini-player")!=null&&node("Expanded Now Playing")==null }
            eventually("The mini-player must still reopen after arrow collapse.") { click("Open Now Playing") }
            eventually("The expanded player must return for an audible swipe.") { node("Expanded Now Playing")!=null }
            instrumentation.runOnMainSync { player.seekTo(250);player.play() }
            eventually("Actual playback must resume before the audible swipe.") {
                var playing=false;instrumentation.runOnMainSync { playing=player.isPlaying };playing
            }
            swipeDown()
            eventually("Audible playback must continue behind the collapsed mini-player.") {
                var advanced=false;instrumentation.runOnMainSync { advanced=player.isPlaying&&player.currentPosition>500&&MusicService.current()===original }
                advanced&&node("Bottom music mini-player")!=null&&node("Expanded Now Playing")==null
            }
            assertEquals(access,FreeLibraryPreferences.read(context));assertNull(core.account)
            report.put("passed",true).put("arrowAndSwipeEquivalent",true).put("queueRetained",true)
            evidence("passed",report)
        } catch (failure: Throwable) {
            evidence("failed",report.put("failure",failure.javaClass.simpleName+": "+failure.message.orEmpty().take(1024)))
            throw failure
        } finally {
            withContext(Dispatchers.Main) { MusicService.stopAndJoin();future?.let(MediaController::releaseFuture);activity?.finish() }
        }
    }
}
