package org.bluefin.android

import java.io.InputStream
import java.util.Base64
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import org.json.JSONArray
import org.json.JSONObject

private const val connectedDeviceMaximumBlob = 4 * 1024 * 1024
internal const val connectedDeviceMaximumImport = 32768
private fun connectedHex(value: String) = value.matches(Regex("[0-9a-f]{64}"))
private fun connectedString(value: JSONObject, key: String, maximum: Int, empty: Boolean = false): String =
    (value.get(key) as? String)?.also {
        require((empty || it.isNotEmpty()) && it.toByteArray(Charsets.UTF_8).size <= maximum) { "Invalid connected device text." }
    } ?: error("Invalid connected device text.")
private fun connectedNumber(value: JSONObject, key: String, maximum: Long = Long.MAX_VALUE): Long {
    val number = value.get(key); require(number is Int || number is Long) { "Invalid connected device count." }
    return (number as Number).toLong().also { require(it in 0..maximum) { "Invalid connected device count." } }
}
private fun connectedBoolean(value: JSONObject, key: String): Boolean =
    value.get(key) as? Boolean ?: error("Invalid connected device state.")
private fun <T> connectedArray(value: JSONObject, key: String, maximum: Int, read: (Any) -> T): List<T> {
    val array = value.getJSONArray(key); require(array.length() <= maximum) { "Connected device list is too large." }
    return (0 until array.length()).map { read(array.get(it)) }
}
private fun connectedHash(value: JSONObject, key: String): String = connectedString(value, key, 64)
    .also { require(connectedHex(it)) { "Invalid connected device identity." } }
private fun connectedBytes(value: JSONObject, key: String): String {
    val bytes = connectedArray(value, key, 32) {
        require(it is Int || it is Long); (it as Number).toLong().also { n -> require(n in 0..255) }
    }
    require(bytes.size == 32 && bytes.any { it != 0L }) { "Invalid linked device identity." }
    return bytes.joinToString("") { "%02x".format(it) }
}

internal data class ConnectedLibraryPeer(val id: String, val certificate: String) {
    val label get() = "Bluefin · " + id.take(12)
    fun endpoint() = JSONArray((0 until 32).map { id.substring(it * 2, it * 2 + 2).toInt(16) })
    companion object {
        fun parse(value: JSONObject) = ConnectedLibraryPeer(connectedBytes(value, "endpoint_id"), connectedBytes(value, "certificate_sha256"))
    }
}
internal data class ConnectedLibraryGroup(val topic: String, val code: String, val label: String, val peers: List<String>)
internal data class ConnectedLibraryImport(val hash: String, val label: String, val bytes: Long)
internal data class ConnectedLibraryGrant(val grant: String, val code: String, val label: String, val peer: String, val bytes: Long, val expires: Long)
internal data class ConnectedLibraryRoute(val peer: ConnectedLibraryPeer, val phase: String, val error: String?)
internal data class ConnectedLibraryReceived(val hash: String, val sender: String, val size: Int, private val encoded: String) {
    fun bytes(): ByteArray = Base64.getDecoder().decode(encoded).also {
        require(it.size == size && Base64.getEncoder().encodeToString(it) == encoded) { "Invalid verified file encoding." }
    }
}
internal data class ConnectedLibraryProtocols(val running: Boolean, val starting: Boolean, val paused: Boolean,
    val receiving: Boolean, val receivedBytes: Long, val error: String, val groups: List<ConnectedLibraryGroup>,
    val imports: List<ConnectedLibraryImport>, val shares: List<ConnectedLibraryGrant>, val routes: List<ConnectedLibraryRoute>,
    val received: ConnectedLibraryReceived?, val events: List<String>)
internal data class ConnectedLibrarySnapshot(val state: String, val peers: List<ConnectedLibraryPeer>, val issuing: Boolean,
    val code: String?, val expires: Long?, val pendingPhase: String?, val canCancelPending: Boolean, val error: String?,
    val protocols: ConnectedLibraryProtocols) {
    companion object {
        fun parse(value: JSONObject): ConnectedLibrarySnapshot {
            val state = connectedString(value, "state", 32)
            require(state in setOf("unlinked", "linked", "linking", "reconnecting", "expired", "waiting"))
            val peers = connectedArray(value, "peers", 64) { ConnectedLibraryPeer.parse(it as JSONObject) }
            require(peers.distinctBy { it.id }.size == peers.size)
            val saved = peers.map { it.id }.toSet()
            val issuing = connectedBoolean(value, "issuing")
            val phase = if (value.isNull("pendingPhase")) null else connectedString(value, "pendingPhase", 32)
            require(phase == null || phase in setOf("preparing", "confirming", "acknowledging"))
            val cancel = connectedBoolean(value, "canCancelPending"); require(!cancel || phase == "preparing")
            val expires = if (value.isNull("expiresAtUnixMs")) null else connectedNumber(value, "expiresAtUnixMs")
            require(phase == null || expires != null)
            val code = if (value.isNull("code")) null else connectedString(value, "code", 3072).also {
                require(state == "waiting" && issuing && expires != null && it.matches(Regex("MC1-[A-Za-z0-9-]+")))
            }
            val error = if (value.isNull("error")) null else connectedString(value, "error", 4096, true)
            val p = value.getJSONObject("protocols")
            require(connectedNumber(p, "max_import_bytes") == connectedDeviceMaximumImport.toLong())
            val running = connectedBoolean(p, "running"); val starting = connectedBoolean(p, "starting")
            val paused = connectedBoolean(p, "paused"); val receiving = connectedBoolean(p, "receiving")
            val receivedBytes = connectedNumber(p, "received_bytes", connectedDeviceMaximumBlob.toLong())
            connectedBoolean(p, "refresh_required")
            val groups = connectedArray(p, "groups", 32) { entry ->
                val g = entry as JSONObject; val topic = connectedHash(g, "topic")
                val groupCode = connectedString(g, "code", 69); require(groupCode == "BFG1-$topic")
                val members = connectedArray(g, "peers", 64) { it as String }
                require(members.distinct().size == members.size && members.all(saved::contains))
                ConnectedLibraryGroup(topic, groupCode, connectedString(g, "label", 160), members)
            }
            val imports = connectedArray(p, "imports", 128) { entry ->
                val item = entry as JSONObject; val bytes = connectedNumber(item, "bytes", connectedDeviceMaximumImport.toLong()); require(bytes > 0)
                ConnectedLibraryImport(connectedHash(item, "hash"), connectedString(item, "label", 160), bytes)
            }
            val shares = connectedArray(p, "shares", 1024) { entry ->
                val grant = entry as JSONObject; val peer = connectedHash(grant, "peer"); require(peer in saved)
                val grantCode = connectedString(grant, "code", 8192); require(grantCode.startsWith("BFB1-"))
                ConnectedLibraryGrant(connectedHash(grant, "grant"), grantCode, connectedString(grant, "label", 160), peer,
                    connectedNumber(grant, "bytes", connectedDeviceMaximumBlob.toLong()), connectedNumber(grant, "expires_ms"))
            }
            require(groups.distinctBy { it.topic }.size == groups.size && imports.distinctBy { it.hash }.size == imports.size && shares.distinctBy { it.grant }.size == shares.size)
            val routes = if (p.isNull("status")) emptyList() else {
                val status = p.getJSONObject("status"); require(connectedNumber(status, "max_blob_bytes") == connectedDeviceMaximumBlob.toLong())
                connectedNumber(status, "owned_blobs", 128); connectedNumber(status, "cache_blobs", 128)
                connectedArray(status, "peers", 64) { entry ->
                    val route = entry as JSONObject; val peer = ConnectedLibraryPeer.parse(route.getJSONObject("route").getJSONObject("peer")); require(peer in peers)
                    val phase = connectedString(route, "phase", 32); require(phase in setOf("idle", "connecting", "connected", "retrying"))
                    connectedNumber(route, "observed_ms")
                    ConnectedLibraryRoute(peer, phase, if (route.isNull("last_error")) null else connectedString(route, "last_error", 4096, true))
                }
            }
            val received = if (p.isNull("received")) null else {
                val data = p.getJSONObject("received"); val sender = connectedHash(data, "sender"); require(sender in saved)
                val size = connectedNumber(data, "bytes", connectedDeviceMaximumBlob.toLong()).toInt()
                val encoded = connectedString(data, "data", ((size + 2) / 3) * 4, true)
                require(encoded.length == ((size + 2) / 3) * 4)
                ConnectedLibraryReceived(connectedHash(data, "hash"), sender, size, encoded).also { it.bytes().fill(0) }
            }
            val events = connectedArray(p, "events", 256) { entry ->
                val event = entry as JSONObject; connectedNumber(event, "sequence")
                when (connectedString(event.getJSONObject("event"), "kind", 64)) {
                    "notice" -> "A linked device reported a group change."
                    "neighbor_up" -> "A group connection is available."
                    "neighbor_down" -> "A group connection is reconnecting."
                    "lagged" -> "Current group state was refreshed."
                    else -> "A saved connection changed."
                }
            }
            return ConnectedLibrarySnapshot(state, peers, issuing, code, expires, phase, cancel, error,
                ConnectedLibraryProtocols(running, starting, paused, receiving, receivedBytes, connectedString(p, "error", 4096, true), groups, imports, shares, routes, received, events))
        }
    }
}

/** The closures capture one exact admitted account. This owner never acquires keys. */
internal class ConnectedLibraryOwner(private val current: () -> Boolean,
    private val request: suspend (JSONObject) -> JSONObject) {
    private val operation = Mutex()
    private var attached = true
    val isCurrent get() = attached && current()
    var snapshot: ConnectedLibrarySnapshot? = null; private set
    var problem: String? = null; private set
    fun retire() { attached = false; snapshot = null; problem = null }
    suspend fun send(action: String, fields: JSONObject = JSONObject()) {
        if (!isCurrent || !operation.tryLock()) return
        try {
            currentCoroutineContext().ensureActive()
            val body = JSONObject(fields.toString()).put("action", action)
            require(body.toString().toByteArray(Charsets.UTF_8).size <= 60_000) { "Connected device request is too large." }
            val result = ConnectedLibrarySnapshot.parse(request(body))
            currentCoroutineContext().ensureActive()
            if (isCurrent) { snapshot = result; problem = null }
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (error: Exception) {
            if (isCurrent) {
                problem = (error.message ?: "The connected device operation failed.").take(4096)
                if (action != "status") {
                    try {
                        val recovered = ConnectedLibrarySnapshot.parse(request(JSONObject().put("action", "status")))
                        if (isCurrent) snapshot = recovered
                    } catch (cancelled: CancellationException) { throw cancelled }
                    catch (_: Exception) { /* Preserve the original error and saved server request. */ }
                }
            }
        } finally { operation.unlock() }
    }
    suspend fun protocol(action: String, fields: JSONObject = JSONObject()) =
        send("protocols", JSONObject().put("command", JSONObject(fields.toString()).put("action", action)))
    suspend fun importData(bytes: ByteArray, label: String) {
        if (!isCurrent) return
        require(bytes.size in 1..connectedDeviceMaximumImport && label.isNotBlank() && label.toByteArray(Charsets.UTF_8).size <= 160)
        protocol("import", JSONObject().put("label", label).put("data", Base64.getEncoder().encodeToString(bytes)))
    }
}

internal fun readConnectedLibraryInput(maximum: Int = connectedDeviceMaximumImport, open: () -> InputStream): ByteArray = open().use { input ->
    require(maximum in 1..8 * 1024 * 1024)
    val bytes = ByteArray(maximum + 1); var count = 0
    try {
        while (count < bytes.size) {
            val read = input.read(bytes, count, bytes.size - count)
            if (read < 0) break
            require(read > 0) { "The selected file could not be read." }
            count += read
        }
        require(count in 1..maximum) { "The selected file exceeds its size limit or is empty." }
        bytes.copyOf(count)
    } finally { bytes.fill(0) }
}
