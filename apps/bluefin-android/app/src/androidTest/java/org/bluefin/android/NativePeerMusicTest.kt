package org.bluefin.android

import android.content.ContextWrapper
import androidx.media3.common.MediaItem
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DataSpec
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
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.UUID
import java.util.concurrent.atomic.AtomicLong
import kotlin.math.sin

/** Actual JNI range transport and Media3 decoding, using only disposable generated local peers/audio. */
@RunWith(AndroidJUnit4::class)
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class NativePeerMusicTest {
    @Test fun selectedImportedSongPlaysThroughNativePeerRangesAndRevocationStopsNewReads() = runBlocking {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val args = InstrumentationRegistry.getArguments()
        assumeTrue(args.getString("bluefinDisposableDevice") == "true")
        assumeTrue(args.getString("bluefinPeerMusicFixture") == "true")
        val commit = args.getString("bluefinSourceCommit", "")
        val coreHash = args.getString("bluefinNativeCoreSha256", "")
        assertTrue(commit.matches(Regex("[0-9a-f]{40}"))); assertTrue(coreHash.matches(Regex("[0-9a-f]{64}")))
        val context = instrumentation.targetContext
        val app = BluefinRuntime.core(context)
        assertTrue(NativeCore.available); assertNull(app.account); assertFalse(app.cleanupPending)
        val current = app.deviceLinks.refresh()
        assertFalse(current.pending); assertTrue(current.peers.isEmpty())
        assertNull(current.music.sharing); assertNull(current.music.reading)
        val directory = File(context.noBackupFilesDir.canonicalFile, "peer-music-fixture-" + UUID.randomUUID()).apply { check(mkdir()) }
        val library = File(directory, "library").apply { check(mkdir()) }
        val source = File(directory, "generated-tone.wav")
        val frames = 88_200
        val bytes = ByteBuffer.allocate(44 + frames * 2).order(ByteOrder.LITTLE_ENDIAN).apply {
            put("RIFF".toByteArray()); putInt(36 + frames * 2); put("WAVEfmt ".toByteArray()); putInt(16)
            putShort(1.toShort()); putShort(1.toShort()); putInt(44_100); putInt(88_200); putShort(2.toShort()); putShort(16.toShort())
            put("data".toByteArray()); putInt(frames * 2)
            repeat(frames) { putShort((sin(it.toDouble() * 2.0 * Math.PI * 440.0 / 44_100.0) * 2048).toInt().toShort()) }
        }.array()
        source.outputStream().use { it.write(bytes) }
        val counts = mutableListOf<Int>()
        fun raw(operation: String, fields: JSONObject): JSONObject {
            val input = JSONObject(fields.toString()).put("operation", operation).put("clientPlatform", "android")
            return decodeNativeReply(operation, JSONObject(NativeCore.invoke(input.toString())))
        }
        fun song(operation: String, fields: JSONObject): JSONObject {
            val input = devicePeerMusicRequestFields(operation, fields)
            if (operation.startsWith("ownedLibrary") || operation == "peerMediaShare") input.put("libraryRoot", library.absolutePath)
            if (operation == "peerMediaShare" || operation == "peerMediaOpen") input.put("relayAllowlist", JSONArray())
            assertFalse(input.has("server")); assertFalse(input.has("token")); assertFalse(input.has("userId"))
            if (operation == "peerMediaRead") synchronized(counts) { counts += input.getInt("count") }
            return raw(operation, input)
        }
        val hostSeed = raw("meshIdentityCreate", JSONObject()).getString("deviceSeed")
        val receiverSeed = raw("meshIdentityCreate", JSONObject()).getString("deviceSeed")
        val hostPeer = DeviceLinkPeer.parse(raw("peerMediaRecipient", JSONObject().put("deviceSeed", hostSeed)))
        val receiverPeer = DeviceLinkPeer.parse(raw("peerMediaRecipient", JSONObject().put("deviceSeed", receiverSeed)))
        fun coordinator(name: String, seed: String, peer: DeviceLinkPeer): DeviceLinkCoordinator {
            val privateDirectory = File(directory, name).apply { check(mkdir()) }
            val wrapped = object : ContextWrapper(context) { override fun getNoBackupFilesDir() = privateDirectory }
            val ledger = DeviceLinkLedger(MeshVault.deviceLinks(wrapped))
            ledger.save(ledger.load(), DeviceLinkProfile(seed, listOf(peer)))
            return DeviceLinkCoordinator(ledger, NativeDeviceLinkPort(::raw), automaticObservation = false,
                music = DevicePeerMusicResources(NativeDevicePeerMusicPort(::song), System::currentTimeMillis))
        }
        val host = coordinator("host", hostSeed, receiverPeer)
        val receiver = coordinator("receiver", receiverSeed, hostPeer)
        var grant: PeerMusicSharing? = null
        var reading: PeerMusicReader? = null
        var player: ExoPlayer? = null
        var success = false
        var originalFailure: Throwable? = null
        val position = AtomicLong(0)
        try {
            val imported = host.importAudio(source.absolutePath, "Generated acceptance tone")
            assertEquals(1, imported.items.size)
            val issued = checkNotNull(host.shareAudio(receiverPeer, imported.items.single().id).music.sharing)
            grant = issued
            val offer = PeerMusicOffer.decode(issued.offer.code())
            assertEquals(hostPeer, offer.issuer)

            val stranger = raw("meshIdentityCreate", JSONObject()).getString("deviceSeed")
            assertTrue("The grant must reject an unselected recipient", runCatching {
                song("peerMediaOpen", JSONObject().put("deviceSeed", stranger).put("share", offer.share()))
            }.isFailure)

            reading = receiver.openSong(offer)
            val ownedReader = checkNotNull(reading)
            val data = PeerAudioDataSource(ownedReader)
            assertEquals(bytes.size.toLong(), data.open(DataSpec.Builder().setUri(data.resourceUri).build()))
            val chunk = ByteArray(70 * 1024)
            assertEquals(peerAudioRangeBytes, data.read(chunk, 0, chunk.size))
            assertArrayEquals(bytes.copyOf(peerAudioRangeBytes), chunk.copyOf(peerAudioRangeBytes))
            data.close()

            instrumentation.runOnMainSync {
                player = ExoPlayer.Builder(context).setMediaSourceFactory(DefaultMediaSourceFactory(DataSource.Factory {
                    PeerAudioDataSource(ownedReader)
                })).build().apply {
                    setMediaItem(MediaItem.Builder().setMediaId(ownedReader.occurrence).setUri(data.resourceUri).setMimeType("audio/wav").build())
                    prepare(); play()
                }
            }
            val deadline = System.currentTimeMillis() + 15_000
            while (position.get() < 100 && System.currentTimeMillis() < deadline) {
                Thread.sleep(50)
                instrumentation.runOnMainSync { position.set(player?.currentPosition ?: 0) }
            }
            assertTrue("Actual Media3 playback must advance", position.get() >= 100)
            host.stopSharing(issued.offer.grantId)
            assertTrue("Revocation must refuse further native ranges", runCatching { ownedReader.read(0, 64) }.isFailure)
            assertFalse(ownedReader.isActive)
            receiver.closeSong(ownedReader.handle)
            assertTrue(ownedReader.closed.isCompleted)
            assertTrue("Every native range remains bounded", synchronized(counts) { counts.isNotEmpty() && counts.all { it in 1..peerAudioRangeBytes } })
            val remains = host.importedAudio()
            assertEquals(1, remains.items.size)
            success = true
        } catch (failure: Throwable) {
            originalFailure = failure; throw failure
        } finally {
            instrumentation.runOnMainSync { player?.stop(); player?.clearMediaItems(); player?.release() }
            try {
                reading?.let { receiver.closeSong(it.handle) }
                grant?.let { host.stopSharing(it.offer.grantId) }
                assertNull(host.refresh().music.sharing); assertNull(receiver.refresh().music.reading)
                check(directory.deleteRecursively())
            } catch (cleanup: Throwable) {
                if (originalFailure == null) throw cleanup else originalFailure.addSuppressed(cleanup)
            }
            File(context.filesDir, "native-peer-music-acceptance.json").writeText(JSONObject().put("schema", 1)
                .put("passed", success).put("sourceCommit", commit).put("nativeCoreSha256", coreHash)
                .put("syntheticPeers", true).put("actualMedia3PositionMs", position.get())
                .put("maximumRangeBytes", synchronized(counts) { counts.maxOrNull() ?: 0 })
                .put("unselectedRecipientRefused", success).put("revocationStopsNewRanges", success)
                .put("peerBytesPromotedToLibrary", false).toString())
            bytes.fill(0)
        }
    }
}
