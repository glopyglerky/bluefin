package org.bluefin.android

import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.util.Base64

class DevicePeerMusicTest {
    private val sender = DeviceLinkPeer("01".repeat(32), "02".repeat(32))
    private val recipient = DeviceLinkPeer("03".repeat(32), "04".repeat(32))
    private val track = ImportedAudio("05".repeat(32), "Selected local song", "wav", 140_000, 1234)
    private fun offer(item: ImportedAudio = track, issuer: DeviceLinkPeer = sender, grant: Int = 6): PeerMusicOffer {
        val peer = issuer.json()
        return PeerMusicOffer.parse(JSONObject().put("item", item.json()).put("share", JSONObject()
            .put("grant_id", JSONArray(List(32) { grant }))
            .put("address", JSONObject().put("endpoint_id", peer.getJSONArray("endpoint_id"))
                .put("server_certificate_sha256", peer.getJSONArray("certificate_sha256"))
                .put("service", "bluefin/peer-media/1"))))
    }
    private inner class Port : DevicePeerMusicPort {
        var current = ImportedAudioCatalog("07".repeat(32), 3, listOf(track))
        var sent = offer()
        val effects = mutableListOf<String>()
        var failRevoke = false
        var failClose = false
        var readHook: (() -> Unit)? = null
        var lastBytes: ByteArray? = null
        var capturedRevision: Long? = null
        var handles = 0
        override fun catalog() = current
        override fun importAudio(catalog: ImportedAudioCatalog, path: String, title: String) = current
        override fun removeAudio(catalog: ImportedAudioCatalog, id: String): ImportedAudioCatalog {
            effects += "remove"; return current.copy(revision = current.revision + 1, items = emptyList()).also { current = it }
        }
        override fun share(seed: String, peer: DeviceLinkPeer, catalog: ImportedAudioCatalog, id: String): PeerMusicOffer {
            effects += "share"; capturedRevision = catalog.revision; assertEquals(track.id, id); assertEquals(recipient, peer); return sent
        }
        override fun open(seed: String, offer: PeerMusicOffer): String {
            effects += "open"; handles++; return Base64.getEncoder().encodeToString(ByteArray(32) { handles.toByte() })
        }
        override fun read(handle: String, offset: Long, count: Int): ByteArray {
            effects += "read"; readHook?.invoke(); return ByteArray(count) { 9 }.also { lastBytes = it }
        }
        override fun close(handle: String) { effects += "close"; check(!failClose) { "Synthetic close failure" } }
        override fun revoke(offer: PeerMusicOffer) { effects += "revoke"; check(!failRevoke) { "Synthetic revoke failure" } }
    }
    private class Store : MeshStore {
        var record = MeshRecord()
        override fun load() = record
        override fun compareAndSet(expectedRevision: Long, journal: String?, session: String?): MeshRecord {
            check(record.revision == expectedRevision)
            return MeshRecord(expectedRevision + 1, journal, session).also { record = it }
        }
    }
    private val linkPort = object : DeviceLinkPort {
        override fun identity(): String = error("No new identity expected")
        override fun inspect(code: String): DeviceLinkInspection = error("No link operation expected")
        override fun issue(seed: String, requestId: String): DeviceLinkReply = error("No link operation expected")
        override fun status(seed: String, requestId: String): DeviceLinkReply = error("No link operation expected")
        override fun retire(seed: String, requestId: String, savedPeer: DeviceLinkPeer?): DeviceLinkReply = error("No link operation expected")
        override fun claim(seed: String, pending: DeviceLinkIncoming, operation: String): DeviceLinkReply = error("No link operation expected")
        override fun qr(code: String, dark: Boolean): ByteArray = error("No link operation expected")
    }

    @Test fun appleBfm1EnvelopeRoundTripsWithoutAddingUrlsOrAccounts() {
        val value = offer(); val decoded = PeerMusicOffer.decode(value.code())
        assertEquals(track, decoded.item); assertEquals(sender, decoded.issuer); assertEquals(value.grantId, decoded.grantId)
        assertEquals(value.code(), decoded.code())
        val external = decoded.json(); external.getJSONObject("item").put("title", "Changed caller object")
        assertEquals(track.title, decoded.item.title)
        assertEquals(track.title, decoded.json().getJSONObject("item").getString("title"))
    }
    @Test fun receivedOfferRejectsInvalidSourceServiceGrantAndMetadata() {
        for (mutate in listOf<(JSONObject) -> Unit>(
            { it.getJSONObject("item").put("source", "peer_cache") },
            { it.getJSONObject("item").put("title", "x".repeat(513)) },
            { it.getJSONObject("item").put("byteLength", 2147483649L) },
            { it.getJSONObject("item").put("byteLength", 1.5) },
            { it.getJSONObject("share").put("grant_id", JSONArray(List(32) { 0 })) },
            { it.getJSONObject("share").getJSONObject("address").put("service", "bluefin/device-link/2") })) {
            val bad = offer().json(); mutate(bad); assertTrue(runCatching { PeerMusicOffer.parse(bad) }.isFailure)
        }
        assertTrue(runCatching { PeerMusicOffer.decode("BFM1-" + "A".repeat(8192)) }.isFailure)
    }
    @Test fun anonymousSongEnvelopeRejectsPrivateFieldsAndCallerRoots() {
        for (key in listOf("server", "token", "userId", "account", "relayAllowlist", "libraryRoot", "cacheRoot")) {
            assertTrue(runCatching { devicePeerMusicRequestFields("ownedLibraryList", JSONObject().put(key, "private")) }.isFailure)
        }
        assertEquals(0, devicePeerMusicRequestFields("ownedLibraryList", JSONObject()).length())
        assertTrue(runCatching { devicePeerMusicRequestFields("peerMediaClose", JSONObject().put("handle", "arbitrary")) }.isFailure)
    }
    @Test fun requestedRangesRejectOverflowAndNeverReadBeyondTrackOrChunk() {
        val port = Port(); val reader = PeerMusicReader(sender, offer(), "owned", port)
        for ((offset, count) in listOf(-1L to 1, 0L to 0, 0L to 61441, track.byteLength to 1, track.byteLength - 1 to 2)) {
            assertTrue(runCatching { reader.read(offset, count) }.isFailure)
        }
        assertTrue(port.effects.isEmpty())
        assertEquals(61440, reader.read(1, 61440).size)
        assertEquals(listOf("read"), port.effects)
        reader.invalidate(); assertTrue(runCatching { reader.read(0, 1) }.isFailure)
    }
    @Test fun aCloseWinningDuringReadDiscardsAndZerosTheLateBytes() {
        val port = Port(); val reader = PeerMusicReader(sender, offer(), "owned", port)
        port.readHook = { reader.invalidate() }
        assertTrue(runCatching { reader.read(0, 4) }.isFailure)
        assertArrayEquals(ByteArray(4), port.lastBytes)
    }
    @Test fun shareResolvesTheFreshCatalogRevisionAndRemovalRevokesBeforeDeleting() {
        val port = Port(); val resources = DevicePeerMusicResources(port) { 1000 }
        port.current = port.current.copy(revision = 11)
        resources.share("08".repeat(32), recipient, track.id)
        assertEquals(11L, port.capturedRevision)
        resources.removeAudio(track.id)
        assertEquals(listOf("share", "revoke", "remove"), port.effects)
        assertNull(resources.view().sharing)
    }
    @Test fun failedRevokeKeepsTheExactGrantAndCannotDeleteTheImport() {
        val port = Port(); val resources = DevicePeerMusicResources(port) { 1000 }
        resources.share("08".repeat(32), recipient, track.id)
        port.failRevoke = true
        assertTrue(runCatching { resources.removeAudio(track.id) }.isFailure)
        assertNotNull(resources.view().sharing); assertEquals(listOf(track), port.current.items)
        assertFalse("remove" in port.effects)
        port.failRevoke = false; resources.stopSharing(offer().grantId); assertNull(resources.view().sharing)
    }
    @Test fun expiredShareIsRevokedBeforeAnExplicitReplacement() {
        var now = 1000L; val port = Port(); val resources = DevicePeerMusicResources(port) { now }
        resources.share("08".repeat(32), recipient, track.id)
        assertTrue(runCatching { resources.share("08".repeat(32), recipient, track.id) }.isFailure)
        now += 600001; resources.share("08".repeat(32), recipient, track.id)
        assertEquals(listOf("share", "revoke", "share"), port.effects)
    }
    @Test fun staleCloseCannotCloseTheReplacementOccurrence() {
        val port = Port(); val resources = DevicePeerMusicResources(port) { 1000 }
        val first = resources.open("08".repeat(32), sender, offer()); resources.close(first.handle)
        val second = resources.open("08".repeat(32), sender, offer()); resources.close(first.handle)
        assertTrue(first.closed.isCompleted); assertFalse(first.isActive); assertTrue(second.isActive)
        assertEquals(second, resources.view().reading)
        assertEquals(listOf("open", "close", "open"), port.effects)
    }
    @Test fun failedCloseStopsNewRangesButKeepsRetryableCustody() {
        val port = Port(); val resources = DevicePeerMusicResources(port) { 1000 }
        val reader = resources.open("08".repeat(32), sender, offer()); port.failClose = true
        assertTrue(runCatching { resources.close(reader.handle) }.isFailure)
        assertFalse(reader.isActive); assertFalse(reader.closed.isCompleted); assertEquals(reader, resources.view().reading)
        port.failClose = false; resources.close(reader.handle)
        assertTrue(reader.closed.isCompleted); assertNull(resources.view().reading)
    }
    @Test fun rejectedShareMetadataStillRevokesTheAcquiredGrant() {
        val port = Port().apply { sent = offer(track.copy(title = "Unexpected song")) }
        val resources = DevicePeerMusicResources(port) { 1000 }
        assertTrue(runCatching { resources.share("08".repeat(32), recipient, track.id) }.isFailure)
        assertEquals(listOf("share", "revoke"), port.effects); assertNull(resources.view().sharing)
    }
    @Test fun forgettingThePeerWaitsForItsShareRevocationAndPreservesOtherPeers() = runBlocking {
        val store = Store(); val ledger = DeviceLinkLedger(store)
        ledger.save(ledger.load(), DeviceLinkProfile("08".repeat(32), listOf(recipient, sender)))
        val port = Port(); val resources = DevicePeerMusicResources(port) { 1000 }
        val coordinator = DeviceLinkCoordinator(ledger, linkPort, automaticObservation = false, music = resources)
        coordinator.shareAudio(recipient, track.id); port.failRevoke = true
        assertTrue(runCatching { coordinator.forget(recipient) }.isFailure)
        assertTrue(recipient in ledger.load().profile!!.peers)
        port.failRevoke = false
        assertEquals(listOf(sender), coordinator.forget(recipient).peers)
        assertNull(resources.view().sharing)
    }
    @Test fun unlinkedIssuerCannotOpenAndUnlinkedRecipientCannotReceiveAGrant() = runBlocking {
        val store = Store(); val ledger = DeviceLinkLedger(store)
        ledger.save(ledger.load(), DeviceLinkProfile("08".repeat(32)))
        val port = Port()
        val coordinator = DeviceLinkCoordinator(ledger, linkPort, automaticObservation = false, music = DevicePeerMusicResources(port) { 1000 })
        assertTrue(runCatching { coordinator.openSong(offer()) }.isFailure)
        assertTrue(runCatching { coordinator.shareAudio(recipient, track.id) }.isFailure)
        assertTrue(port.effects.isEmpty())
    }
}
