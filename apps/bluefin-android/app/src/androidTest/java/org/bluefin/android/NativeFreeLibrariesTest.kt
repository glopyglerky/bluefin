package org.bluefin.android

import android.content.ComponentName
import android.content.Intent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.media3.common.Player
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.TimeUnit

/** Runs only through the owner's admitted APK/device route. Network playback is a separate explicit opt-in. */
@RunWith(AndroidJUnit4::class)
class NativeFreeLibrariesTest {
    private val instrumentation get() = InstrumentationRegistry.getInstrumentation()
    private val context get() = instrumentation.targetContext

    private fun requireDisposable() {
        assumeTrue("Use a disposable empty installation for source-setting and playback qualification",
            InstrumentationRegistry.getArguments().getString("bluefinDisposableDevice") == "true")
        assertNull("This test never replaces an existing account", BluefinRuntime.core(context).account)
        assertFalse(BluefinRuntime.core(context).cleanupPending)
    }

    private fun eventually(message: String, seconds: Long = 15, check: () -> Boolean) {
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(seconds)
        while (System.nanoTime() < deadline) {
            if (check()) return
            Thread.sleep(100)
        }
        fail(message)
    }

    @Test fun packagedRegistryWorksBeforeLoginAndHonorsExplicitCountryAndOptOut() = runBlocking {
        requireDisposable()
        assertTrue("The qualified package must contain the new JNI implementation", NativeCore.available)
        val core = BluefinRuntime.core(context)
        val global = FreeLibraryAccess(true, emptySet(), "unselected")
        val sources = core.freeLibrarySources(global, current = { true })
        assertTrue(sources.map { it.id }.containsAll(setOf("blender", "incompetech", "dvids", "ccmixter", "librivox", "loc")))
        val movies = core.freeLibraryBrowse("blender", global, current = { true })
        assertTrue(movies.items.any { it.id == "sample-bunny" && "play" in it.permittedActions })
        assertTrue(movies.items.all { it.attribution.isNotBlank() && it.licenseName.isNotBlank() })
        assertFalse(global.permits("librivox"))
        val us = global.copy(country = "US")
        val books = core.freeLibraryBrowse("librivox", us, current = { true })
        val book = books.items.single { it.id == "book-253" }
        val chapters = core.freeLibraryAudioQueue(FreeLibraryPlayback(book, us), current = { true })
        assertEquals(37, chapters.size)
        val off = global.copy(masterEnabled = false)
        try { core.freeLibraryBrowse("blender", off, current = { true }); fail("An opted-out source must not be fetched") }
        catch (_: IllegalArgumentException) {}
        assertNull(core.account)
    }

    private fun findNode(predicate: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo? {
        val root = instrumentation.uiAutomation.rootInActiveWindow ?: return null
        fun visit(node: AccessibilityNodeInfo, depth: Int): AccessibilityNodeInfo? {
            if (depth > 40) return null
            if (predicate(node)) return node
            for (index in 0 until node.childCount) {
                node.getChild(index)?.let { visit(it, depth + 1)?.let { found -> return found } }
            }
            return null
        }
        return visit(root, 0)
    }

    private fun clickLabel(label: String) {
        eventually("The visible production UI must expose " + label) {
            var node = findNode { it.text?.toString() == label || it.contentDescription?.toString() == label }
            if (node == null) {
                findNode { it.isScrollable }?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
                false
            } else {
                var depth = 0
                while (node != null && !node.isClickable && depth++ < 8) node = node.parent
                node?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true
            }
        }
    }

    private fun freeSwitch(): AccessibilityNodeInfo? = findNode {
        it.isCheckable && it.contentDescription?.toString() == "Show free libraries"
    }

    @Test fun ordinaryPreloginSettingsPersistMasterOffAcrossActivityRecreation() {
        requireDisposable()
        assertTrue(NativeCore.available)
        assertTrue("Start from the default enabled settings on the disposable installation",
            FreeLibraryPreferences.read(context).masterEnabled)
        assertNull("Stop any previous test playback first", MusicService.current())
        context.startActivity(Intent(context, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
        clickLabel("Libraries & sources")
        eventually("The source manager must expose a labeled enabled master switch") { freeSwitch()?.isChecked == true }
        assertTrue(freeSwitch()!!.performAction(AccessibilityNodeInfo.ACTION_CLICK))
        eventually("Turning free libraries off must persist before an Activity restart") {
            freeSwitch()?.isChecked == false && !FreeLibraryPreferences.read(context).masterEnabled
        }
        instrumentation.runOnMainSync {
            ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(Stage.RESUMED)
                .filterIsInstance<MainActivity>().single().recreate()
        }
        eventually("The source manager must restore an explicit opt-out after recreation") { freeSwitch()?.isChecked == false }
        assertFalse(FreeLibraryPreferences.read(context).masterEnabled)
        assertTrue(freeSwitch()!!.performAction(AccessibilityNodeInfo.ACTION_CLICK))
        eventually("The master switch must restore the default enabled state") {
            freeSwitch()?.isChecked == true && FreeLibraryPreferences.read(context).masterEnabled
        }
        clickLabel("Done")
        eventually("Returning Home must show the populated playable collection") {
            findNode { it.text?.toString() == "Free libraries" } != null
        }
        assertNull(BluefinRuntime.core(context).account)
    }

    @Test fun realAudiobookPlaysChaptersAndStopsWhenItsPermissionIsRevoked() {
        requireDisposable()
        assumeTrue("Explicitly permit bounded public-source streaming on the disposable device",
            InstrumentationRegistry.getArguments().getString("bluefinFreeLibrariesNetwork") == "true")
        assertTrue(NativeCore.available)
        val previous = FreeLibraryPreferences.read(context)
        instrumentation.runOnMainSync { FreeLibraryPreferences.country(context, "US") }
        val access = FreeLibraryPreferences.read(context)
        val core = BluefinRuntime.core(context)
        val item = runBlocking { core.freeLibraryBrowse("librivox", access, current = { true })
            .items.single { it.id == "book-253" } }
        val selected = FreeLibraryPlayback(item, access)
        val chapters = runBlocking { core.freeLibraryAudioQueue(selected, current = { true }) }
        assertEquals(37, chapters.size)
        context.startActivity(Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        eventually("A resumed app is required for Android audio focus") {
            var resumed = false
            instrumentation.runOnMainSync {
                resumed = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(Stage.RESUMED)
                    .any { it is MainActivity }
            }
            resumed
        }
        lateinit var future: com.google.common.util.concurrent.ListenableFuture<MediaController>
        instrumentation.runOnMainSync {
            future = MediaController.Builder(context,
                SessionToken(context, ComponentName(context, MusicService::class.java))).buildAsync()
        }
        val controller = future.get(15, TimeUnit.SECONDS)
        try {
            instrumentation.runOnMainSync { MusicService.startFree(context, selected) }
            eventually("Actual Media3 playback must advance for the first upstream chapter", seconds = 45) {
                var playing = false
                instrumentation.runOnMainSync {
                    playing = controller.currentPosition > 500 && controller.isPlaying &&
                        controller.mediaMetadata.title.toString() == chapters[0].title
                }
                playing
            }
            instrumentation.runOnMainSync {
                assertFalse(controller.isCommandAvailable(Player.COMMAND_SET_MEDIA_ITEM))
                assertFalse(controller.isCommandAvailable(Player.COMMAND_CHANGE_MEDIA_ITEMS))
                assertTrue(controller.isCommandAvailable(Player.COMMAND_SEEK_TO_NEXT))
                controller.seekToNext()
            }
            eventually("Next must select the actual second audiobook chapter", seconds = 45) {
                var playing = false
                instrumentation.runOnMainSync {
                    playing = controller.mediaMetadata.title.toString() == chapters[1].title &&
                        controller.currentPosition > 250 && controller.isPlaying
                }
                playing
            }
            instrumentation.runOnMainSync { FreeLibraryPreferences.source(context, "librivox", false) }
            eventually("Revoking the source must stop the audible queue") {
                var stopped = false
                instrumentation.runOnMainSync { stopped = !controller.isPlaying &&
                    MusicService.freeStatus(selected.key)?.contains("disabled") == true }
                stopped
            }
            assertNull(BluefinRuntime.core(context).account)
        } finally {
            runBlocking(Dispatchers.Main) { MusicService.stopAndJoin() }
            instrumentation.runOnMainSync {
                FreeLibraryPreferences.source(context, "librivox", previous.enabled("librivox"))
                FreeLibraryPreferences.country(context, previous.country)
            }
            instrumentation.runOnMainSync { controller.release() }
        }
    }
}
