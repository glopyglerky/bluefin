package org.bluefin.android

import kotlinx.coroutines.CompletableDeferred
import org.json.JSONArray
import org.json.JSONObject
import java.io.IOException
import java.util.Base64
import java.util.UUID
import java.util.concurrent.atomic.AtomicBoolean

internal const val peerAudioMaximumBytes = 2L * 1024 * 1024 * 1024
internal const val peerAudioRangeBytes = 60 * 1024
internal const val peerAudioCodeBytes = 8192
internal const val peerAudioMaximumShares = 64
private const val maximumJsonInteger = 9_007_199_254_740_991L
private fun peerInteger(value: JSONObject, key: String, range: LongRange): Long {
    val number = value.get(key)
    require(number is Int || number is Long) { "Invalid local audio record." }
    return (number as Number).toLong().also { require(it in range) }
}

internal data class ImportedAudio(val id: String, val title: String, val format: String,
    val byteLength: Long, val importedAtUnixMs: Long) {
    init {
        require(deviceLinkHex(id) && title.isNotBlank() && title.toByteArray(Charsets.UTF_8).size <= 512 &&
            title.none(Char::isISOControl) && format in setOf("mp3", "aac", "m4a", "flac", "wav", "aiff") &&
            byteLength in 1..peerAudioMaximumBytes && importedAtUnixMs in 0..maximumJsonInteger)
    }
    val mimeType get() = when (format) {
        "mp3" -> "audio/mpeg"; "aac" -> "audio/aac"; "m4a" -> "audio/mp4"
        "flac" -> "audio/flac"; "wav" -> "audio/wav"; else -> "audio/aiff"
    }
    fun json() = JSONObject().put("id", id).put("title", title).put("format", format)
        .put("byteLength", byteLength).put("importedAtUnixMs", importedAtUnixMs).put("source", "user_file_import")
    companion object {
        fun parse(value: JSONObject): ImportedAudio {
            require(value.getString("source") == "user_file_import") { "Only explicitly imported local audio can be shared." }
            return ImportedAudio(value.getString("id"), value.getString("title"), value.getString("format"),
                peerInteger(value, "byteLength", 1..peerAudioMaximumBytes),
                peerInteger(value, "importedAtUnixMs", 0..maximumJsonInteger))
        }
    }
}

internal data class ImportedAudioCatalog(val libraryId: String, val revision: Long, val items: List<ImportedAudio>) {
    init {
        require(deviceLinkHex(libraryId) && revision in 0..maximumJsonInteger && items.size <= 10_000)
        require(items.zipWithNext().all { (a, b) -> a.id < b.id })
    }
    companion object {
        fun parse(value: JSONObject): ImportedAudioCatalog {
            require(peerInteger(value, "version", 1L..1L) == 1L)
            val items = value.getJSONArray("items")
            require(items.length() <= 10_000)
            return ImportedAudioCatalog(value.getString("libraryId"), peerInteger(value, "revision", 0..maximumJsonInteger),
                (0 until items.length()).map { ImportedAudio.parse(items.getJSONObject(it)) })
        }
    }
}

/** BFM1 is the existing Apple/shared-Rust grant envelope. Its address is never a media URL. */
internal class PeerMusicOffer private constructor(val item: ImportedAudio, val issuer: DeviceLinkPeer,
    private val encoded: String, val grantId: String) {
    fun json() = JSONObject(encoded)
    fun share() = json().getJSONObject("share")
    fun grant() = share().getJSONArray("grant_id")
    fun code(): String = ("BFM1-" + Base64.getEncoder().encodeToString(encoded.toByteArray(Charsets.UTF_8)))
        .also { require(it.toByteArray(Charsets.UTF_8).size <= peerAudioCodeBytes) }
    companion object {
        fun parse(value: JSONObject): PeerMusicOffer {
            require(value.toString().toByteArray(Charsets.UTF_8).size <= 6144)
            val item = ImportedAudio.parse(value.getJSONObject("item"))
            val share = value.getJSONObject("share")
            val address = share.getJSONObject("address")
            require(address.getString("service") == "bluefin/peer-media/1") { "This is not a shared song grant." }
            val issuer = DeviceLinkPeer.parse(JSONObject().put("endpoint_id", address.getJSONArray("endpoint_id"))
                .put("certificate_sha256", address.getJSONArray("server_certificate_sha256")))
            val grant = share.getJSONArray("grant_id")
            require(grant.length() == 32)
            val id = (0 until grant.length()).joinToString("") { i ->
                val raw = grant.get(i)
                require(raw is Int || raw is Long)
                val n = (raw as Number).toLong(); require(n in 0..255)
                "%02x".format(n)
            }
            require(id.any { it != '0' })
            return PeerMusicOffer(item, issuer, value.toString(), id).also { it.code() }
        }
        fun decode(raw: String): PeerMusicOffer {
            require(raw.toByteArray(Charsets.UTF_8).size <= peerAudioCodeBytes)
            val code = raw.trim()
            require(code.startsWith("BFM1-"))
            val bytes = Base64.getDecoder().decode(code.removePrefix("BFM1-"))
            try {
                val text = bytes.toString(Charsets.UTF_8)
                require(text.toByteArray(Charsets.UTF_8).contentEquals(bytes))
                return parse(JSONObject(text))
            } finally { bytes.fill(0) }
        }
    }
}

internal interface DevicePeerMusicPort {
    fun catalog(): ImportedAudioCatalog
    fun importAudio(catalog: ImportedAudioCatalog, path: String, title: String): ImportedAudioCatalog
    fun removeAudio(catalog: ImportedAudioCatalog, id: String): ImportedAudioCatalog
    fun share(seed: String, peer: DeviceLinkPeer, catalog: ImportedAudioCatalog, id: String): PeerMusicOffer
    fun open(seed: String, offer: PeerMusicOffer): String
    fun read(handle: String, offset: Long, count: Int): ByteArray
    fun close(handle: String)
    fun revoke(offer: PeerMusicOffer)
    fun revokePeer(seed: String, peer: DeviceLinkPeer)
}

/** App-private roots and the relay allowlist are injected by CoreClient, never by a song code. */
internal class NativeDevicePeerMusicPort(private val call: (String, JSONObject) -> JSONObject) : DevicePeerMusicPort {
    private fun changing(catalog: ImportedAudioCatalog) = JSONObject().put("libraryId", catalog.libraryId)
        .put("expectedRevision", catalog.revision)
    override fun catalog() = ImportedAudioCatalog.parse(call("ownedLibraryList", JSONObject()))
    override fun importAudio(catalog: ImportedAudioCatalog, path: String, title: String) =
        ImportedAudioCatalog.parse(call("ownedLibraryImport", changing(catalog).put("sourcePath", path).put("title", title)).getJSONObject("catalog"))
    override fun removeAudio(catalog: ImportedAudioCatalog, id: String) =
        ImportedAudioCatalog.parse(call("ownedLibraryRemove", changing(catalog).put("itemId", id)))
    override fun share(seed: String, peer: DeviceLinkPeer, catalog: ImportedAudioCatalog, id: String) =
        PeerMusicOffer.parse(call("peerMediaShare", changing(catalog).put("deviceSeed", seed).put("recipient", peer.json())
            .put("itemId", id).put("durationSeconds", 600)))
    override fun open(seed: String, offer: PeerMusicOffer) =
        call("peerMediaOpen", JSONObject().put("deviceSeed", seed).put("share", offer.share())).getString("handle").also {
            require(it.length == 44 && Base64.getDecoder().decode(it).size == 32)
        }
    override fun read(handle: String, offset: Long, count: Int): ByteArray {
        val encoded = call("peerMediaRead", JSONObject().put("handle", handle).put("offset", offset).put("count", count)).getString("bytes")
        require(encoded.length <= ((peerAudioRangeBytes + 2) / 3) * 4)
        return Base64.getDecoder().decode(encoded).also { require(it.size <= count) }
    }
    override fun close(handle: String) { call("peerMediaClose", JSONObject().put("handle", handle)) }
    override fun revoke(offer: PeerMusicOffer) { call("peerMediaRevoke", JSONObject().put("grantId", offer.grant())) }
    override fun revokePeer(seed: String, peer: DeviceLinkPeer) {
        call("peerMediaRevokePeer", JSONObject().put("deviceSeed", seed).put("peer", peer.json()))
    }
}

internal fun devicePeerMusicRequestFields(operation: String, fields: JSONObject): JSONObject {
    val expected = when (operation) {
        "ownedLibraryList" -> emptySet()
        "ownedLibraryImport" -> setOf("libraryId", "expectedRevision", "sourcePath", "title")
        "ownedLibraryRemove" -> setOf("libraryId", "expectedRevision", "itemId")
        "peerMediaShare" -> setOf("libraryId", "expectedRevision", "itemId", "deviceSeed", "recipient", "durationSeconds")
        "peerMediaOpen" -> setOf("deviceSeed", "share")
        "peerMediaRead" -> setOf("handle", "offset", "count")
        "peerMediaClose" -> setOf("handle")
        "peerMediaRevoke" -> setOf("grantId")
        "peerMediaRevokePeer" -> setOf("deviceSeed", "peer")
        else -> error("Unsupported local song operation.")
    }
    require(fields.keys().asSequence().toSet() == expected) { "Shared songs cannot carry account credentials, transport overrides or caller library roots." }
    if ("libraryId" in expected) require(deviceLinkHex(fields.getString("libraryId")))
    if ("expectedRevision" in expected) peerInteger(fields, "expectedRevision", 0..maximumJsonInteger)
    if ("itemId" in expected) require(deviceLinkHex(fields.getString("itemId")))
    if ("deviceSeed" in expected) require(deviceLinkHex(fields.getString("deviceSeed")))
    if ("handle" in expected) require(fields.getString("handle").let { it.length == 44 && Base64.getDecoder().decode(it).size == 32 })
    if (operation == "peerMediaShare") {
        DeviceLinkPeer.parse(fields.getJSONObject("recipient"))
        peerInteger(fields, "durationSeconds", 600L..600L)
    }
    if (operation == "peerMediaRevokePeer") DeviceLinkPeer.parse(fields.getJSONObject("peer"))
    if (operation == "peerMediaRead") {
        val offset = peerInteger(fields, "offset", 0..peerAudioMaximumBytes)
        val count = peerInteger(fields, "count", 1L..peerAudioRangeBytes.toLong())
        require(offset <= peerAudioMaximumBytes - count)
    }
    return JSONObject(fields.toString())
}

internal data class PeerMusicSharing(val peer: DeviceLinkPeer, val offer: PeerMusicOffer, val expiresAtUnixMs: Long)
internal data class DevicePeerMusicView(val shares: List<PeerMusicSharing> = emptyList(), val reading: PeerMusicReader? = null) {
    // Older callers that present one grant can still read it; custody belongs to the complete list.
    val sharing: PeerMusicSharing? get() = shares.firstOrNull()
}

/** One occurrence owns its handle. Native range calls can never fall back to HTTP or an account. */
internal class PeerMusicReader(val peer: DeviceLinkPeer, val offer: PeerMusicOffer, val handle: String,
    private val port: DevicePeerMusicPort, val occurrence: String = UUID.randomUUID().toString()) {
    val closed = CompletableDeferred<Unit>()
    private val active = AtomicBoolean(true)
    val isActive get() = active.get()
    fun invalidate() { active.set(false) }
    fun read(offset: Long, count: Int): ByteArray {
        if (!isActive || offset !in 0 until offer.item.byteLength || count !in 1..peerAudioRangeBytes ||
            count.toLong() > offer.item.byteLength - offset) throw IOException("The shared song is no longer available.")
        val bytes = try { port.read(handle, offset, count) }
        catch (error: Exception) { invalidate(); throw IOException("The shared song is no longer available.", error) }
        if (!isActive || bytes.isEmpty() || bytes.size > count) {
            bytes.fill(0); invalidate(); throw IOException("The shared song ended before the requested range.")
        }
        return bytes
    }
}

/** All mutations are called under DeviceLinkCoordinator's identity/custody mutex. */
internal class DevicePeerMusicResources(private val port: DevicePeerMusicPort, private val clock: () -> Long) {
    private val shares = linkedMapOf<String, PeerMusicSharing>()
    private var reading: PeerMusicReader? = null
    fun view() = DevicePeerMusicView(shares.values.toList(), reading)
    fun catalog() = port.catalog()
    fun importAudio(path: String, title: String) = port.importAudio(port.catalog(), path, title)
    fun removeAudio(id: String): ImportedAudioCatalog {
        val catalog = port.catalog()
        require(catalog.items.any { it.id == id }) { "This imported song changed. Refresh the list." }
        stopMatching { it.offer.item.id == id }
        return port.removeAudio(catalog, id)
    }
    fun share(seed: String, peer: DeviceLinkPeer, id: String): PeerMusicSharing {
        val now = clock()
        stopMatching { it.expiresAtUnixMs <= now }
        check(shares.size < peerAudioMaximumShares) { "Stop an active song share before creating another." }
        val catalog = port.catalog()
        val track = catalog.items.singleOrNull { it.id == id } ?: error("This imported song changed. Refresh the list.")
        val started = clock()
        val offer = port.share(seed, peer, catalog, id)
        check(offer.grantId !in shares) { "The native core returned a song grant that is already active." }
        // Hold the exact grant before validating its presentation, so a rejected reply can still be revoked.
        val active = PeerMusicSharing(peer, offer, started + 600_000)
        shares[offer.grantId] = active
        if (offer.item != track) {
            stopSharing(offer.grantId)
            error("The shared song does not match the selected local file.")
        }
        return active
    }
    fun open(seed: String, peer: DeviceLinkPeer, offer: PeerMusicOffer): PeerMusicReader {
        require(peer == offer.issuer)
        check(reading == null) { "Close the previous shared song first." }
        return PeerMusicReader(peer, offer, port.open(seed, offer), port).also { reading = it }
    }
    fun stopSharing(grantId: String) {
        shares[grantId]?.let { current ->
            port.revoke(current.offer); shares.remove(grantId)
        }
    }
    private fun stopMatching(matches: (PeerMusicSharing) -> Boolean) {
        var failure: Exception? = null
        for (active in shares.values.filter(matches)) {
            try { stopSharing(active.offer.grantId) }
            catch (error: Exception) { if (failure == null) failure = error }
        }
        failure?.let { throw it }
    }
    fun close(handle: String) {
        reading?.takeIf { it.handle == handle }?.let { current ->
            current.invalidate() // Prevent late range delivery even when cleanup needs a retry.
            port.close(current.handle); reading = null; current.closed.complete(Unit)
        }
    }
    fun forget(seed: String, peer: DeviceLinkPeer) {
        val reader = reading?.takeIf { it.peer == peer }
        reader?.invalidate()
        // One native fence covers every grant and reader for this installation/peer,
        // including resources whose acquisition reply was interrupted.
        port.revokePeer(seed, peer)
        shares.entries.removeAll { it.value.peer == peer }
        if (reader != null) {
            reading = null
            reader.closed.complete(Unit)
        }
    }
}
