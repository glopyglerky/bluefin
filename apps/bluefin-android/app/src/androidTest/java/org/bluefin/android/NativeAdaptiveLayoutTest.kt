package org.bluefin.android

import android.app.UiAutomation
import android.content.Intent
import android.graphics.Bitmap
import android.view.accessibility.AccessibilityNodeInfo
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.concurrent.TimeUnit

/** Actual rotation and evidence capture, only on the explicitly owned disposable qualification device. */
@RunWith(AndroidJUnit4::class)
class NativeAdaptiveLayoutTest {
    private val instrumentation get() = InstrumentationRegistry.getInstrumentation()
    private val context get() = instrumentation.targetContext
    private fun eventually(message: String, predicate: () -> Boolean) {
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(15)
        while (System.nanoTime() < deadline) {
            if (predicate()) return
            Thread.sleep(100)
        }
        fail(message)
    }
    private fun activity(): MainActivity? {
        var value: MainActivity? = null
        instrumentation.runOnMainSync {
            value = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(Stage.RESUMED)
                .filterIsInstance<MainActivity>().singleOrNull()
        }
        return value
    }
    private fun nodes(): List<AccessibilityNodeInfo> {
        val result = mutableListOf<AccessibilityNodeInfo>()
        fun visit(node: AccessibilityNodeInfo, depth: Int) {
            if (depth > 40 || result.size >= 400) return
            result += node
            for (index in 0 until node.childCount) node.getChild(index)?.let { visit(it, depth + 1) }
        }
        instrumentation.uiAutomation.rootInActiveWindow?.let { visit(it, 0) }
        return result
    }
    private fun capture(name: String, elapsedMs: Long): JSONObject {
        val directory = File(context.getExternalFilesDir("qualification") ?: context.filesDir, "orientation").apply { mkdirs() }
        val screenshot = requireNotNull(instrumentation.uiAutomation.takeScreenshot())
        val png = File(directory, name + ".png")
        png.outputStream().use { screenshot.compress(Bitmap.CompressFormat.PNG, 100, it) }
        screenshot.recycle()
        val rows = JSONArray()
        nodes().forEach { node -> rows.put(JSONObject().put("text", node.text?.toString()?.take(512))
            .put("description", node.contentDescription?.toString()?.take(512)).put("clickable", node.isClickable)
            .put("scrollable", node.isScrollable)) }
        return JSONObject().put("name", name).put("screenshot", png.name).put("elapsedMs", elapsedMs)
            .put("nodes", rows).put("rating", JSONObject.NULL).put("reviewStatus", "awaiting-human-review")
    }
    @Test fun rotationChangesTheActualNavigationWithoutRecreatingItsOwner() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("bluefinDisposableDevice") == "true")
        assertNull(BluefinRuntime.core(context).account)
        assertFalse(BluefinRuntime.core(context).cleanupPending)
        context.startActivity(Intent(context, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
        eventually("The actual Bluefin activity must be resumed") { activity() != null }
        val owner = requireNotNull(activity())
        val evidence = JSONArray()
        try {
            for ((name, rotation) in listOf("rotation-0" to UiAutomation.ROTATION_FREEZE_0,
                "rotation-90" to UiAutomation.ROTATION_FREEZE_90,
                "rotation-return" to UiAutomation.ROTATION_FREEZE_0)) {
                val started = System.nanoTime()
                assertTrue(instrumentation.uiAutomation.setRotation(rotation))
                eventually("The live app must expose the orientation-specific navigation") {
                    val config = context.resources.configuration
                    val wide = bluefinUsesTelevisionLayout(config.screenWidthDp.toFloat(), config.screenHeightDp.toFloat())
                    val description = if (wide) "Landscape television navigation" else "Portrait phone navigation"
                    nodes().any { it.contentDescription?.toString() == description }
                }
                assertSame("Rotation must keep the selected view and playback owner", owner, activity())
                evidence.put(capture(name, TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - started)))
            }
        } finally {
            instrumentation.uiAutomation.setRotation(UiAutomation.ROTATION_UNFREEZE)
            val directory = File(context.getExternalFilesDir("qualification") ?: context.filesDir, "orientation").apply { mkdirs() }
            File(directory, "review.json").writeText(JSONObject().put("schema", 1).put("captures", evidence)
                .put("ratingsComplete", false).toString(2))
        }
    }
}
