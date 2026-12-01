package org.bluefin.android

import android.content.Context
import android.content.ContextWrapper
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
import java.util.UUID

/** Actual JNI, protected Android storage, generated fin images and ephemeral local Iroh peers. */
@RunWith(AndroidJUnit4::class)
class NativeDeviceLinksTest {
    @Test fun realJniDeviceLinkPersistsBothPeersBeforeReleasingTheOneUseHost() = runBlocking {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val args = InstrumentationRegistry.getArguments()
        assumeTrue("Explicit disposable installation required", args.getString("bluefinDisposableDevice") == "true")
        assumeTrue("Explicit native peer fixture required", args.getString("bluefinDeviceLinkFixture") == "true")
        assertTrue("A source-bound package is required", args.getString("bluefinSourceCommit", "").matches(Regex("[0-9a-f]{40}")))
        assertTrue("A freshly bound native core is required", args.getString("bluefinNativeCoreSha256", "").matches(Regex("[0-9a-f]{64}")))
        val context = instrumentation.targetContext
        assertTrue(NativeCore.available)
        val app = BluefinRuntime.core(context)
        assertNull("This fixture must not use a signed-in installation", app.account)
        assertFalse("Finish existing account cleanup before this fixture", app.cleanupPending)
        val appState = app.deviceLinks.refresh()
        assertFalse("Do not disturb an active device link", appState.pending)
        assertTrue("A fresh disposable installation is required", appState.peers.isEmpty())

        val directory = File(context.noBackupFilesDir.canonicalFile, "device-link-fixture-" + UUID.randomUUID()).apply { mkdirs() }
        fun store(name: String): DeviceLinkLedger {
            val local = File(directory, name).apply { mkdirs() }
            val wrapped = object : ContextWrapper(context) {
                override fun getNoBackupFilesDir(): File = local
            }
            return DeviceLinkLedger(MeshVault.deviceLinks(wrapped))
        }
        fun raw(operation: String, fields: JSONObject): JSONObject {
            val input = deviceLinkRequestFields(operation, fields).put("operation", operation).put("clientPlatform", "android")
            // These generated fixture peers use actual local sockets, without registering public relays.
            if (deviceLinkUsesRelays(operation)) input.put("relayAllowlist", JSONArray())
            return decodeNativeReply(operation, JSONObject(NativeCore.invoke(input.toString())))
        }
        val hostStore = store("host"); val recipientStore = store("recipient")
        val host = DeviceLinkCoordinator(hostStore, NativeDeviceLinkPort(::raw), automaticObservation = false)
        val recipient = DeviceLinkCoordinator(recipientStore, NativeDeviceLinkPort(::raw), automaticObservation = false)
        var completed = false
        var failure: Throwable? = null
        try {
            val issued = checkNotNull(host.showCode().invitation)
            val request = hostStore.load().profile!!.outgoing!!.requestId
            assertEquals(32, request.length)
            for (dark in listOf(false, true)) {
                val bytes = host.qr(issued, dark)
                try {
                    val decoded = decodeNativeReply("meshInviteDecode", JSONObject(NativeCore.decodeMeshImage(bytes)))
                    assertEquals("bluefin/device-link/2", decoded.getString("service"))
                    assertTrue("Both approved QR appearances must decode to the same exact invitation", decoded.getString("code") == issued.code)
                } finally { bytes.fill(0) }
            }
            assertTrue("Appearance changes must retain the same issuance", hostStore.load().profile!!.outgoing!!.requestId == request)

            val pending = recipient.receive(issued.code)
            assertTrue(pending.pending)
            assertTrue("A provisional peer is not a completed link", pending.peers.isEmpty())
            assertEquals("confirming", recipientStore.load().profile!!.incoming!!.phase)

            val saved = host.refresh()
            assertNull("Consumed code returns to the logo", saved.invitation)
            assertEquals(1, saved.peers.size)
            assertTrue("Host waits for the recipient's durable receipt", saved.pending)

            val thirdSeed = raw("meshIdentityCreate", JSONObject()).getString("deviceSeed")
            val refused = runCatching { raw("meshDeviceLinkClaimPrepare", JSONObject().put("deviceSeed", thirdSeed)
                .put("requestId", UUID.randomUUID().toString().replace("-", "").lowercase()).put("code", issued.code)) }
            assertTrue("A second identity cannot claim the consumed invitation",
                refused.isFailure || refused.getOrNull()?.optString("state") == "unavailable")

            val confirmed = recipient.resume()
            assertEquals(1, confirmed.peers.size)
            assertFalse(confirmed.pending)
            val retired = host.refresh()
            assertFalse(retired.pending)
            assertEquals(1, retired.peers.size)
            assertNotEquals(retired.peers.single(), confirmed.peers.single())
            assertEquals(retired.peers, DeviceLinkLedger(MeshVault.deviceLinks(object : ContextWrapper(context) {
                override fun getNoBackupFilesDir(): File = File(directory, "host")
            })).load().profile!!.peers)

            // A fresh QR requires this separate explicit action after the old host is settled.
            val next = checkNotNull(host.showCode().invitation)
            assertTrue("A later explicit tap must create a different code", next.code != issued.code)
            assertFalse(host.closeCode().pending)
            File(context.filesDir, "native-device-link-acceptance.json").writeText(JSONObject()
                .put("schema", 1).put("passed", true).put("syntheticPeers", true)
                .put("sourceCommit", args.getString("bluefinSourceCommit", "unbound"))
                .put("nativeCoreSha256", args.getString("bluefinNativeCoreSha256", "unbound"))
                .put("bothQrAppearancesDecoded", true).put("competingPeerRefused", true)
                .put("durableReceiptBeforeRetirement", true).put("freshCodeRequiresExplicitAction", true).toString())
            completed = true
        } catch (error: Throwable) {
            failure = error
            throw error
        } finally {
            try {
                // Settle only the fixture's own receipt/host; never reset global state or another owner.
                runCatching { recipient.resume() }
                val final = host.closeCode()
                check(!final.pending) { "Fixture device-link retirement needs recovery; preserve its protected journal." }
                directory.deleteRecursively()
            } catch (cleanup: Throwable) {
                if (failure == null) throw cleanup
                failure.addSuppressed(cleanup)
            }
            if (!completed) File(context.filesDir, "native-device-link-acceptance.json").writeText(
                JSONObject().put("schema", 1).put("passed", false).put("syntheticPeers", true).toString())
        }
    }
}
