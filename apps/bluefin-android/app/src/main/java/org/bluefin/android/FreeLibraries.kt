package org.bluefin.android

import android.content.Context
import android.content.SharedPreferences
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import org.json.JSONArray
import org.json.JSONObject
import java.net.URI
import java.util.Locale

internal val freeLibrarySourceIds = setOf("blender", "incompetech", "dvids", "ccmixter", "librivox", "loc",
    "commons", "internet-archive", "gutenberg", "radio-browser")
internal fun freeLibraryDefaultEnabled(source: String): Boolean =
    source in freeLibrarySourceIds || isExternalSourceId(source)
private val freeLibraryActions = setOf("play", "download", "openSource", "read", "browse")
private fun libraryText(value: JSONObject, key: String, bound: Int, empty: Boolean = false): String =
    value.getString(key).also {
        require((empty || it.isNotBlank()) && it.length <= bound && it.none(Char::isISOControl)) { "Invalid free library metadata" }
    }
private fun libraryStrings(value: JSONObject, key: String, bound: Int): List<String> {
    val rows = value.getJSONArray(key)
    require(rows.length() <= bound) { "Oversized free library metadata" }
    return (0 until rows.length()).map { rows.getString(it) }.also {
        require(it.distinct().size == it.size) { "Duplicate free library metadata" }
    }
}
internal fun freeLibraryHttps(raw: String, hosts: Set<String>? = null): Boolean = runCatching {
    val uri = URI(raw)
    raw.length <= 2048 && raw.none { it.isISOControl() || it.isWhitespace() } &&
        '\\' !in raw && '%' !in raw && !raw.contains("/../") && !raw.contains("/./") &&
        uri.scheme == "https" && !uri.host.isNullOrBlank() && (hosts == null || uri.host in hosts) &&
        uri.rawUserInfo == null && uri.port == -1 &&
        (uri.rawQuery == null || uri.host == "incompetech.com" && uri.path == "/music/royalty-free/index.html" &&
            uri.rawQuery == "isrc=USUAN1400037") && uri.rawFragment == null
}.getOrDefault(false)
private fun libraryReference(value: JSONObject, key: String, hosts: Set<String>? = null, external: Boolean = false): String =
    libraryText(value, key, 4096).also {
        require(if (external) externalSourceHttps(it) else catalogPublicHttps(it) && (hosts == null || URI(it).host in hosts)) { "Invalid free library source" }
    }
private fun sourceHosts(source: String) = when (source) {
    "blender" -> setOf("peach.blender.org", "durian.blender.org", "video.blender.org")
    "incompetech" -> setOf("incompetech.com")
    "commons" -> setOf("commons.wikimedia.org")
    "internet-archive" -> setOf("archive.org")
    "gutenberg" -> setOf("www.gutenberg.org")
    "radio-browser" -> setOf("www.radio-browser.info")
    "dvids" -> setOf("www.dvidshub.net")
    "ccmixter" -> setOf("ccmixter.org")
    "librivox" -> setOf("librivox.org")
    "loc" -> setOf("www.loc.gov")
    else -> emptySet()
}
private fun libraryCountries(value: JSONObject, key: String): List<String> =
    libraryStrings(value, key, 256).also { rows ->
        require(rows.all { it.matches(Regex("[A-Z]{2}")) }) { "Invalid content country" }
    }
private fun libraryActions(value: JSONObject, external: Boolean = false): Set<String> =
    libraryStrings(value, "permittedActions", 5).toSet().also {
        require(it.isNotEmpty() && freeLibraryActions.containsAll(it)) { "Invalid free library actions" }
    }

data class FreeLibrarySource private constructor(
    val id: String, val title: String, val description: String, val mediaTypes: List<String>,
    val defaultEnabled: Boolean, val requiresAccount: Boolean, val eligible: Boolean, val eligibilityKind: String,
    val allowedCountries: List<String>, val eligibilityReason: String?,
    val permittedActions: Set<String>, val supportsSearch: Boolean
) {
    companion object {
        fun parse(value: JSONObject, external: Boolean = false): FreeLibrarySource {
            val id = libraryText(value, "id", 40)
            require(if (external) isExternalSourceId(id) else id in freeLibrarySourceIds) { "This free library is unavailable" }
            val types = libraryStrings(value, "mediaTypes", freeLibraryKinds.size)
            require(types.isNotEmpty() && types.all { it in freeLibraryKinds })
            val eligibility = value.getJSONObject("eligibility")
            val countries = libraryCountries(eligibility, "allowedCountries")
            require(eligibility.getString("kind") in (if (external) setOf("worldwide", "countries", "publisher") else setOf("worldwide", "countries")))
            require(!value.getBoolean("requiresAccount")) { "A free library unexpectedly requested an account" }
            return FreeLibrarySource(id, libraryText(value, "title", 256), libraryText(value, "description", 2048),
                types, value.getBoolean("defaultEnabled"), false, eligibility.getBoolean("eligible"), eligibility.getString("kind"), countries,
                eligibility.optString("reason").takeIf { it.isNotBlank() && it != "null" }?.take(2048),
                libraryActions(value, external), value.getBoolean("supportsSearch"))
        }
        fun catalog(value: JSONObject): List<FreeLibrarySource> {
            require(value.getInt("schema") == 1)
            val rows = value.getJSONArray("sources")
            require(rows.length() in 1..32)
            return (0 until rows.length()).map { parse(rows.getJSONObject(it)) }.also {
                require(it.map(FreeLibrarySource::id).distinct().size == it.size)
            }
        }
    }
}
data class FreeLibraryArtwork private constructor(
    val url: String, val creator: String, val licenseName: String, val licenseUrl: String,
    val attribution: String, val sourceUrl: String
) {
    companion object {
        fun parse(value: JSONObject, external: Boolean = false, commons: Boolean = false): FreeLibraryArtwork {
            val url = libraryReference(value, "url", external = external)
            require(external || isFreeLibraryArtwork(url) || commons && isCommonsLibraryArtwork(url)) { "Unreviewed free library artwork" }
            return FreeLibraryArtwork(url, libraryText(value, "creator", 8192), libraryText(value, "licenseName", 256),
                libraryReference(value, "licenseUrl", external = external), libraryText(value, "attribution", 16_384),
                libraryReference(value, "sourceUrl", external = external))
        }
    }
}
data class FreeLibraryItem private constructor(
    val sourceId: String, val id: String, val title: String, val kind: String, val creator: String,
    val description: String, val durationSeconds: Double?, val artwork: FreeLibraryArtwork?,
    val sourceUrl: String, val licenseName: String, val licenseUrl: String, val licenseLabel: String,
    val attribution: String, val allowedCountries: List<String>, val permittedActions: Set<String>,
    val hasChildren: Boolean, val catalogCursor: String? = null
) {
    val key get() = "$sourceId/$id"
    val libraryItem get() = LibraryItem(id, title,
        when (kind) { "audio", "audiobook" -> "Audio"; "episode" -> "Episode"; "musicVideo" -> "MusicVideo"; "tvChannel" -> "TvChannel"; "book" -> "Book"; "image" -> "Photo"; else -> "Movie" }, description,
        artworkSources = emptyList())
    companion object {
        fun validId(source: String, id: String): Boolean = validCanonicalLibraryId(source, id)
        fun parse(value: JSONObject, source: String, external: Boolean = false): FreeLibraryItem {
            require(value.getString("sourceId") == source && (if (external) isExternalSourceId(source) else source in freeLibrarySourceIds))
            val id = libraryText(value, "id", 256)
            require(validId(source, id)) { "Invalid free library identity" }
            val kind = libraryText(value, "kind", 20)
            require(kind in freeLibraryKinds)
            val children = value.getBoolean("hasChildren")
            val actions = libraryActions(value, external)
            require(!children || (if (external) id.startsWith("nav-") && "browse" in actions
                else validLibraryParent(source, id) && (source == "librivox" || "browse" in actions)))
            require(id != "dvids-search" || !children && actions == setOf("openSource"))
            val duration = if (value.isNull("durationSeconds")) null else value.getDouble("durationSeconds")
            require(duration == null || duration.isFinite() && duration > 0 && duration <= 2_000_000)
            val license = value.getJSONObject("license")
            return FreeLibraryItem(source, id, libraryText(value, "title", 4096), kind, libraryText(value, "creator", 8192),
                libraryText(value, "description", 8192, true), duration,
                value.optJSONObject("artwork")?.let { FreeLibraryArtwork.parse(it, external, source == "commons" && id != "commons-spring") },
                libraryReference(value, "sourceUrl", if (source == "radio-browser") null else sourceHosts(source), external), libraryText(license, "name", 256),
                libraryReference(license, "url", external = external), libraryText(license, "label", 256),
                libraryText(value, "attribution", 16_384), libraryCountries(value, "allowedCountries"),
                actions, children,
                if (external) externalCatalogCursor(value) else null)
        }
    }
}
data class FreeLibraryPage(val sourceId: String, val items: List<FreeLibraryItem>, val nextCursor: String?) {
    companion object {
        fun parse(value: JSONObject, source: String, parent: String?, external: Boolean = false): FreeLibraryPage {
            require(value.getInt("schema") == 1 && value.getString("sourceId") == source)
            val rows = value.getJSONArray("items")
            require(rows.length() <= freeLibraryPageLimit(source, parent))
            val items = (0 until rows.length()).map { FreeLibraryItem.parse(rows.getJSONObject(it), source, external) }
            require(items.map(FreeLibraryItem::id).distinct().size == items.size)
            if (parent != null) require(validLibraryParent(source, parent) && items.all { !it.hasChildren && libraryParentId(source, it.id) == parent })
            val next = value.optString("nextCursor").takeIf { it.isNotEmpty() && it != "null" }
            require(next == null || (if (external) validExternalCursor(next)
                else freeLibraryCursor(source, parent, next)))
            return FreeLibraryPage(source, items, next)
        }
    }
}
data class FreeLibraryAccess(val masterEnabled: Boolean, val disabledSources: Set<String>,
    val country: String, val revision: Long = 0, val removedItems: Set<String> = emptySet(),
    val customSources: Map<String, ExternalSourceRecord> = emptyMap()) {
    fun enabled(source: String) = (source in freeLibrarySourceIds || source in customSources) && source !in disabledSources
    fun permits(source: String) = masterEnabled && enabled(source) &&
        (source !in setOf("librivox", "dvids", "loc", "gutenberg") || country == "US") &&
        (customSources[source]?.source?.allowedCountries?.let { it.isEmpty() || country in it } != false)
    fun permits(item: FreeLibraryItem) = permits(item.sourceId) && item.key !in removedItems &&
        (item.allowedCountries.isEmpty() || country in item.allowedCountries) &&
        (libraryParentId(item.sourceId, item.id)?.let { item.sourceId + "/" + it !in removedItems } != false)
    fun request(source: String): JSONObject {
        require(permits(source)) { "This free library is turned off or unavailable in the selected country" }
        return JSONObject().put("sourceId", source).put("country", country)
            .put("enabled", enabled(source)).put("freeLibrariesEnabled", masterEnabled)
    }
}
data class FreeLibraryPlayback(val item: FreeLibraryItem, val access: FreeLibraryAccess,
    val occurrence: String = java.util.UUID.randomUUID().toString()) {
    init { require(access.permits(item) && (item.hasChildren && item.kind == "audiobook" ||
        !item.hasChildren && "play" in item.permittedActions)) }
    val audio get() = item.kind in setOf("audio", "audiobook")
    val key get() = item.key + "/" + access.revision + "/" + access.country + "/" + occurrence
}
data class FreeLibraryPlan private constructor(val item: FreeLibraryItem, val streamUrl: String, val mimeType: String?) {
    companion object {
        fun parse(value: JSONObject, selected: FreeLibraryItem, access: FreeLibraryAccess, action: String): FreeLibraryPlan {
            require(value.getInt("schema") == 1 && value.getString("sourceId") == selected.sourceId &&
                value.getString("itemId") == selected.id)
            require(listOf("headers", "token", "server", "account").none(value::has))
            val external = selected.sourceId in access.customSources
            val item = FreeLibraryItem.parse(value.getJSONObject("item"), selected.sourceId, external)
            require(item.id == selected.id && !item.hasChildren && action in item.permittedActions && access.permits(item))
            val stream = libraryReference(value, "streamUrl", external = external)
            val uri = URI(stream)
            val mime = value.optString("mimeType").takeIf { it.isNotEmpty() && it != "null" }
            val permitted = if (external) externalSourceHttps(stream) && item.catalogCursor == selected.catalogCursor
                else dynamicLibraryPlanURL(item, stream, mime, action) || when (item.sourceId) {
                "blender" -> stream == when (item.id) {
                    "sample-bunny" -> "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8"
                    "sintel" -> "https://www.peach.themazzone.com/durian/movies/sintel-1024-surround.mp4"
                    else -> ""
                }
                "librivox" -> item.id.contains("-section-") && uri.host in setOf("archive.org", "www.archive.org") &&
                    uri.path.startsWith("/download/") && uri.path.endsWith(".mp3")
                "gutenberg" -> item.kind == "book" && action in setOf("read", "download") && stream == when (item.id) {
                    "book-11" -> "https://mirrors.xmission.com/gutenberg/1/11/11-0.txt"
                    "book-1342" -> "https://mirrors.xmission.com/gutenberg/1/3/4/1342/1342-0.txt"
                    else -> ""
                }
                "commons" -> item.id == "commons-spring" &&
                    stream == "https://video.blender.org/object-storage/web_videos/3d95fb3d-c866-42c8-9db1-fe82f48ccb95-720.mp4"
                "incompetech" -> item.id == "sample-carefree" &&
                    stream == "https://incompetech.com/music/royalty-free/mp3-royaltyfree/Carefree.mp3"
                "dvids" -> stream == when (item.id) {
                    "sample-citizen-soldiers" -> "https://d34w7g4gy10iej.cloudfront.net/video/2402/DOD_110138423/DOD_110138423.mp4"
                    "sample-m-pact" -> "https://d34w7g4gy10iej.cloudfront.net/video/2510/DOD_111358131/DOD_111358131.mp4"
                    else -> ""
                }
                "loc" -> item.id == "film-2023602025" &&
                    stream == "https://tile.loc.gov/storage-services/service/mbrs/ntscrm/00047382/00047382.mp4"
                else -> false
            }
            require(permitted) { "The free library returned an unexpected media route" }
            if (external && access.customSources[item.sourceId]?.descriptor?.kind == "m3u") {
                require(catalogPublicHttps(stream) && action == "play" && item.permittedActions == setOf("openSource", "play") &&
                    mime in setOf("video/mp4", "audio/mpeg", "audio/aac", "application/vnd.apple.mpegurl"))
            }
            require(if (!external && item.sourceId == "gutenberg") mime == "text/plain"
                else mime == null || externalSourceMime(mime))
            require(action != "play" || mime == null || mime.startsWith("audio/") || mime.startsWith("video/") ||
                mime in setOf("application/vnd.apple.mpegurl", "application/x-mpegurl"))
            return FreeLibraryPlan(item, stream, mime)
        }
    }
}
internal val preloadedFreeLibraryKeys = setOf(
    "blender/sample-bunny", "incompetech/sample-carefree",
    "dvids/sample-citizen-soldiers", "dvids/sample-m-pact")

/** Older installations stored bare sample IDs; new removals always retain source identity. */
internal fun freeLibraryRemovalKeys(saved: Set<String>, legacy: String?): Set<String> {
    val old = legacy.orEmpty().split(',', ';', '\n').map(String::trim).filter(String::isNotEmpty)
    val aliases = preloadedFreeLibraryKeys.associateBy { it.substringAfter('/') }
    return (saved + old.mapNotNull(aliases::get)).filter { key ->
        val parts = key.split('/', limit = 2)
        parts.size == 2 && FreeLibraryItem.validId(parts[0], parts[1])
    }.take(4096).toSet()
}
object FreeLibraryPreferences {
    private const val STORE = "bluefin.free-libraries"
    var storageError by mutableStateOf<String?>(null); private set
    fun stores(context: Context): List<SharedPreferences> = listOf(
        context.getSharedPreferences(STORE, Context.MODE_PRIVATE),
        context.getSharedPreferences("catalog_display", Context.MODE_PRIVATE))
    fun read(context: Context): FreeLibraryAccess {
        return try {
            val stores = stores(context); val values = stores[0]
            val legacy = context.getSharedPreferences("bluefin", Context.MODE_PRIVATE)
            val country = stores[1].getString("country", null)?.uppercase(Locale.ROOT)
                ?.takeIf { it in Locale.getISOCountries() } ?: "unselected"
            val oldRemoved = if (values.contains("removed")) null else legacy.getString("bluefin.samplePack.removed", null)
            val custom = ExternalSourceRecord.saved(values.getString("custom", null))
            FreeLibraryAccess(values.getBoolean("enabled", legacy.getBoolean("bluefin.samplePack.enabled", true)),
                (freeLibrarySourceIds + custom.keys).filter { !values.getBoolean("source.$it", freeLibraryDefaultEnabled(it)) }.toSet(),
                country, values.getLong("revision", 0),
                freeLibraryRemovalKeys(values.getStringSet("removed", emptySet()).orEmpty(), oldRemoved), custom)
        } catch (_: Exception) {
            storageError = "Saved library settings could not be read. Free libraries remain off until you choose a setting."
            FreeLibraryAccess(false, freeLibrarySourceIds, "unselected")
        }
    }
    private fun edit(context: Context, change: (SharedPreferences.Editor) -> Unit) {
        val values = stores(context)[0]
        val previous = runCatching { values.getLong("revision", 0) }.getOrDefault(0)
        val editor = values.edit().putLong("revision", previous + 1)
        change(editor)
        storageError = if (editor.commit()) null else "Library settings could not be saved. Try again before closing Bluefin."
    }
    fun master(context: Context, enabled: Boolean) = edit(context) { it.putBoolean("enabled", enabled) }
    fun source(context: Context, source: String, enabled: Boolean) {
        require(source in freeLibrarySourceIds || source in read(context).customSources)
        edit(context) { it.putBoolean("source.$source", enabled) }
    }
    fun saveExternal(context: Context, record: ExternalSourceRecord) {
        val all = read(context).customSources + (record.source.id to record)
        require(all.size <= 64) { "Remove an unused source before adding another." }
        val encoded = JSONArray().apply { all.values.forEach { put(it.json()) } }.toString()
        require(encoded.toByteArray(Charsets.UTF_8).size <= 1024 * 1024)
        edit(context) { it.putString("custom", encoded).putBoolean("source." + record.source.id, true) }
    }
    fun removeExternal(context: Context, source: String) {
        require(isExternalSourceId(source))
        val all = read(context).customSources - source
        val encoded = JSONArray().apply { all.values.forEach { put(it.json()) } }.toString()
        edit(context) { it.putString("custom", encoded).remove("source." + source) }
    }
    fun remove(context: Context, item: FreeLibraryItem) {
        val removed = read(context).removedItems + item.key
        require(removed.size <= 4096) { "Restore removed titles before removing more." }
        edit(context) { it.putStringSet("removed", removed) }
    }
    fun removeSamplePack(context: Context) {
        val removed = read(context).removedItems + preloadedFreeLibraryKeys
        edit(context) { it.putStringSet("removed", removed) }
    }
    fun restore(context: Context) = edit(context) { it.putStringSet("removed", emptySet()) }
    fun country(context: Context, country: String) {
        require(country == "unselected" || country in Locale.getISOCountries())
        val saved = stores(context)[1].edit().putString("country", if (country == "unselected") "" else country).commit()
        edit(context) {}
        if (!saved) storageError = "The content country could not be saved. Choose it again before closing Bluefin."
    }
}

@Composable internal fun rememberFreeLibraryAccess(): FreeLibraryAccess {
    val context = LocalContext.current
    var access by remember(context) { mutableStateOf(FreeLibraryPreferences.read(context)) }
    DisposableEffect(context) {
        val stores = FreeLibraryPreferences.stores(context)
        val listener = SharedPreferences.OnSharedPreferenceChangeListener { _, _ -> access = FreeLibraryPreferences.read(context) }
        stores.forEach { it.registerOnSharedPreferenceChangeListener(listener) }
        onDispose { stores.forEach { it.unregisterOnSharedPreferenceChangeListener(listener) } }
    }
    return access
}
private suspend fun checkFreeLibraryCurrent(current: () -> Boolean) {
    currentCoroutineContext().ensureActive()
    if (!current()) throw CancellationException("The free library selection changed")
}
suspend fun CoreClient.freeLibrarySources(access: FreeLibraryAccess, current: () -> Boolean): List<FreeLibrarySource> {
    checkFreeLibraryCurrent(current)
    val result = freeLibraryCall("freeLibrarySources", JSONObject().put("country", access.country))
    checkFreeLibraryCurrent(current)
    return FreeLibrarySource.catalog(result) + access.customSources.values.map { record ->
        record.source.copy(eligible = record.source.allowedCountries.isEmpty() || access.country in record.source.allowedCountries)
    }
}
suspend fun CoreClient.freeLibraryBrowse(source: String, access: FreeLibraryAccess, cursor: String? = null,
    query: String? = null, parent: String? = null, current: () -> Boolean): FreeLibraryPage {
    checkFreeLibraryCurrent(current)
    require(query == null || query.toByteArray(Charsets.UTF_8).size <= 120 && query.none(Char::isISOControl))
    require(parent == null || validLibraryParent(source, parent))
    val request = access.request(source)
    cursor?.let { request.put("cursor", it) }; query?.takeIf(String::isNotBlank)?.let { request.put("query", it) }
    parent?.let { request.put("parentItemId", it) }
    val external = access.customSources[source]
    external?.let { request.put("source", it.descriptor.json()) }
    val result = freeLibraryCall(if (external == null) "freeLibraryBrowse" else "externalSourceBrowse", request)
    checkFreeLibraryCurrent(current)
    return FreeLibraryPage.parse(result, source, parent, external != null).let { page ->
        page.copy(items = page.items.filter(access::permits))
    }
}
suspend fun CoreClient.freeLibraryPlan(item: FreeLibraryItem, access: FreeLibraryAccess,
    action: String = "play", current: () -> Boolean): FreeLibraryPlan {
    checkFreeLibraryCurrent(current)
    require(action in setOf("play", "download", "read") &&
        action in item.permittedActions && !item.hasChildren && access.permits(item))
    val request = access.request(item.sourceId).put("itemId", item.id).put("action", action)
    val external = access.customSources[item.sourceId]
    external?.let {
        request.put("source", it.descriptor.json())
        item.catalogCursor?.let { cursor -> request.put("cursor", cursor) }
    }
    val result = freeLibraryCall(if (external == null) "freeLibraryPlan" else "externalSourcePlan", request)
    checkFreeLibraryCurrent(current)
    return FreeLibraryPlan.parse(result, item, access, action)
}
internal fun isFreeLibraryArtwork(raw: String): Boolean {
    if (!freeLibraryHttps(raw)) return false
    val uri = URI(raw)
    val image = listOf(".jpg", ".jpeg", ".png", ".webp").any { uri.path.lowercase(Locale.ROOT).endsWith(it) }
    return image && when (uri.host) {
        "studio.blender.org" -> uri.path.startsWith("/files/public/thumbnail/")
        "thumb.wikimedia.org" -> uri.path == "/wikipedia/commons/thumb/a/a5/Spring_-_Blender_Open_Movie.webm/960px-Spring_-_Blender_Open_Movie.webm.jpg"
        "durian.blender.org" -> uri.path.startsWith("/wp-content/uploads/")
        "archive.org", "www.archive.org" -> uri.path.startsWith("/download/")
        "tile.loc.gov" -> uri.path.startsWith("/storage-services/service/mbrs/ntscrm/")
        "d1ldvf68ux039x.cloudfront.net" -> uri.path.startsWith("/thumbs/frames/video/")
        else -> false
    }
}
internal fun safeFreeLibraryArtworkRedirect(original: String, destination: String): Boolean {
    if (!isFreeLibraryArtwork(original) || !freeLibraryHttps(destination)) return false
    val from = URI(original); val to = URI(destination)
    if (from.host !in setOf("archive.org", "www.archive.org")) return from.host == to.host && from.path == to.path
    if (to.host != "archive.org" && !to.host.endsWith(".archive.org")) return false
    val identifier = from.path.removePrefix("/download/").substringBefore('/')
    return to.path.endsWith("/" + from.path.substringAfterLast('/')) &&
        (to.path.startsWith("/download/$identifier/") || to.path.contains("/items/$identifier/"))
}

/** Only metadata is gathered here; every chapter receives a fresh exact-ID plan when selected. */
internal suspend fun CoreClient.freeLibraryAudioQueue(selection: FreeLibraryPlayback,
    current: () -> Boolean): List<FreeLibraryItem> {
    checkFreeLibraryCurrent(current)
    require(selection.audio && selection.access.permits(selection.item))
    if (!selection.item.hasChildren) return listOf(selection.item)
    val chapters = mutableListOf<FreeLibraryItem>()
    val seenCursors = mutableSetOf<String>()
    val seenIds = mutableSetOf<String>()
    var cursor: String? = null
    var pages = 0
    do {
        check(++pages <= 20) { "This audiobook returned too many chapter pages." }
        val page = freeLibraryBrowse(selection.item.sourceId, selection.access, cursor,
            parent = selection.item.id, current = current)
        for (chapter in page.items) {
            check(chapter.kind in setOf("audio", "audiobook") && !chapter.hasChildren &&
                "play" in chapter.permittedActions && seenIds.add(chapter.key)) {
                "This audiobook returned invalid or repeated chapters."
            }
            chapters += chapter
        }
        check(chapters.size <= 1000) { "This audiobook returned too many chapters." }
        cursor = page.nextCursor
        if (cursor != null) check(seenCursors.add(cursor)) { "This audiobook repeated a chapter page." }
    } while (cursor != null)
    check(chapters.isNotEmpty()) { "No enabled playable chapters were returned." }
    return chapters
}
