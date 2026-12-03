package org.bluefin.android

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayInputStream
import java.security.MessageDigest
import java.util.Base64
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import javax.crypto.spec.SecretKeySpec

class DeviceMeshProtocolsTest {
    private val seed = "01".repeat(32)
    private val local = DeviceLinkPeer("02".repeat(32), "03".repeat(32))
    private val first = DeviceLinkPeer("04".repeat(32), "05".repeat(32))
    private val second = DeviceLinkPeer("06".repeat(32), "07".repeat(32))
    private val profile get() = DeviceLinkProfile(seed, listOf(first, second))
    private fun bytes(hex: String) = JSONArray(hex.chunked(2).map { it.toInt(16) })
    private fun address(peer: DeviceLinkPeer) = JSONObject().put("endpoint_id", bytes(peer.endpointId))
        .put("server_certificate_sha256", bytes(peer.certificateSha256)).put("service", "bluefin/blobs/1")
        .put("relay_urls", JSONArray()).put("direct_addresses", JSONArray(listOf("127.0.0.1:43210")))
    private fun offer(peer: DeviceLinkPeer = first, size: Int = 20_000, grant: Int = 8) = DeviceBlobOffer.parse(
        JSONObject().put("address", address(peer)).put("grant_id", JSONArray(List(32) { grant }))
            .put("hash", JSONArray(List(32) { 9 })).put("size", size).put("expires_ms", 601_000L))
    private fun sighting(peer: DeviceLinkPeer = first, address: String = "192.0.2.9:43210", alpn: String = "bluefin/gossip/1"): JSONObject {
        val txt = mapOf("v" to "1", "alpn" to alpn, "eid" to peer.endpointId,
            "pin" to peer.certificateSha256, "name" to peer.label)
        return JSONObject().put("txt", JSONArray(txt.entries.sortedBy { it.key }.map { (key, value) ->
            JSONArray().put(key).put(JSONArray(value.toByteArray().map { it.toInt() and 255 }))
        })).put("addresses", JSONArray(listOf(address)))
    }

    private inner class Port : DeviceMeshPort {
        val operations = CopyOnWriteArrayList<String>()
        val requests = CopyOnWriteArrayList<Pair<String, JSONObject>>()
        var failure: String? = null
        var before: ((String, JSONObject) -> Unit)? = null
        var running = false
        var peers = emptyList<DeviceLinkPeer>()
        val topics = linkedMapOf<String, List<String>>()
        val grants = linkedMapOf<String, Pair<DeviceLinkPeer, DeviceBlobOffer>>()
        val content = linkedMapOf<String, ByteArray>()
        val events = mutableListOf<JSONObject>()
        var nextGrant = 10
        var fetchEntered: CountDownLatch? = null
        var fetchRelease: CountDownLatch? = null
        var unverified = false
        fun status(): JSONObject = JSONObject().put("running", running).also { value ->
            if (running) value.put("blobs_address", address(local))
                .put("peers", JSONArray(peers.map { JSONObject().put("route", JSONObject().put("peer", it.json()))
                    .put("phase", "connected").put("last_error", JSONObject.NULL) }))
                .put("topics", JSONArray(topics.map { (topic, peers) -> JSONObject().put("topic", bytes(topic))
                    .put("peers", JSONArray(peers.map(::bytes))) }))
                .put("grants", JSONArray(grants.values.map { (peer, offer) -> offer.json().apply { remove("address") }
                    .put("peer", peer.json()).put("remaining_bytes", offer.size * 2) }))
                .put("owned_blobs", content.size).put("cache_blobs", 0).put("event_cursor", events.size)
        }
        override fun request(operation: String, fields: JSONObject): JSONObject {
            assertEquals(seed, fields.getString("deviceSeed"))
            operations += operation; requests += operation to JSONObject(fields.toString())
            before?.invoke(operation, fields)
            check(failure != operation) { "Synthetic unavailable mesh operation" }
            return when (operation) {
                "meshProtocolsStart" -> { running = true; status() }
                "meshProtocolsPeers" -> {
                    val rows = fields.getJSONArray("peers")
                    peers = (0 until rows.length()).map { DevicePeerRoute.parse(rows.getJSONObject(it)).peer }; status()
                }
                "meshProtocolsJoin" -> {
                    val rows = fields.getJSONArray("peerEndpoints")
                    topics[fields.getString("topic")] = (0 until rows.length()).map(rows::getString); status()
                }
                "meshProtocolsLeave" -> { topics.remove(fields.getString("topic")); status() }
                "meshProtocolsStatus", "meshProtocolsNetworkChanged" -> status()
                "meshProtocolsEvents" -> JSONObject().put("cursor", events.size).put("refresh_required", false)
                    .put("events", JSONArray(events.drop(fields.getInt("after"))))
                "meshProtocolsNotify" -> JSONObject().put("queued", true)
                "meshProtocolsLanProbe" -> address(DevicePeerDiscovery.parse(fields).peer)
                    .put("service", "bluefin/device-link/2")
                    .put("direct_addresses", fields.getJSONArray("addresses"))
                "meshProtocolsImport" -> {
                    val data = Base64.getDecoder().decode(fields.getString("data"))
                    val hash = MessageDigest.getInstance("SHA-256").digest(data).joinToString("") { "%02x".format(it.toInt() and 255) }
                    content[hash] = data; JSONObject().put("hash", hash).put("bytes", data.size)
                }
                "meshProtocolsGrant" -> {
                    val peer = peers.single { it.endpointId == fields.getString("peerEndpoint") }
                    val hash = fields.getString("hash")
                    val value = offer(local, checkNotNull(content[hash]).size, nextGrant++).json()
                        .put("hash", bytes(hash)).put("expires_ms", fields.getLong("expiresMs"))
                    val grant = DeviceBlobOffer.parse(value); grants[grant.grantId] = peer to grant; value
                }
                "meshProtocolsRevoke" -> JSONObject().put("revoked", grants.remove(fields.getString("grantId")) != null)
                "meshProtocolsRevokePeer" -> {
                    val endpoint = fields.getString("peerEndpoint")
                    grants.entries.removeAll { it.value.first.endpointId == endpoint }
                    peers = peers.filterNot { it.endpointId == endpoint }; status()
                }
                "meshProtocolsFetch" -> {
                    fetchEntered?.countDown()
                    fetchRelease?.let { check(it.await(5, TimeUnit.SECONDS)) }
                    val offer = DeviceBlobOffer.parse(fields.getJSONObject("share"))
                    val offset = fields.getInt("offset")
                    val range = ByteArray(minOf(meshBlobRangeBytes, offer.size.toInt() - offset)) { ((offset + it) % 251).toByte() }
                    JSONObject().put("verified", !unverified).put("data", Base64.getEncoder().encodeToString(range))
                        .put("bytes", range.size).put("offset", offset).put("size", offer.size)
                }
                "meshProtocolsStop" -> {
                    running = false; topics.clear(); grants.clear(); content.clear(); JSONObject().put("stopped", true)
                }
                else -> error("Unexpected protocol operation: $operation")
            }
        }
    }
    private class Store(initial: DeviceLinkProfile) : MeshStore {
        var value = MeshRecord(1, initial.json().toString(), null)
        var reject = false
        override fun load() = value
        override fun compareAndSet(expectedRevision: Long, journal: String?, session: String?): MeshRecord {
            check(!reject && value.revision == expectedRevision)
            return MeshRecord(expectedRevision + 1, journal, session).also { value = it }
        }
        fun profile() = DeviceLinkProfile.parse(JSONObject(value.journal!!))
    }
    private val linkPort = object : DeviceLinkPort {
        override fun identity(): String = error("No identity replacement expected")
        override fun inspect(code: String): DeviceLinkInspection = error("No invitation inspection expected")
        override fun issue(seed: String, requestId: String, lifetime: DeviceLinkCodeLifetime) = DeviceLinkReply("issued", invitation =
            DeviceLinkInvite("MC1-LOCAL-SHAPE-FIXTURE", "bluefin://connect/MC1-LOCAL-SHAPE-FIXTURE", "0a".repeat(32), 181_000))
        override fun status(seed: String, requestId: String) = DeviceLinkReply("unavailable")
        override fun retire(seed: String, requestId: String, savedPeer: DeviceLinkPeer?) = DeviceLinkReply("retired", replaceable = true)
        override fun claim(seed: String, pending: DeviceLinkIncoming, operation: String): DeviceLinkReply = error("No claim expected")
        override fun qr(code: String, dark: Boolean): ByteArray = error("No QR request expected")
    }
    private fun coordinator(store: Store, protocols: DeviceMeshProtocols) = DeviceLinkCoordinator(DeviceLinkLedger(store),
        linkPort, clock = { 1_000 }, automaticObservation = false, protocols = protocols)

    @Test fun oldProtectedProfilesMigrateWithoutImplicitScopesOrResourceGrants() {
        val original = profile.json().apply { remove("meshGroups"); remove("meshEnabled"); remove("peerRoutes") }
        val migrated = DeviceLinkProfile.parse(original)
        assertEquals(profile, migrated); assertTrue(migrated.meshGroups.isEmpty()); assertTrue(migrated.meshEnabled)
        val port = Port(); DeviceMeshProtocols(port) { 1_000 }.refresh(migrated)
        assertFalse(port.operations.any { it in setOf("meshProtocolsJoin", "meshProtocolsImport", "meshProtocolsGrant", "meshProtocolsNotify") })
        assertEquals(profile.peers, port.peers)
    }

    @Test fun allThirtyTwoGroupsWithSixtyFourPeersFitTheProtectedEncryptedJournal() {
        val peers = (1..64).map { DeviceLinkPeer("%064x".format(it), "%064x".format(it + 64)) }
        val groups = (1..32).map { DeviceMeshGroup("Group $it", "%064x".format(it), peers.map { it.endpointId }.sorted()) }
        val value = DeviceLinkProfile(seed, peers, meshGroups = groups, meshEnabled = false)
        val record = MeshRecord(2, value.json().toString(), null)
        assertTrue(record.json().toString().toByteArray().size > 64 * 1024)
        val key = SecretKeySpec(ByteArray(32) { 7 }, "AES")
        val encoded = MeshVaultCodec.seal(record, key, "bluefin-device-links-v1")
        assertEquals(record, MeshVaultCodec.open(encoded, key, "bluefin-device-links-v1"))
        assertEquals(value, DeviceLinkProfile.parse(JSONObject(record.journal!!)))
        assertThrows(IllegalArgumentException::class.java) { value.copy(meshGroups = groups + groups.first().copy(topic = "ff".repeat(32))) }
    }

    @Test fun sharedCodesUsePortableEnvelopesAndRejectAuthorityFields() {
        val value = offer()
        val decoded = DeviceBlobOffer.decode(value.code())
        assertEquals(value.grantId, decoded.grantId); assertEquals(first, decoded.issuer); assertEquals(value.size, decoded.size)
        val raw = Base64.getDecoder().decode(value.code().removePrefix("BFB1-")).toString(Charsets.UTF_8)
        assertEquals(value.hash, DeviceBlobOffer.parse(JSONObject(raw)).hash)
        val group = DeviceMeshGroup.fromCode("Home", "BFG1-" + "ab".repeat(32), listOf(second, first))
        assertEquals(listOf(first.endpointId, second.endpointId), group.peerEndpoints)
        assertEquals("BFG1-" + "ab".repeat(32), group.code())
        assertThrows(IllegalArgumentException::class.java) { DeviceBlobOffer.parse(value.json().put("token", "private")) }
        assertThrows(IllegalArgumentException::class.java) { DeviceBlobOffer.parse(value.json().apply { getJSONObject("address").put("service", "other") }) }
        assertThrows(IllegalArgumentException::class.java) { DeviceBlobOffer.parse(value.json().put("size", meshReceiveMaximumBytes + 1)) }
        assertThrows(IllegalArgumentException::class.java) { DeviceMeshGroup.fromCode("Home", "BFG1-" + "AB".repeat(32), listOf(first)) }
    }

    @Test fun callerCannotInjectLibraryAuthorityOrOverrideAppRelayPolicy() {
        val fields = JSONObject().put("deviceSeed", seed)
        val relays = JSONArray(listOf("https://relay.example/"))
        val start = deviceMeshProtocolRequestFields("meshProtocolsStart", fields, relays)
        assertEquals(relays.toString(), start.getJSONArray("relayAllowlist").toString())
        for (key in listOf("account", "token", "server", "userId", "mesh", "cacheRoot", "relayAllowlist", "clientPlatform")) {
            assertThrows(IllegalArgumentException::class.java) {
                deviceMeshProtocolRequestFields("meshProtocolsStart", JSONObject(fields.toString()).put(key, "private"), relays)
            }
        }
        val routed = deviceMeshProtocolRequestFields("meshProtocolsPeers", JSONObject(fields.toString())
            .put("peers", JSONArray(listOf(DevicePeerRoute(first).json()))), relays).getJSONArray("peers").getJSONObject(0)
        assertEquals(first, DeviceLinkPeer.parse(routed.getJSONObject("peer")))
        assertEquals(0, routed.getJSONArray("direct_addresses").length())
        assertEquals(0, routed.getJSONArray("relay_urls").length())
    }

    @Test fun savedAuthenticatedDirectRoutesSurviveRestartWithoutAdmittingCallerRelays() {
        val route = DevicePeerRoute(first, listOf("https://approved.example/", "https://other.example/"), listOf("192.168.1.5:43210", "[::1]:43211"))
        val current = profile.remember(first, route)
        val restored = DeviceLinkProfile.parse(current.json())
        assertEquals(listOf(route), restored.peerRoutes)
        val port = Port(); DeviceMeshProtocols(port) { 1_000 }.refresh(restored)
        val peers = port.requests.first { it.first == "meshProtocolsPeers" }.second
        val input = deviceMeshProtocolRequestFields("meshProtocolsPeers", peers, JSONArray(listOf("https://approved.example/")))
            .getJSONArray("peers").getJSONObject(0)
        assertEquals(route.directAddresses, (0 until input.getJSONArray("direct_addresses").length()).map(input.getJSONArray("direct_addresses")::getString))
        assertEquals("[\"https://approved.example/\"]", input.getJSONArray("relay_urls").toString())
        for (invalid in listOf("device.example:1234", "0.0.0.0:1234", "224.0.0.1:1234", "[::]:1234", "127.0.0.1:0"))
            assertTrue(runCatching { DevicePeerRoute(first, directAddresses = listOf(invalid)) }.isFailure)
        assertThrows(IllegalArgumentException::class.java) { profile.remember(first, route.copy(peer = second)) }
        assertThrows(IllegalArgumentException::class.java) { DeviceLinkProfile(seed, listOf(second), peerRoutes = listOf(route)) }
    }

    @Test fun routeReceiptsAreAcceptedOnlyForAnExactlyConfirmedPeer() {
        val value = JSONObject().put("state", "confirmed").put("peer", first.json())
            .put("peerAddress", address(first).put("service", "bluefin/device-link/2"))
        assertEquals(first, DeviceLinkReply.parse(value, false).peerAddress!!.peer)
        assertThrows(IllegalArgumentException::class.java) { DeviceLinkReply.parse(JSONObject(value.toString()).put("state", "prepared"), false) }
        assertThrows(IllegalArgumentException::class.java) { DeviceLinkReply.parse(JSONObject(value.toString()).put("peer", second.json()), false) }
    }

    @Test fun onlySavedApprovedGroupsRestoreAndOnlyTheirMembersProduceNotices() {
        val group = DeviceMeshGroup("Home", "ab".repeat(32), listOf(first.endpointId))
        val current = profile.copy(meshGroups = listOf(group)); val port = Port(); val mesh = DeviceMeshProtocols(port) { 1_000 }
        mesh.refresh(current)
        assertEquals(mapOf(group.topic to listOf(first.endpointId)), port.topics)
        fun notice(topic: String, peer: DeviceLinkPeer) = JSONObject().put("sequence", port.events.size + 1)
            .put("event", JSONObject().put("kind", "notice").put("topic", bytes(topic)).put("via", bytes(peer.endpointId))
                .put("notice", JSONObject().put("generation", 1).put("change", "sharing")))
        port.events += notice(group.topic, first)
        port.events += notice(group.topic, second)
        port.events += notice("cd".repeat(32), first)
        mesh.refresh(current); mesh.refresh(current)
        assertEquals(listOf("Home: sharing changed."), mesh.view(current).notices)
        assertTrue(port.grants.isEmpty()); assertTrue(port.content.isEmpty())
        assertEquals(1, port.operations.count { it == "meshProtocolsJoin" })
    }

    @Test fun consentIsSavedBeforeJoinAndLeaveAndPauseRemainDurableAfterTransportFailures() = runBlocking {
        val store = Store(profile); val port = Port(); val mesh = DeviceMeshProtocols(port) { 1_000 }; val coordinator = coordinator(store, mesh)
        port.before = { operation, _ -> if (operation == "meshProtocolsJoin") assertEquals(1, store.profile().meshGroups.size) }
        coordinator.joinMeshGroup("Home", "BFG1-" + "ab".repeat(32), listOf(first))
        port.failure = "meshProtocolsLeave"
        assertTrue(runCatching { coordinator.leaveMeshGroup("ab".repeat(32)) }.isFailure)
        assertTrue(store.profile().meshGroups.isEmpty())
        port.failure = null; coordinator.refreshMesh(); assertTrue(port.topics.isEmpty())
        port.failure = "meshProtocolsStop"
        assertTrue(runCatching { coordinator.setMeshEnabled(false) }.isFailure)
        assertFalse(store.profile().meshEnabled)
        val restarted = DeviceMeshProtocols(Port()) { 1_000 }
        restarted.refresh(store.profile()); assertFalse(restarted.view(store.profile()).snapshot.running)
        assertEquals(seed, store.profile().seed); assertEquals(profile.peers, store.profile().peers)
    }

    @Test fun failedProtectedConsentWriteCannotAuthorizeAGroupJoin() = runBlocking {
        val store = Store(profile).apply { reject = true }; val port = Port()
        assertTrue(runCatching { coordinator(store, DeviceMeshProtocols(port)).joinMeshGroup("Home", null, listOf(first)) }.isFailure)
        assertTrue(port.operations.isEmpty()); assertTrue(store.profile().meshGroups.isEmpty())
    }

    @Test fun grantsToMultiplePeersRemainIndependentWhileANewPairingIsPending() = runBlocking {
        val store = Store(profile); val port = Port(); val mesh = DeviceMeshProtocols(port) { 1_000 }; val coordinator = coordinator(store, mesh)
        val firstShare = coordinator.shareMeshBlob(first, byteArrayOf(1, 2, 3))
        val secondShare = coordinator.shareMeshBlob(second, byteArrayOf(4, 5, 6))
        assertEquals(2, port.grants.size)
        assertTrue(coordinator.showCode().pending)
        val additional = coordinator.shareMeshBlob(second, byteArrayOf(7, 8, 9))
        coordinator.revokeMeshBlob(firstShare.grantId)
        assertEquals(setOf(secondShare.grantId, additional.grantId), port.grants.keys)
        coordinator.closeCode()
        coordinator.forget(first)
        assertEquals(listOf(second), store.profile().peers)
        assertEquals(setOf(secondShare.grantId, additional.grantId), port.grants.keys)
    }

    @Test fun verifiedRangesReturnExactBytesAndEmptyFilesStillRequireProof() {
        val port = Port(); val mesh = DeviceMeshProtocols(port) { 1_000 }
        val transfer = mesh.beginReceive(profile, offer())
        val result = mesh.finishReceive(profile, transfer, transfer.receive())
        assertArrayEquals(ByteArray(20_000) { (it % 251).toByte() }, result)
        assertEquals(listOf(0, meshBlobRangeBytes), port.requests.filter { it.first == "meshProtocolsFetch" }.map { it.second.getInt("offset") })
        val empty = mesh.beginReceive(profile, offer(size = 0))
        assertEquals(0, mesh.finishReceive(profile, empty, empty.receive()).size)
        assertEquals(3, port.operations.count { it == "meshProtocolsFetch" })
        port.unverified = true
        val invalid = mesh.beginReceive(profile, offer(size = 0))
        assertThrows(IllegalStateException::class.java) { invalid.receive() }
    }

    @Test fun forgettingOnePeerFencesItsBlockedDownloadWithoutBlockingAnotherPeerOrNewPairing() = runBlocking {
        val store = Store(profile); val port = Port(); val mesh = DeviceMeshProtocols(port) { 1_000 }; val coordinator = coordinator(store, mesh)
        val otherShare = coordinator.shareMeshBlob(second, byteArrayOf(1, 2, 3))
        val entered = CountDownLatch(1); val release = CountDownLatch(1)
        port.fetchEntered = entered; port.fetchRelease = release
        val download = async { runCatching { coordinator.receiveMeshBlob(offer()) } }
        try {
            assertTrue(withContext(Dispatchers.IO) { entered.await(5, TimeUnit.SECONDS) })
            withTimeout(2_000) { coordinator.forget(first) }
            assertEquals(listOf(second), store.profile().peers)
            assertTrue(port.grants.containsKey(otherShare.grantId))
            assertTrue(withTimeout(2_000) { coordinator.showCode() }.pending)
        } finally { release.countDown() }
        assertTrue(withTimeout(2_000) { download.await() }.isFailure)
    }

    @Test fun alreadyFetchedBytesAreErasedIfThePeerIsRemovedBeforeDelivery() {
        val port = Port(); val mesh = DeviceMeshProtocols(port) { 1_000 }; val transfer = mesh.beginReceive(profile, offer())
        val bytes = transfer.receive(); assertTrue(bytes.any { it != 0.toByte() })
        mesh.forget(seed, first)
        assertThrows(IllegalStateException::class.java) { mesh.finishReceive(profile.copy(peers = listOf(second)), transfer, bytes) }
        assertTrue(bytes.all { it == 0.toByte() })
    }

    @Test fun selectedFilesStayBoundedAndCloseOnSuccessOrOversize() {
        for (size in listOf(0, meshImportMaximumBytes, meshImportMaximumBytes + 1)) {
            var closed = false
            val input = object : ByteArrayInputStream(ByteArray(size) { 1 }) { override fun close() { closed = true; super.close() } }
            val result = runCatching { readSelectedMeshBlob { input } }
            assertEquals(size == meshImportMaximumBytes, result.isSuccess); assertTrue(closed)
            if (result.isSuccess) assertEquals(size, result.getOrThrow().size)
        }
    }

    @Test fun nearbyAnnouncementPreservesUtf8TxtValuesForThePublicNsdStringSetter() {
        val name = "Bluefin Café"
        val txt = sighting().getJSONArray("txt")
        val nameRow = (0 until txt.length()).map(txt::getJSONArray).single { it.getString(0) == "name" }
        nameRow.put(1, JSONArray(name.toByteArray(Charsets.UTF_8).map { it.toInt() and 255 }))
        val value = JSONObject().put("name", name).put("port", 43210)
            .put("serviceType", "_bluefin-mesh._udp.").put("txt", txt)
        val announcement = DevicePeerAnnouncement.parse(value)
        for (index in 0 until txt.length()) {
            val row = txt.getJSONArray(index); val raw = row.getJSONArray(1)
            assertArrayEquals(ByteArray(raw.length()) { raw.getInt(it).toByte() },
                announcement.txt.getValue(row.getString(0)).toByteArray(Charsets.UTF_8))
        }
        nameRow.put(1, JSONArray(listOf(0xc3, 0x28)))
        assertTrue(runCatching { DevicePeerAnnouncement.parse(value) }.isFailure)
    }

    @Test fun nearbyInputRejectsForeignServiceAndUnusableRoutesBeforeNativeWork() {
        assertEquals(first, DevicePeerDiscovery.parse(sighting()).peer)
        for (address in listOf("127.0.0.1:42", "0.0.0.0:42", "224.0.0.1:42", "255.255.255.255:42", "[::1]:42", "[fe80::1]:42")) {
            assertTrue(address, runCatching { DevicePeerDiscovery.parse(sighting(address = address)) }.isFailure)
        }
        assertTrue(runCatching { DevicePeerDiscovery.parse(sighting(alpn = "bluefin/connect/1")) }.isFailure)
        val duplicate = sighting().also { value -> value.getJSONArray("txt").put(value.getJSONArray("txt").getJSONArray(0)) }
        assertTrue(runCatching { DevicePeerDiscovery.parse(duplicate) }.isFailure)
        assertTrue(runCatching { deviceMeshProtocolRequestFields("meshProtocolsLanProbe",
            sighting().put("deviceSeed", seed).put("account", "forbidden"), JSONArray()) }.isFailure)
    }

    @Test fun nearbyProofUpdatesOnlyAnExistingExactPinWithoutCreatingPermissions() = runBlocking {
        val store = Store(profile); val port = Port(); val coordinator = coordinator(store, DeviceMeshProtocols(port))
        val forgedPin = DeviceLinkPeer(first.endpointId, second.certificateSha256)
        assertTrue(runCatching { coordinator.refreshNearbyRoute(DevicePeerDiscovery.parse(sighting(forgedPin))) }.isFailure)
        assertTrue(port.operations.isEmpty()); assertTrue(store.profile().peerRoutes.isEmpty())
        coordinator.refreshNearbyRoute(DevicePeerDiscovery.parse(sighting()))
        assertEquals(profile.peers, store.profile().peers)
        assertEquals(listOf(DevicePeerRoute(first, directAddresses = listOf("192.0.2.9:43210"))), store.profile().peerRoutes)
        assertTrue(store.profile().meshGroups.isEmpty()); assertTrue(port.grants.isEmpty())
        assertFalse(port.operations.any { it in setOf("meshProtocolsJoin", "meshProtocolsImport", "meshProtocolsGrant", "meshProtocolsNotify") })
    }

    @Test fun removingPeerDuringNearbyProofFencesLateRouteWithoutBlockingOtherPeers() = runBlocking {
        val store = Store(profile); val port = Port(); val coordinator = coordinator(store, DeviceMeshProtocols(port))
        val survivingShare = coordinator.shareMeshBlob(second, byteArrayOf(8, 9))
        val entered = CountDownLatch(1); val release = CountDownLatch(1)
        port.before = { operation, _ -> if (operation == "meshProtocolsLanProbe") {
            entered.countDown(); check(release.await(5, TimeUnit.SECONDS))
        } }
        val probe = async { runCatching { coordinator.refreshNearbyRoute(DevicePeerDiscovery.parse(sighting())) } }
        try {
            assertTrue(withContext(Dispatchers.IO) { entered.await(5, TimeUnit.SECONDS) })
            withTimeout(2_000) { coordinator.forget(first) }
            assertTrue(withTimeout(2_000) { coordinator.showCode() }.pending)
            assertTrue(port.grants.containsKey(survivingShare.grantId))
        } finally { release.countDown() }
        assertTrue(withTimeout(2_000) { probe.await() }.isFailure)
        assertEquals(listOf(second), store.profile().peers)
        assertTrue(store.profile().peerRoutes.isEmpty())
    }
}
