package org.bluefin.android

import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.security.SecureRandom
import java.util.Base64
import java.util.UUID
import java.util.concurrent.atomic.AtomicBoolean

internal const val meshImportMaximumBytes = 32 * 1024
internal const val meshReceiveMaximumBytes = 4 * 1024 * 1024
internal const val meshBlobRangeBytes = 16 * 1024
internal const val meshMaximumGroups = 32
private const val meshBlobCodeMaximumBytes = 8192

internal fun readSelectedMeshBlob(open: () -> InputStream): ByteArray {
    val buffer = ByteArray(4096)
    try {
        return open().use { input ->
            val output = ByteArrayOutputStream()
            while (true) {
                val count = input.read(buffer, 0, minOf(buffer.size, meshImportMaximumBytes + 1 - output.size()))
                if (count < 0) break
                if (count == 0) { val byte = input.read(); if (byte < 0) break; output.write(byte) }
                else output.write(buffer, 0, count)
                require(output.size() <= meshImportMaximumBytes) { "Choose a file of up to 32 KiB." }
            }
            require(output.size() > 0) { "Choose a nonempty file." }
            output.toByteArray()
        }
    } finally { buffer.fill(0) }
}

private fun meshNumber(value: JSONObject, key: String, range: LongRange): Long {
    val number = value.get(key)
    require(number is Int || number is Long) { "Invalid device mesh response." }
    return (number as Number).toLong().also { require(it in range) }
}
private fun meshHex(bytes: JSONArray): String {
    require(bytes.length() == 32)
    return (0 until 32).joinToString("") { index ->
        val value = bytes.get(index)
        require(value is Int || value is Long)
        val number = (value as Number).toLong(); require(number in 0..255)
        "%02x".format(number)
    }
}

/** Persisted local consent for one notification topic, separate from pairing and file grants. */
internal data class DeviceMeshGroup(val name: String, val topic: String, val peerEndpoints: List<String>) {
    init {
        require(name.isNotBlank() && name.toByteArray(Charsets.UTF_8).size <= 160 && name.none(Char::isISOControl))
        require(deviceLinkHex(topic) && topic.any { it != '0' })
        require(peerEndpoints.size <= deviceLinkMaximumPeers && peerEndpoints.all(::deviceLinkHex) &&
            peerEndpoints == peerEndpoints.distinct().sorted())
    }
    fun json() = JSONObject().put("name", name).put("topic", topic).put("peerEndpoints", JSONArray(peerEndpoints))
    fun code() = "BFG1-" + topic
    companion object {
        fun parse(value: JSONObject): DeviceMeshGroup {
            require(value.keys().asSequence().toSet() == setOf("name", "topic", "peerEndpoints"))
            val peers = value.getJSONArray("peerEndpoints")
            require(peers.length() <= deviceLinkMaximumPeers)
            return DeviceMeshGroup(value.getString("name"), value.getString("topic"), (0 until peers.length()).map(peers::getString))
        }
        fun create(name: String, peers: List<DeviceLinkPeer>) = DeviceMeshGroup(name,
            ByteArray(32).also(SecureRandom()::nextBytes).joinToString("") { "%02x".format(it.toInt() and 255) },
            peers.map { it.endpointId }.distinct().sorted())
        fun fromCode(name: String, raw: String, peers: List<DeviceLinkPeer>): DeviceMeshGroup {
            val code = raw.trim(); require(code.length == 69 && code.startsWith("BFG1-"))
            return DeviceMeshGroup(name, code.removePrefix("BFG1-"), peers.map { it.endpointId }.distinct().sorted())
        }
    }
}

/** A recipient-bound native grant. Its address is a pinned mesh route, never a download URL. */
internal class DeviceBlobOffer private constructor(private val encoded: String, val issuer: DeviceLinkPeer,
    val grantId: String, val hash: String, val size: Long, val expiresAtUnixMs: Long) {
    fun json() = JSONObject(encoded)
    fun code() = ("BFB1-" + Base64.getEncoder().encodeToString(encoded.toByteArray(Charsets.UTF_8))).also {
        require(it.length <= meshBlobCodeMaximumBytes)
    }
    companion object {
        fun parse(value: JSONObject): DeviceBlobOffer {
            require(value.keys().asSequence().toSet() == setOf("address", "grant_id", "hash", "size", "expires_ms"))
            require(value.toString().toByteArray(Charsets.UTF_8).size <= 6144)
            val address = value.getJSONObject("address")
            require(address.keys().asSequence().toSet() == setOf("endpoint_id", "server_certificate_sha256", "service", "relay_urls", "direct_addresses"))
            require(address.getString("service") == "bluefin/blobs/1") { "This is not a Bluefin file grant." }
            val peer = DeviceLinkPeer.parse(JSONObject().put("endpoint_id", address.getJSONArray("endpoint_id"))
                .put("certificate_sha256", address.getJSONArray("server_certificate_sha256")))
            val route = DevicePeerRoute.parse(JSONObject().put("peer", peer.json())
                .put("relay_urls", address.getJSONArray("relay_urls")).put("direct_addresses", address.getJSONArray("direct_addresses")))
            require(route.relayUrls.isNotEmpty() || route.directAddresses.isNotEmpty())
            val grant = meshHex(value.getJSONArray("grant_id")); require(grant.any { it != '0' })
            return DeviceBlobOffer(value.toString(), peer, grant, meshHex(value.getJSONArray("hash")),
                meshNumber(value, "size", 0L..meshReceiveMaximumBytes.toLong()),
                meshNumber(value, "expires_ms", 1L..9_007_199_254_740_991L)).also { it.code() }
        }
        fun decode(raw: String): DeviceBlobOffer {
            require(raw.toByteArray(Charsets.UTF_8).size <= meshBlobCodeMaximumBytes)
            val code = raw.trim(); require(code.startsWith("BFB1-"))
            val bytes = Base64.getDecoder().decode(code.removePrefix("BFB1-"))
            try {
                val text = bytes.toString(Charsets.UTF_8)
                require(text.toByteArray(Charsets.UTF_8).contentEquals(bytes))
                return parse(JSONObject(text))
            } finally { bytes.fill(0) }
        }
    }
}

internal data class DeviceMeshPeerState(val peer: DeviceLinkPeer, val phase: String, val lastError: String?)
internal data class DeviceBlobGrant(val peer: DeviceLinkPeer, val offer: DeviceBlobOffer, val remainingBytes: Long)
internal data class DeviceMeshSnapshot(val running: Boolean = false, val peers: List<DeviceMeshPeerState> = emptyList(),
    val topics: Set<String> = emptySet(), val grants: List<DeviceBlobGrant> = emptyList(), val ownedBlobs: Int = 0,
    val receivedBlobs: Int = 0, val eventCursor: Long = 0) {
    companion object {
        fun parse(value: JSONObject): DeviceMeshSnapshot {
            require(value.get("running") is Boolean)
            if (!value.getBoolean("running")) return DeviceMeshSnapshot()
            val peers = value.getJSONArray("peers"); require(peers.length() <= deviceLinkMaximumPeers)
            val topics = value.getJSONArray("topics"); require(topics.length() <= 32)
            val grants = value.getJSONArray("grants"); require(grants.length() <= 1024)
            return DeviceMeshSnapshot(true,
                (0 until peers.length()).map { index ->
                    val row = peers.getJSONObject(index); val phase = row.getString("phase")
                    require(phase in setOf("idle", "connecting", "connected", "retrying"))
                    DeviceMeshPeerState(DeviceLinkPeer.parse(row.getJSONObject("route").getJSONObject("peer")), phase,
                        if (row.isNull("last_error")) null else row.getString("last_error").take(240))
                }, (0 until topics.length()).map { meshHex(topics.getJSONObject(it).getJSONArray("topic")) }.toSet(),
                (0 until grants.length()).map { index ->
                    val row = grants.getJSONObject(index)
                    val offer = DeviceBlobOffer.parse(JSONObject().put("address", value.getJSONObject("blobs_address"))
                        .put("grant_id", row.getJSONArray("grant_id")).put("hash", row.getJSONArray("hash"))
                        .put("size", row.get("size")).put("expires_ms", row.get("expires_ms")))
                    DeviceBlobGrant(DeviceLinkPeer.parse(row.getJSONObject("peer")), offer,
                        meshNumber(row, "remaining_bytes", 0L..Long.MAX_VALUE))
                }, meshNumber(value, "owned_blobs", 0L..128L).toInt(),
                meshNumber(value, "cache_blobs", 0L..128L).toInt(), meshNumber(value, "event_cursor", 0L..Long.MAX_VALUE))
        }
    }
}

internal data class DeviceMeshView(val enabled: Boolean = true, val snapshot: DeviceMeshSnapshot = DeviceMeshSnapshot(),
    val groups: List<DeviceMeshGroup> = emptyList(), val notices: List<String> = emptyList(), val problem: String? = null)
internal fun interface DeviceMeshPort { fun request(operation: String, fields: JSONObject): JSONObject }

private fun deviceDiscoveryTxt(value: JSONArray): Map<String, String> {
    require(value.length() == 5)
    val values = linkedMapOf<String, String>()
    var size = 0
    for (index in 0 until value.length()) {
        val row = value.getJSONArray(index); require(row.length() == 2)
        val key = row.getString(0); require(key in setOf("v", "alpn", "eid", "pin", "name") && key !in values)
        val raw = row.getJSONArray(1); require(raw.length() + key.length <= 255)
        val bytes = ByteArray(raw.length()) { offset ->
            val byte = raw.get(offset); require(byte is Int || byte is Long)
            val number = (byte as Number).toLong(); require(number in 0..255); number.toByte()
        }
        val text = bytes.toString(Charsets.UTF_8)
        require(text.toByteArray(Charsets.UTF_8).contentEquals(bytes))
        values[key] = text; size += key.length + bytes.size + 1
    }
    require(size <= 1024 && values["v"] == "1" && values["alpn"] == "bluefin/gossip/1")
    require(values.getValue("name").toByteArray(Charsets.UTF_8).size in 1..96)
    require(deviceLinkHex(values.getValue("eid")) && deviceLinkHex(values.getValue("pin")))
    return values
}

/** Public discovery metadata contains no seed, credentials, pairing or grant. */
internal class DevicePeerAnnouncement private constructor(val name: String, val port: Int,
    val txt: Map<String, String>, val fingerprint: String) {
    companion object {
        fun parse(value: JSONObject): DevicePeerAnnouncement {
            require(value.keys().asSequence().toSet() == setOf("name", "port", "txt", "serviceType"))
            require(value.getString("serviceType") == "_bluefin-mesh._udp.")
            val txt = deviceDiscoveryTxt(value.getJSONArray("txt"))
            val name = value.getString("name"); require(name == txt.getValue("name"))
            return DevicePeerAnnouncement(name, meshNumber(value, "port", 1L..65535L).toInt(), txt, value.toString())
        }
    }
}
internal data class DevicePeerNearbyConfiguration(val enabled: Boolean, val announcement: DevicePeerAnnouncement? = null,
    val peers: List<DeviceLinkPeer> = emptyList())

/** A bounded, still untrusted LAN observation. The native probe authenticates it. */
internal class DevicePeerDiscovery private constructor(val peer: DeviceLinkPeer, private val encoded: String) {
    val fingerprint get() = encoded
    fun fields() = JSONObject(encoded)
    companion object {
        fun parse(value: JSONObject): DevicePeerDiscovery {
            val txt = value.getJSONArray("txt"); val values = deviceDiscoveryTxt(txt)
            val addresses = value.getJSONArray("addresses"); require(addresses.length() in 1..4)
            val peer = DeviceLinkPeer(values.getValue("eid"), values.getValue("pin"))
            val route = DevicePeerRoute(peer, directAddresses = (0 until addresses.length()).map(addresses::getString))
            require(route.directAddresses.all { address ->
                val host = address.substringBeforeLast(':').removePrefix("[").removeSuffix("]")
                val ip = java.net.InetAddress.getByName(host) // DevicePeerRoute already requires numeric syntax.
                !ip.isLoopbackAddress && !ip.isLinkLocalAddress && ip.hostAddress != "255.255.255.255"
            })
            return DevicePeerDiscovery(peer, JSONObject().put("txt", JSONArray(txt.toString()))
                .put("addresses", JSONArray(route.directAddresses.sorted())).toString())
        }
    }
}

internal class DeviceRouteProbe(private val seed: String, private val sighting: DevicePeerDiscovery,
    private val port: DeviceMeshPort) {
    fun verify(): DevicePeerRoute = DevicePeerRoute.confirmedAddress(port.request("meshProtocolsLanProbe",
        sighting.fields().put("deviceSeed", seed))).also { require(it.peer == sighting.peer) }
}

/** Only this adapter adds the app's approved relay routes. Incoming codes cannot replace them. */
internal fun deviceMeshProtocolRequestFields(operation: String, fields: JSONObject, approvedRelays: JSONArray): JSONObject {
    val extra = when (operation) {
        "meshProtocolsStart", "meshProtocolsStatus", "meshProtocolsNetworkChanged", "meshProtocolsStop", "meshProtocolsLanAdvertise" -> emptySet()
        "meshProtocolsLanProbe" -> setOf("txt", "addresses")
        "meshProtocolsPeers" -> setOf("peers")
        "meshProtocolsJoin" -> setOf("topic", "peerEndpoints")
        "meshProtocolsLeave" -> setOf("topic")
        "meshProtocolsEvents" -> setOf("after")
        "meshProtocolsNotify" -> setOf("topic", "notice")
        "meshProtocolsImport" -> setOf("data")
        "meshProtocolsGrant" -> setOf("peerEndpoint", "hash", "expiresMs", "transferBudgetBytes")
        "meshProtocolsFetch" -> setOf("share", "offset")
        "meshProtocolsRevoke" -> setOf("grantId")
        "meshProtocolsRevokePeer" -> setOf("peerEndpoint")
        else -> error("Unsupported device mesh operation.")
    }
    require(fields.keys().asSequence().toSet() == extra + "deviceSeed") { "Device mesh requests cannot carry account authority or transport overrides." }
    require(deviceLinkHex(fields.getString("deviceSeed")))
    for (key in listOf("topic", "peerEndpoint", "hash", "grantId")) if (key in extra) require(deviceLinkHex(fields.getString(key)))
    val result = JSONObject(fields.toString())
    require(approvedRelays.length() <= 2)
    if (operation == "meshProtocolsStart") result.put("relayAllowlist", JSONArray(approvedRelays.toString()))
    if (operation == "meshProtocolsPeers") {
        val peers = fields.getJSONArray("peers"); require(peers.length() <= deviceLinkMaximumPeers)
        val parsed = (0 until peers.length()).map { DevicePeerRoute.parse(peers.getJSONObject(it)) }
        require(parsed.map { it.peer.endpointId }.distinct().size == parsed.size)
        val allowed = (0 until approvedRelays.length()).map(approvedRelays::getString).toSet()
        result.put("peers", JSONArray(parsed.map { route -> route.json()
            .put("relay_urls", JSONArray(route.relayUrls.filter { it in allowed })) }))
    }
    if (operation == "meshProtocolsImport") {
        val data = fields.getString("data"); require(data.length <= ((meshImportMaximumBytes + 2) / 3) * 4)
        val bytes = Base64.getDecoder().decode(data)
        try { require(bytes.size in 1..meshImportMaximumBytes) } finally { bytes.fill(0) }
    }
    if (operation == "meshProtocolsFetch") {
        DeviceBlobOffer.parse(fields.getJSONObject("share"))
        meshNumber(fields, "offset", 0L..meshReceiveMaximumBytes.toLong())
    }
    if (operation == "meshProtocolsLanProbe") DevicePeerDiscovery.parse(fields)
    require(result.toString().toByteArray(Charsets.UTF_8).size <= 65_000)
    return result
}

/** Each transfer has an independent fence; peer removal can cancel it between native ranges. */
internal class DeviceBlobDownload(val offer: DeviceBlobOffer, private val seed: String, private val port: DeviceMeshPort) {
    val occurrence: String = UUID.randomUUID().toString()
    private val active = AtomicBoolean(true)
    val isActive get() = active.get()
    fun invalidate() { active.set(false) }
    fun receive(): ByteArray {
        val bytes = ByteArray(offer.size.toInt())
        try {
            var offset = 0
            // Even an empty blob requires the native authenticated Bao proof.
            do {
                check(isActive) { "This file transfer was stopped." }
                val reply = port.request("meshProtocolsFetch", JSONObject().put("deviceSeed", seed)
                    .put("share", offer.json()).put("offset", offset))
                check(reply.get("verified") == true && meshNumber(reply, "offset", 0L..offer.size) == offset.toLong() &&
                    meshNumber(reply, "size", 0L..meshReceiveMaximumBytes.toLong()) == offer.size)
                val encoded = reply.getString("data"); require(encoded.length <= ((meshBlobRangeBytes + 2) / 3) * 4)
                val range = Base64.getDecoder().decode(encoded)
                try {
                    check(isActive) { "This file transfer was stopped." }
                    require(range.size == minOf(meshBlobRangeBytes, bytes.size - offset) &&
                        meshNumber(reply, "bytes", 0L..meshBlobRangeBytes.toLong()) == range.size.toLong())
                    range.copyInto(bytes, offset); offset += range.size
                } finally { range.fill(0) }
            } while (offset < bytes.size)
            check(isActive) { "This file transfer was stopped." }
            return bytes
        } catch (error: Exception) { bytes.fill(0); invalidate(); throw error }
    }
}

/** Mutations run under the device coordinator. Range reads use their own transfer fences. */
internal class DeviceMeshProtocols(private val port: DeviceMeshPort, private val clock: () -> Long = System::currentTimeMillis) {
    private var snapshot = DeviceMeshSnapshot()
    private var owner: String? = null
    private var paired: List<DevicePeerRoute>? = null
    private var joined = emptyList<DeviceMeshGroup>()
    private var cursor = 0L
    private val notices = mutableListOf<String>()
    private val downloads = linkedMapOf<String, DeviceBlobDownload>()
    private var problem: String? = null
    fun view(profile: DeviceLinkProfile?) = DeviceMeshView(profile?.meshEnabled ?: true, snapshot,
        profile?.meshGroups.orEmpty(), notices.toList(), problem)
    fun failed(error: Exception) { problem = error.message?.take(240) ?: "The device mesh is unavailable. Try again." }
    private fun call(seed: String, operation: String, fields: JSONObject = JSONObject()) =
        port.request(operation, JSONObject(fields.toString()).put("deviceSeed", seed))
    private fun update(value: JSONObject) { snapshot = DeviceMeshSnapshot.parse(value) }
    fun nearbyConfiguration(profile: DeviceLinkProfile): DevicePeerNearbyConfiguration {
        if (!profile.meshEnabled) return DevicePeerNearbyConfiguration(false)
        refresh(profile)
        val announcement = try { DevicePeerAnnouncement.parse(call(profile.seed, "meshProtocolsLanAdvertise")) }
            catch (_: Exception) { null } // No usable LAN interface is not a pairing error.
        return DevicePeerNearbyConfiguration(snapshot.running, announcement, profile.peers)
    }
    fun prepareRouteProbe(profile: DeviceLinkProfile, sighting: DevicePeerDiscovery): DeviceRouteProbe {
        require(profile.meshEnabled && sighting.peer in profile.peers)
        refresh(profile)
        return DeviceRouteProbe(profile.seed, sighting, port)
    }
    fun refresh(profile: DeviceLinkProfile) {
        if (!profile.meshEnabled) { pause(profile.seed); return }
        check(owner == null || owner == profile.seed) { "Pause the previous device mesh before changing identity." }
        if (!snapshot.running) {
            update(call(profile.seed, "meshProtocolsStart")); owner = profile.seed; paired = null; joined = emptyList(); cursor = 0
        }
        val routes = profile.peers.map { peer -> profile.peerRoutes.firstOrNull { it.peer == peer } ?: DevicePeerRoute(peer) }
        if (paired != routes) {
            update(call(profile.seed, "meshProtocolsPeers", JSONObject().put("peers", JSONArray(routes.map(DevicePeerRoute::json)))))
            paired = routes
        }
        for (topic in snapshot.topics - profile.meshGroups.map { it.topic }.toSet()) {
            update(call(profile.seed, "meshProtocolsLeave", JSONObject().put("topic", topic)))
        }
        for (group in profile.meshGroups) if (group !in joined || group.topic !in snapshot.topics) {
            require(group.peerEndpoints.all { endpoint -> profile.peers.any { it.endpointId == endpoint } })
            update(call(profile.seed, "meshProtocolsJoin", JSONObject().put("topic", group.topic)
                .put("peerEndpoints", JSONArray(group.peerEndpoints))))
        }
        joined = profile.meshGroups.toList()
        update(call(profile.seed, "meshProtocolsStatus"))
        val events = call(profile.seed, "meshProtocolsEvents", JSONObject().put("after", cursor))
        val next = meshNumber(events, "cursor", 0L..Long.MAX_VALUE)
        val rows = events.getJSONArray("events"); require(rows.length() <= 256)
        if (events.get("refresh_required") == true) notices.add("Connection state refreshed after a notification gap.")
        for (index in 0 until rows.length()) {
            val event = rows.getJSONObject(index).getJSONObject("event")
            if (event.getString("kind") == "notice") {
                val topic = meshHex(event.getJSONArray("topic"))
                val group = profile.meshGroups.firstOrNull { it.topic == topic } ?: continue
                val via = meshHex(event.getJSONArray("via"))
                if (via !in group.peerEndpoints) continue
                val kind = event.getJSONObject("notice").getString("change")
                if (kind in setOf("catalog", "sharing", "connections")) notices.add(group.name + ": " + kind + " changed.")
            }
        }
        while (notices.size > 20) notices.removeAt(0)
        cursor = next; problem = null
    }
    fun pause(seed: String) {
        downloads.values.forEach(DeviceBlobDownload::invalidate)
        call(seed, "meshProtocolsStop")
        downloads.clear(); snapshot = DeviceMeshSnapshot(); owner = null; paired = null; joined = emptyList(); cursor = 0
        notices.clear(); problem = null
    }
    fun forget(seed: String, peer: DeviceLinkPeer) {
        downloads.values.filter { it.offer.issuer == peer }.forEach(DeviceBlobDownload::invalidate)
        val current = DeviceMeshSnapshot.parse(call(seed, "meshProtocolsStatus"))
        snapshot = current
        if (current.running) update(call(seed, "meshProtocolsRevokePeer", JSONObject().put("peerEndpoint", peer.endpointId)))
        paired = null; joined = emptyList()
    }
    fun networkChanged(profile: DeviceLinkProfile) {
        refresh(profile)
        if (snapshot.running) update(call(profile.seed, "meshProtocolsNetworkChanged"))
    }
    fun notify(profile: DeviceLinkProfile, topic: String) {
        require(profile.meshEnabled && profile.meshGroups.any { it.topic == topic })
        refresh(profile)
        call(profile.seed, "meshProtocolsNotify", JSONObject().put("topic", topic)
            .put("notice", JSONObject().put("generation", clock().coerceAtLeast(1)).put("change", "connections")))
    }
    fun share(profile: DeviceLinkProfile, peer: DeviceLinkPeer, bytes: ByteArray): DeviceBlobOffer {
        require(profile.meshEnabled && peer in profile.peers)
        require(bytes.size in 1..meshImportMaximumBytes) { "Choose a file or text of up to 32 KiB." }
        refresh(profile)
        val imported = call(profile.seed, "meshProtocolsImport", JSONObject().put("data", Base64.getEncoder().encodeToString(bytes)))
        val hash = imported.getString("hash"); require(deviceLinkHex(hash) && meshNumber(imported, "bytes", 1L..meshImportMaximumBytes.toLong()) == bytes.size.toLong())
        val offer = DeviceBlobOffer.parse(call(profile.seed, "meshProtocolsGrant", JSONObject().put("peerEndpoint", peer.endpointId)
            .put("hash", hash).put("expiresMs", Math.addExact(clock(), 600_000)).put("transferBudgetBytes", bytes.size.toLong() * 2)))
        try { require(offer.hash == hash && offer.size == bytes.size.toLong()) }
        catch (error: Exception) { call(profile.seed, "meshProtocolsRevoke", JSONObject().put("grantId", offer.grantId)); throw error }
        update(call(profile.seed, "meshProtocolsStatus")); return offer
    }
    fun revoke(seed: String, grant: String) {
        require(deviceLinkHex(grant)); call(seed, "meshProtocolsRevoke", JSONObject().put("grantId", grant))
        update(call(seed, "meshProtocolsStatus"))
    }
    fun beginReceive(profile: DeviceLinkProfile, offer: DeviceBlobOffer): DeviceBlobDownload {
        require(profile.meshEnabled && offer.issuer in profile.peers) { "Link the device that shared this file first." }
        require(offer.expiresAtUnixMs > clock()) { "This file grant has expired." }
        check(downloads.size < 4) { "Wait for an active file transfer to finish." }
        refresh(profile)
        return DeviceBlobDownload(offer, profile.seed, port).also { downloads[it.occurrence] = it }
    }
    fun finishReceive(profile: DeviceLinkProfile, download: DeviceBlobDownload, bytes: ByteArray): ByteArray {
        val valid = downloads.remove(download.occurrence) === download && download.isActive && profile.meshEnabled &&
            profile.seed == owner && download.offer.issuer in profile.peers
        download.invalidate()
        if (!valid) { bytes.fill(0); error("This file transfer was stopped before delivery.") }
        return bytes
    }
    fun closeReceive(download: DeviceBlobDownload) { downloads.remove(download.occurrence); download.invalidate() }
}
