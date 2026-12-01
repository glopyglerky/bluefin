package org.bluefin.android

import android.content.Intent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.TimeUnit

/** Exercises the shipped activity and navigation; no test-only account or view replacement. */
@RunWith(AndroidJUnit4::class)
class NativeConnectEntryTest {
    private val instrumentation get() = InstrumentationRegistry.getInstrumentation()
    private val context get() = instrumentation.targetContext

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

    private fun eventually(message: String, action: () -> Boolean) {
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(15)
        while (System.nanoTime() < deadline) {
            if (action()) return
            Thread.sleep(100)
        }
        fail(message)
    }

    private fun click(label: String, scroll: Int = AccessibilityNodeInfo.ACTION_SCROLL_FORWARD) {
        eventually("The actual app must expose the $label action") {
            var node = nodes().firstOrNull { it.isVisibleToUser && it.text?.toString() == label }
            var depth = 0
            while (node != null && depth++ < 8) {
                if (node.isClickable && node.performAction(AccessibilityNodeInfo.ACTION_CLICK)) return@eventually true
                node = node.parent
            }
            nodes().firstOrNull { it.isVisibleToUser && it.isScrollable }?.performAction(scroll)
            false
        }
    }

    @Test fun primaryConnectOpensNativeInvitationEntryAndReturnsToPublicBrowsing() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("bluefinDisposableDevice") == "true")
        assertFalse("This entry regression must use the shipped strict policy", CoreRequestEnvironment.loopbackFixture)
        val core = BluefinRuntime.core(context)
        assertTrue("The qualified app must include its actual native core", NativeCore.available)
        assertNull(core.account)
        assertFalse(core.cleanupPending)
        assertFalse(core.legacyAccountRetained)
        context.startActivity(Intent(context, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
        click("Connect")
        click("Connect a library account")
        eventually("The library entry must show the native invitation form") {
            nodes().any { it.text?.toString() == "Connect with a Bluefin invitation" }
        }
        val entryNodes = nodes()
        val text = entryNodes.flatMap { node ->
            listOfNotNull(node.text?.toString(), node.hintText?.toString(), node.contentDescription?.toString())
        }
        assertTrue(text.any { it.contains("Connection code or Bluefin link") })
        assertTrue(entryNodes.any { it.isVisibleToUser && it.isEditable })
        for (legacy in listOf("Use a server address", "HTTPS server URL", "Quick Connect",
            "Use standard HTTPS", "Sign in with password", "Open passkey page")) {
            assertFalse("Legacy connection action must not remain in the shipped entry: $legacy", text.any { it.contains(legacy) })
        }
        click("Done", AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD)
        eventually("Closing Connect must leave public browsing reachable without an account") {
            nodes().any { it.contentDescription?.toString() in setOf(
                "Portrait phone navigation", "Landscape television navigation") } &&
                nodes().any { it.text?.toString() == "Home" }
        }
        assertNull(core.account)
        assertFalse(core.cleanupPending)
    }
}
