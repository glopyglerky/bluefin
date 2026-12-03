package org.bluefin.android

import org.json.JSONArray
import org.json.JSONObject
import java.net.InetAddress
import java.net.URI

internal const val deviceLinkMaximumPeers = 64
internal fun deviceLinkHex(value: String) = value.matches(Regex("[0-9a-f]{64}"))
internal fun deviceLinkRequestId(value: String) = value.matches(Regex("[0-9a-f]{32}")) && value.any { it != '0' }
private fun deviceLinkFields(value: JSONObject, expected: Set<String>) {
    require(value.keys().asSequence().toSet() == expected) { "Protected device link state is invalid." }
}
private fun deviceLinkOptional(value: JSONObject, key: String): JSONObject? =
    if (value.isNull(key)) null else value.getJSONObject(key)
private fun deviceLinkCode(value: String) = value.isNotBlank() && meshTextFits(value) && value.none(Char::isISOControl)
private fun deviceLinkBytes(value: JSONArray): String {
    require(value.length() == 32) { "The linked device identity is invalid." }
    return (0 until value.length()).joinToString("") { index ->
        val byte = value.get(index)
        require(byte is Int || byte is Long)
        val number = byte as Number
        require(number.toLong() in 0..255)
        "%02x".format(number.toInt())
    }
}
private fun deviceLinkArray(hex: String): JSONArray {
    require(deviceLinkHex(hex))
    return JSONArray((0 until 32).map { hex.substring(it * 2, it * 2 + 2).toInt(16) })
}

/** A pinned peer identity, never a library account, URL, token or media grant. */
internal data class DeviceLinkPeer(val endpointId: String, val certificateSha256: String) {
    init { require(deviceLinkHex(endpointId) && deviceLinkHex(certificateSha256)) }
    val label get() = "Bluefin device " + endpointId.take(8)
    fun json() = JSONObject().put("endpoint_id", deviceLinkArray(endpointId))
        .put("certificate_sha256", deviceLinkArray(certificateSha256))
    companion object {
        fun parse(value: JSONObject): DeviceLinkPeer {
            deviceLinkFields(value, setOf("endpoint_id", "certificate_sha256"))
            return DeviceLinkPeer(deviceLinkBytes(value.getJSONArray("endpoint_id")),
                deviceLinkBytes(value.getJSONArray("certificate_sha256")))
        }
    }
}

/** Routes become durable only alongside the exact confirmed peer receipt. */
internal data class DevicePeerRoute(val peer: DeviceLinkPeer, val relayUrls: List<String> = emptyList(),
    val directAddresses: List<String> = emptyList()) {
    init {
        require(relayUrls.size <= 2 && relayUrls == relayUrls.distinct().sorted())
        relayUrls.forEach { value ->
            val uri = URI(value)
            require(value.length <= 512 && uri.scheme == "https" && uri.host != null &&
                uri.rawUserInfo == null && uri.rawQuery == null && uri.rawFragment == null &&
                uri.path in listOf("", "/") && uri.port in -1..65535)
        }
        require(directAddresses.size <= 4 && directAddresses.distinct().size == directAddresses.size)
        directAddresses.forEach { value ->
            val parts = Regex("(?:([0-9]+(?:\\.[0-9]+){3})|\\[([0-9A-Fa-f:.]+)\\]):([0-9]{1,5})").matchEntire(value)
            require(parts != null && parts.groupValues[3].toInt() in 1..65535)
            val ipv4 = parts.groupValues[1]
            if (ipv4.isNotEmpty()) require(ipv4.split('.').all { it.toIntOrNull() in 0..255 })
            val host = ipv4.ifEmpty { parts.groupValues[2].also { require(':' in it) } }
            // The syntax above admits numeric literals only, so this cannot do DNS.
            val address = InetAddress.getByName(host)
            require(!address.isAnyLocalAddress && !address.isMulticastAddress)
        }
    }
    fun json() = JSONObject().put("peer", peer.json()).put("relay_urls", JSONArray(relayUrls))
        .put("direct_addresses", JSONArray(directAddresses))
    companion object {
        fun parse(value: JSONObject): DevicePeerRoute {
            deviceLinkFields(value, setOf("peer", "relay_urls", "direct_addresses"))
            fun strings(key: String, maximum: Int): List<String> {
                val array = value.getJSONArray(key); require(array.length() <= maximum)
                return (0 until array.length()).map(array::getString)
            }
            return DevicePeerRoute(DeviceLinkPeer.parse(value.getJSONObject("peer")), strings("relay_urls", 2), strings("direct_addresses", 4))
        }
        fun confirmedAddress(value: JSONObject): DevicePeerRoute {
            deviceLinkFields(value, setOf("endpoint_id", "server_certificate_sha256", "service", "relay_urls", "direct_addresses"))
            require(value.getString("service") == "bluefin/device-link/2")
            return parse(JSONObject().put("peer", JSONObject().put("endpoint_id", value.getJSONArray("endpoint_id"))
                .put("certificate_sha256", value.getJSONArray("server_certificate_sha256")))
                .put("relay_urls", value.getJSONArray("relay_urls")).put("direct_addresses", value.getJSONArray("direct_addresses")))
        }
    }
}

internal data class DeviceLinkInvite(val code: String, val link: String, val handle: String, val expiresAtUnixMs: Long) {
    init {
        require(deviceLinkCode(code) && link == "bluefin://connect/" + code && meshTextFits(link))
        require(deviceLinkHex(handle) && expiresAtUnixMs > 0)
    }
    fun json() = JSONObject().put("code", code).put("link", link).put("handle", handle)
        .put("expiresAtUnixMs", expiresAtUnixMs).put("singleUse", true).put("intent", "deviceLink")
    companion object {
        fun parse(value: JSONObject): DeviceLinkInvite {
            require(value.getBoolean("singleUse") && value.getString("intent") == "deviceLink")
            val expiry = value.get("expiresAtUnixMs")
            require(expiry is Int || expiry is Long)
            return DeviceLinkInvite(value.getString("code"), value.getString("link"), value.getString("handle"),
                (expiry as Number).toLong())
        }
    }
}

/** Issuance is identified before network work, so retries cannot rotate a displayed code. */
internal data class DeviceLinkOutgoing(val requestId: String, val invite: DeviceLinkInvite? = null,
    val closing: Boolean = false, val peer: DeviceLinkPeer? = null) {
    init { require(deviceLinkRequestId(requestId)) }
    fun json() = JSONObject().put("requestId", requestId).put("invite", invite?.json() ?: JSONObject.NULL)
        .put("closing", closing).put("peer", peer?.json() ?: JSONObject.NULL)
    companion object {
        fun parse(value: JSONObject): DeviceLinkOutgoing {
            deviceLinkFields(value, setOf("requestId", "invite", "closing", "peer"))
            return DeviceLinkOutgoing(value.getString("requestId"), deviceLinkOptional(value, "invite")?.let(DeviceLinkInvite::parse),
                value.getBoolean("closing"), deviceLinkOptional(value, "peer")?.let(DeviceLinkPeer::parse))
        }
    }
}
/** The exact claim and its returned peer stay protected until the final acknowledgement is settled. */
internal data class DeviceLinkIncoming(val requestId: String, val code: String,
    val phase: String = "preparing", val peer: DeviceLinkPeer? = null, val expired: Boolean = false) {
    init {
        require(deviceLinkRequestId(requestId) && deviceLinkCode(code))
        require(phase in setOf("preparing", "confirming", "acknowledging"))
        require((phase == "preparing") == (peer == null))
        require(!expired || phase != "acknowledging")
    }
    fun json() = JSONObject().put("requestId", requestId).put("code", code).put("phase", phase)
        .put("peer", peer?.json() ?: JSONObject.NULL).put("expired", expired)
    companion object {
        fun parse(value: JSONObject): DeviceLinkIncoming {
            deviceLinkFields(value, setOf("requestId", "code", "phase", "peer", "expired"))
            return DeviceLinkIncoming(value.getString("requestId"), value.getString("code"),
                value.getString("phase"), deviceLinkOptional(value, "peer")?.let(DeviceLinkPeer::parse),
                value.getBoolean("expired"))
        }
    }
}
internal data class DeviceLinkProfile(val seed: String, val peers: List<DeviceLinkPeer> = emptyList(),
    val outgoing: DeviceLinkOutgoing? = null, val incoming: DeviceLinkIncoming? = null,
    val meshGroups: List<DeviceMeshGroup> = emptyList(), val meshEnabled: Boolean = true,
    val peerRoutes: List<DevicePeerRoute> = emptyList()) {
    init {
        require(deviceLinkHex(seed))
        require(peers.size <= deviceLinkMaximumPeers && peers.map { it.endpointId }.distinct().size == peers.size)
        require(peerRoutes.size <= deviceLinkMaximumPeers && peerRoutes.map { it.peer.endpointId }.distinct().size == peerRoutes.size &&
            peerRoutes.all { it.peer in peers })
        require(meshGroups.size <= meshMaximumGroups && meshGroups.map { it.topic }.distinct().size == meshGroups.size)
        require(meshGroups.all { group -> group.peerEndpoints.all { endpoint -> peers.any { it.endpointId == endpoint } } })
        listOfNotNull(outgoing?.peer, incoming?.takeIf { it.phase == "acknowledging" }?.peer).forEach { candidate ->
            require(peers.any { it == candidate }) { "The peer receipt must be stored before acknowledgement." }
        }
    }
    fun remember(peer: DeviceLinkPeer, route: DevicePeerRoute? = null): DeviceLinkProfile {
        val existing = peers.firstOrNull { it.endpointId == peer.endpointId }
        require(existing == null || existing == peer) { "This device has a different saved identity. Keep the existing link and verify the devices." }
        require(route == null || route.peer == peer) { "The confirmed route belongs to a different device." }
        if (existing == null) require(peers.size < deviceLinkMaximumPeers) { "Remove an old device link before adding another." }
        return copy(peers = if (existing == null) peers + peer else peers,
            peerRoutes = if (route == null) peerRoutes else peerRoutes.filterNot { it.peer.endpointId == peer.endpointId } + route)
    }
    fun json() = JSONObject().put("schema", 1).put("seed", seed)
        .put("peers", JSONArray(peers.map(DeviceLinkPeer::json)))
        .put("outgoing", outgoing?.json() ?: JSONObject.NULL).put("incoming", incoming?.json() ?: JSONObject.NULL)
        .put("meshGroups", JSONArray(meshGroups.map(DeviceMeshGroup::json))).put("meshEnabled", meshEnabled)
        .put("peerRoutes", JSONArray(peerRoutes.map(DevicePeerRoute::json)))
    companion object {
        fun parse(value: JSONObject): DeviceLinkProfile {
            val required = setOf("schema", "seed", "peers", "outgoing", "incoming")
            val keys = value.keys().asSequence().toSet()
            require(keys.containsAll(required) && keys.all { it in required || it in setOf("meshGroups", "meshEnabled", "peerRoutes") })
            require(value.get("schema") == 1)
            val peers = value.getJSONArray("peers"); require(peers.length() <= deviceLinkMaximumPeers)
            val groups = if (value.has("meshGroups")) value.getJSONArray("meshGroups") else JSONArray()
            require(groups.length() <= meshMaximumGroups)
            if (value.has("meshEnabled")) require(value.get("meshEnabled") is Boolean)
            val routes = if (value.has("peerRoutes")) value.getJSONArray("peerRoutes") else JSONArray()
            require(routes.length() <= deviceLinkMaximumPeers)
            return DeviceLinkProfile(value.getString("seed"), (0 until peers.length()).map { DeviceLinkPeer.parse(peers.getJSONObject(it)) },
                deviceLinkOptional(value, "outgoing")?.let(DeviceLinkOutgoing::parse),
                deviceLinkOptional(value, "incoming")?.let(DeviceLinkIncoming::parse),
                (0 until groups.length()).map { DeviceMeshGroup.parse(groups.getJSONObject(it)) },
                if (value.has("meshEnabled")) value.getBoolean("meshEnabled") else true,
                (0 until routes.length()).map { DevicePeerRoute.parse(routes.getJSONObject(it)) })
        }
    }
}
internal data class DeviceLinkSnapshot(val revision: Long, val profile: DeviceLinkProfile?)

/** Reuses the existing encrypted, fsynced CAS journal in a separate device-only namespace. */
internal class DeviceLinkLedger(private val store: MeshStore) {
    fun load(): DeviceLinkSnapshot {
        val record = store.load()
        require(record.session == null) { "Standalone device links cannot contain an account session." }
        return DeviceLinkSnapshot(record.revision, record.journal?.let { DeviceLinkProfile.parse(JSONObject(it)) })
    }
    fun save(expected: DeviceLinkSnapshot, profile: DeviceLinkProfile): DeviceLinkSnapshot {
        val checked = DeviceLinkProfile.parse(profile.json())
        val committed = store.compareAndSet(expected.revision, checked.json().toString(), null)
        val result = DeviceLinkSnapshot(committed.revision,
            committed.journal?.let { DeviceLinkProfile.parse(JSONObject(it)) })
        check(committed.revision == Math.addExact(expected.revision, 1) && committed.session == null && result.profile == checked) { "The device link commit could not be confirmed." }
        return result
    }
}

internal data class DeviceLinkInspection(val code: String, val service: String, val expiresAtUnixMs: Long) {
    val isDeviceLink get() = service == "bluefin/device-link/2"
    companion object {
        fun parse(value: JSONObject): DeviceLinkInspection {
            val service = value.getString("service")
            require(service in setOf("bluefin/device-link/2", "bluefin/connect/1"))
            val code = value.getString("code"); require(deviceLinkCode(code))
            require(value.getString("link") == "bluefin://connect/" + code && value.getBoolean("singleUse"))
            if (service == "bluefin/device-link/2") require(!value.getBoolean("accountLinked"))
            val expiry = value.get("expiresAtUnixMs"); require(expiry is Int || expiry is Long)
            val expires = (expiry as Number).toLong(); require(expires > 0)
            return DeviceLinkInspection(code, service, expires)
        }
    }
}
