package org.bluefin.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.net.URI
import java.security.MessageDigest

internal data class LocalMusicLease(val account: Account, val generation: Long, val context: String)
internal fun localMusicContext(owner: Account): String {
    val installation = MessageDigest.getInstance("SHA-256").digest(owner.deviceId.toByteArray(Charsets.UTF_8))
        .joinToString("") { "%02x".format(it) }
    return "android-music:" + owner.scope + ":" + installation
}
internal fun localMusicEnvelope(operation: String, fields: JSONObject): JSONObject {
    val allowed = when (operation) {
        "musicLibraryReplace" -> setOf("context", "observations")
        "musicLibraryPage" -> setOf("context", "revision", "kind", "offset", "limit")
        "musicLibrarySearch" -> setOf("context", "revision", "query", "offset", "limit")
        "musicLibraryRecommend" -> setOf("context", "revision", "signals", "nowDay", "limit")
        "musicLibraryClear" -> setOf("context")
        else -> error("Unsupported local music operation.")
    }
    require(fields.keys().asSequence().all { it in allowed }) { "Local music requests cannot carry account credentials." }
    val copy = JSONObject(fields.toString()).put("operation", operation)
    val limit = if (operation == "musicLibraryReplace") 8 * 1024 * 1024 else 65536
    require(copy.toString().toByteArray(Charsets.UTF_8).size <= limit) { "The local music request exceeds its limit." }
    return copy
}

/** A public navigation address only. Native account and provider credentials never enter it. */
internal fun musicServicesAddress(server: String): String? = runCatching {
    require(server.length <= 4096 && server.none { it.isISOControl() || it == '\\' })
    val base = URI(server)
    require(base.scheme == "https" && !base.host.isNullOrBlank() && base.userInfo == null)
    require(base.rawQuery == null && base.rawFragment == null && base.port in -1..65535)
    val path = base.rawPath.orEmpty()
    require(base.normalize().rawPath == path)
    require(!Regex("(?i)%(?:2f|5c|2e)").containsMatchIn(path))
    URI(server.trimEnd('/') + "/web/bluefin/?music-services=1").toASCIIString()
}.getOrNull()

private fun validMusicText(value: String, maximum: Int): Boolean =
    value.isNotBlank() && value.toByteArray(Charsets.UTF_8).size <= maximum && value.none { it.isISOControl() }
private fun musicStrings(value: JSONArray?, maximumCount: Int, maximumBytes: Int): List<String>? {
    if (value == null) return emptyList()
    if (value.length() > maximumCount) return null
    val rows = (0 until value.length()).map { value.opt(it) as? String ?: return null }
    if (rows.any { !validMusicText(it, maximumBytes) }) return null
    return rows.distinctBy { it.trim().lowercase().replace(Regex("\\s+"), " ") }
}
private val musicProviderId = Regex("[A-Za-z0-9._:-]{1,200}")
private val musicBrainzId = Regex("[a-fA-F0-9]{8}-[a-fA-F0-9]{4}-[a-fA-F0-9]{4}-[a-fA-F0-9]{4}-[a-fA-F0-9]{12}")
internal fun musicObservation(item: JSONObject, account: String): JSONObject? {
    val type = item.opt("Type") as? String ?: return null
    val kind = mapOf("Audio" to "track", "MusicAlbum" to "album", "MusicArtist" to "artist", "Playlist" to "playlist")[type] ?: return null
    val id = item.opt("Id") as? String ?: return null
    val title = item.opt("Name") as? String ?: return null
    if (!musicProviderId.matches(id) || !validMusicText(title, 1024)) return null
    if (kind == "playlist" && item.optString("MediaType") != "Audio" && item.optString("PlaylistMediaType") != "Audio") return null
    for (field in listOf("Artists", "ArtistItems", "Genres")) {
        if (item.has(field) && !item.isNull(field) && item.optJSONArray(field) == null) return null
    }
    for (field in listOf("Album", "VersionName")) {
        if (item.has(field) && !item.isNull(field) && item.opt(field) !is String) return null
    }
    val artistRows = item.optJSONArray("Artists") ?: item.optJSONArray("ArtistItems")?.let { rows ->
        JSONArray().also { array -> (0 until rows.length()).forEach { array.put(rows.optJSONObject(it)?.optString("Name")) } }
    }
    val artists = if (kind == "artist") emptyList() else musicStrings(artistRows, 16, 512) ?: return null
    val genres = musicStrings(item.optJSONArray("Genres"), 32, 128) ?: return null
    if (item.has("ProviderIds") && !item.isNull("ProviderIds") && item.optJSONObject("ProviderIds") == null) return null
    val identifiers = item.optJSONObject("ProviderIds") ?: JSONObject()
    val ids = identifiers.keys().asSequence().mapNotNull { key -> (identifiers.opt(key) as? String)?.let { key.lowercase() to it } }.toMap()
    val allowed = when (kind) {
        "artist" -> listOf("musicbrainzArtist" to "musicbrainzartist")
        "album" -> listOf("musicbrainzRelease" to "musicbrainzalbum", "musicbrainzReleaseGroup" to "musicbrainzreleasegroup")
        "track" -> listOf("musicbrainzRecording" to "musicbrainzrecording")
        else -> emptyList()
    }
    val identities = JSONArray()
    allowed.forEach { (namespace, key) -> ids[key]?.takeIf { musicBrainzId.matches(it) }?.let {
        identities.put(JSONObject().put("namespace", namespace).put("id", it.lowercase()))
    } }
    ids["applemusic"]?.takeIf {
        if (kind == "playlist") Regex("pl\\.[A-Za-z0-9.-]{1,180}").matches(it) else Regex("[1-9][0-9]{0,19}").matches(it)
    }?.let { identities.put(JSONObject().put("namespace", "appleMusicCatalog").put("id", it)) }
    val observation = JSONObject().put("kind", kind)
        .put("source", JSONObject().put("provider", "personalLibrary").put("account", account).put("id", "$type:$id"))
        .put("title", title).put("artists", JSONArray(artists)).put("identities", identities).put("genres", JSONArray(genres))
        .put("available", !item.optBoolean("IsMissing") && !item.optBoolean("IsPlaceHolder"))
    if (kind == "track") {
        item.optString("Album").takeIf { it.isNotBlank() }?.let {
            if (!validMusicText(it, 1024)) return null
            observation.put("album", it)
        }
        ids["isrc"]?.takeIf { it.isNotBlank() }?.let {
            val code = it.replace("-", "").uppercase()
            if (!Regex("[A-Z]{2}[A-Z0-9]{3}[0-9]{7}").matches(code)) return null
            observation.put("isrc", code)
        }
        if (item.has("RunTimeTicks") && !item.isNull("RunTimeTicks") && item.opt("RunTimeTicks") !is Number) return null
        val ticks = item.optLong("RunTimeTicks")
        if (ticks > 0) {
            val duration = ticks / 10000
            if (duration !in 1L..86400000L) return null
            observation.put("durationMs", duration)
        }
        (item.opt("IsExplicit") as? Boolean)?.let { observation.put("explicit", it) }
    }
    if (item.has("ProductionYear") && !item.isNull("ProductionYear")) {
        if (item.opt("ProductionYear") !is Number) return null
        val year = item.optInt("ProductionYear")
        if (year != 0) {
            if (year !in 1..9999) return null
            observation.put("year", year)
        }
    }
    item.optString("VersionName").takeIf { it.isNotBlank() }?.let {
        if (!validMusicText(it, 1024)) return null
        observation.put("version", it)
    }
    return observation
}

internal data class UnifiedMusicRow(val id: String, val kind: String, val title: String, val subtitle: String,
    val sources: List<String>, val available: Boolean)
private fun musicRows(value: JSONObject, account: String): List<UnifiedMusicRow> {
    val rows = value.getJSONArray("items")
    require(rows.length() <= 100)
    return (0 until rows.length()).map { index ->
        val row = rows.getJSONObject(index)
        val sources = row.getJSONArray("sources")
        val own = (0 until sources.length()).mapNotNull { at ->
            val source = sources.getJSONObject(at)
            source.optString("id").takeIf { source.optString("provider") == "personalLibrary" && source.optString("account") == account }
        }
        val artists = row.optJSONArray("artists") ?: JSONArray()
        val detail = mutableListOf<String>()
        if (artists.length() > 0) detail += (0 until artists.length()).joinToString(", ") { artists.getString(it) }
        row.optString("album").takeIf { !row.isNull("album") && it.isNotBlank() }?.let { detail += it }
        row.optInt("year").takeIf { it > 0 }?.let { detail += it.toString() }
        row.optString("variant").takeIf { !row.isNull("variant") && it.isNotBlank() }?.let { detail += it }
        UnifiedMusicRow(row.getString("id"), row.getString("kind"), row.getString("title"),
            detail.joinToString(" · "), own, row.optBoolean("available"))
    }
}

/** One view owner; source requests and local projection calls have independent cancellation epochs. */
internal class AndroidMusicLibrary(private val core: CoreClient, val owner: Account, private val scope: CoroutineScope) {
    var rows by mutableStateOf<List<UnifiedMusicRow>>(emptyList()); private set
    var query by mutableStateOf(""); private set
    var kind by mutableStateOf(""); private set
    var counts by mutableStateOf(""); private set
    var message by mutableStateOf<String?>(null); private set
    var busy by mutableStateOf(false); private set
    var indexed by mutableStateOf(0); private set
    var skipped by mutableStateOf(0); private set
    var total by mutableStateOf(0); private set
    var offset by mutableStateOf(0); private set
    var hasMoreResults by mutableStateOf(false); private set
    var sourceTotal by mutableStateOf<Int?>(null); private set
    var sourceOffset by mutableStateOf(0); private set
    var conflicts by mutableStateOf(0); private set
    var revision by mutableStateOf<String?>(null); private set
    @Volatile private var generation = 0
    @Volatile private var queryGeneration = 0
    @Volatile private var active = false
    @Volatile private var retired = false
    private var job: Job? = null
    private var queryJob: Job? = null
    private var lease: LocalMusicLease? = null
    private var observations = linkedMapOf<String, JSONObject>()
    private var resources = linkedMapOf<String, LibraryItem>()
    val incomplete get() = sourceTotal == null || sourceOffset < (sourceTotal ?: 0)
    val atLimit get() = incomplete && (sourceOffset >= 10000 || observations.size >= 10000)
    private fun current(epoch: Int) = !retired && active && generation == epoch && core.account == owner
    private fun checkCurrent(epoch: Int) { if (!current(epoch)) throw CancellationException("Music view changed") }
    fun resume() {
        if (retired) return
        active = true
        if (revision == null || incomplete && message == null) load()
    }
    fun pause() {
        active = false; generation++; queryGeneration++
        job?.cancel(); queryJob?.cancel(); busy = false
    }
    fun retire() {
        if (retired) return
        pause(); retired = true
        val captured = lease; lease = null
        observations.clear(); resources.clear(); rows = emptyList(); revision = null
        if (captured != null) scope.launch(start = CoroutineStart.UNDISPATCHED) {
            withContext(NonCancellable) { runCatching { core.releaseLocalMusic(captured) } }
        }
    }
    fun load(refresh: Boolean = false) {
        if (busy || retired || !active) return
        val epoch = ++generation
        if (refresh) {
            observations.clear(); resources.clear(); rows = emptyList(); revision = null
            sourceOffset = 0; sourceTotal = null; indexed = 0; skipped = 0; offset = 0
        }
        message = null; busy = true
        job = scope.launch {
            try {
                if (lease == null) {
                    val claimed = core.acquireLocalMusic(owner)
                    if (!current(epoch)) {
                        withContext(NonCancellable) { core.releaseLocalMusic(claimed) }
                        throw CancellationException("Music view changed")
                    }
                    lease = claimed
                }
                val own = checkNotNull(lease)
                do {
                    checkCurrent(epoch)
                    if (sourceOffset >= 10000 || observations.size >= 10000) break
                    val start = sourceOffset
                    val page = core.callOwned(owner, "items", JSONObject().put("includeItemTypes", "Audio,MusicAlbum,MusicArtist,Playlist")
                        .put("musicLibraryFields", true).put("startIndex", start).put("limit", 100)
                        .put("sortBy", "SortName").put("sortOrder", "Ascending"))
                    checkCurrent(epoch)
                    val raw = page.getJSONArray("Items")
                    val all = page.getInt("TotalRecordCount")
                    require(raw.length() <= 100 && all >= 0 && (raw.length() > 0 || start >= all)) { "The server returned an incomplete music page." }
                    val batch = withContext(Dispatchers.Default) {
                        (0 until raw.length()).mapNotNull { at ->
                            val value = raw.getJSONObject(at)
                            musicObservation(value, owner.scope)?.let { it to LibraryItem.parse(value) }
                        }
                    }
                    checkCurrent(epoch)
                    val staged = LinkedHashMap(observations)
                    val originals = LinkedHashMap(resources)
                    for ((observation, item) in batch) {
                        val source = observation.getJSONObject("source").getString("id")
                        if (staged.size >= 10000 && !staged.containsKey(source)) break
                        staged[source] = observation; originals[source] = item
                    }
                    val payload = withContext(Dispatchers.Default) {
                        JSONObject().put("context", own.context).put("observations", JSONArray(staged.values.toList()))
                    }
                    val replaced = core.localMusicCall(own, "musicLibraryReplace", payload) { current(epoch) }
                    checkCurrent(epoch)
                    val nextRevision = replaced.getString("revision")
                    val summary = replaced.getJSONObject("counts")
                    observations = staged; resources = originals
                    revision = nextRevision; indexed = replaced.getInt("total")
                    skipped += raw.length() - batch.size
                    sourceOffset = start + raw.length(); sourceTotal = all
                    counts = summary.getInt("artists").toString() + " artists · " + summary.getInt("albums") + " albums · " + summary.getInt("tracks") + " songs · " + summary.getInt("playlists") + " playlists"
                    conflicts = replaced.getJSONArray("conflicts").length()
                    queryJob?.cancel(); val view = ++queryGeneration
                    try { read(own, nextRevision, epoch, view) }
                    catch (error: CancellationException) { if (!current(epoch)) throw error }
                    if (!incomplete || atLimit) break
                    delay(80)
                } while (current(epoch))
            } catch (error: CancellationException) { throw error }
            catch (error: Exception) { if (current(epoch)) message = error.message ?: "The music library could not refresh." }
            finally { if (current(epoch)) busy = false }
        }
    }
    private suspend fun read(own: LocalMusicLease, expectedRevision: String, epoch: Int, view: Int) {
        val term = query.trim()
        val request = JSONObject().put("context", own.context).put("revision", expectedRevision).put("offset", offset).put("limit", 100)
        val operation = if (term.isBlank()) {
            if (kind.isNotBlank()) request.put("kind", kind)
            "musicLibraryPage"
        } else { request.put("query", term); "musicLibrarySearch" }
        val value = core.localMusicCall(own, operation, request) { current(epoch) && view == queryGeneration && revision == expectedRevision }
        if (!current(epoch) || view != queryGeneration || revision != expectedRevision) return
        val resultTotal = value.getInt("total")
        require(resultTotal >= 0) { "The local library returned an invalid total." }
        if (offset > 0 && offset >= resultTotal) {
            offset = maxOf(0, ((resultTotal - 1) / 100) * 100)
            read(own, expectedRevision, epoch, view)
            return
        }
        val projected = withContext(Dispatchers.Default) { musicRows(value, owner.scope) }
        if (!current(epoch) || view != queryGeneration || revision != expectedRevision) return
        rows = projected; total = value.getInt("total"); hasMoreResults = value.optBoolean("hasMore")
    }
    private fun show() {
        val own = lease ?: return
        val expected = revision ?: return
        val epoch = generation; val view = ++queryGeneration
        queryJob?.cancel()
        queryJob = scope.launch {
            try { read(own, expected, epoch, view) }
            catch (error: CancellationException) { throw error }
            catch (error: Exception) {
                if (current(epoch) && view == queryGeneration && revision == expected) message = error.message ?: "Local search could not complete."
            }
        }
    }
    fun search(value: String) {
        if (value.toByteArray(Charsets.UTF_8).size > 512) return
        query = value; offset = 0; show()
    }
    fun category(value: String) {
        if (value !in setOf("", "artist", "album", "track", "playlist")) return
        kind = value; query = ""; offset = 0; show()
    }
    fun next() { if (hasMoreResults) { offset += rows.size; show() } }
    fun previous() { offset = maxOf(0, offset - 100); show() }
    fun source(row: UnifiedMusicRow, id: String): LibraryItem? =
        if (active && !retired && core.account == owner && id in row.sources) resources[id] else null
}
