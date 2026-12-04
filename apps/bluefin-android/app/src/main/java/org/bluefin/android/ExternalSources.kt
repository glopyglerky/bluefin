package org.bluefin.android

import android.content.Context
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import java.net.URI
import java.util.Locale

internal fun isExternalSourceId(id: String) = id.matches(Regex("custom-[0-9a-f]{24}"))
internal fun validExternalItemId(id: String) = id.matches(Regex("(entry|nav)-[0-9a-f]{32}")) ||
    id.matches(Regex("video-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}"))
internal fun externalSourceHttps(url: String): Boolean = url.length <= 4096 && safeCatalogHttpsUrl(url) &&
    runCatching { URI(url).rawFragment == null && '\\' !in url }.getOrDefault(false)
internal fun validExternalCursor(cursor: String) = cursor.isNotEmpty() && cursor.length <= 4096 &&
    cursor.none { it.isWhitespace() || it.isISOControl() }
internal fun externalCatalogCursor(value: JSONObject): String? =
    value.optString("catalogCursor").takeIf { it.isNotEmpty() && it != "null" }?.also {
        require(validExternalCursor(it)) { "This source returned an invalid catalog cursor." }
    }
internal fun externalSourceMime(value: String): Boolean {
    if (value.length > 128 || value.any(Char::isISOControl)) return false
    val mime = value.substringBefore(';').trim().lowercase(Locale.ROOT)
    return mime.matches(Regex("(audio|video)/[a-z0-9.+_-]{1,80}")) || mime in setOf(
        "application/vnd.apple.mpegurl", "application/x-mpegurl", "text/plain",
        "application/pdf", "application/epub+zip", "image/png", "image/jpeg", "image/webp", "image/gif", "image/svg+xml", "application/ogg")
}

data class ExternalSourceDescriptor private constructor(val kind: String, val url: String, val title: String?) {
    fun json() = JSONObject().put("kind", kind).put("url", url).apply { title?.let { put("title", it) } }
    companion object {
        val kinds = setOf("rss", "opds", "peertube", "catalog", "website", "youtube", "m3u")
        fun parse(value: JSONObject): ExternalSourceDescriptor {
            require(value.keys().asSequence().all { it in setOf("kind", "url", "title") }) {
                "A public source cannot contain account credentials."
            }
            return input(value.getString("kind"), value.getString("url"),
                value.optString("title").takeIf { it.isNotBlank() && it != "null" })
        }
        fun input(kind: String, url: String, title: String?): ExternalSourceDescriptor {
            val clean = url.trim()
            require(kind in kinds && externalSourceHttps(clean)) { "Enter a public HTTPS source address." }
            val name = title?.trim()?.takeIf(String::isNotEmpty)
            require(name == null || name.length <= 120 && name.none(Char::isISOControl))
            return ExternalSourceDescriptor(kind, clean, name)
        }
    }
}

data class ExternalSourceRecord private constructor(val descriptor: ExternalSourceDescriptor, val source: FreeLibrarySource) {
    fun json(): JSONObject {
        val value = JSONObject().put("id", source.id).put("title", source.title).put("description", source.description)
            .put("mediaTypes", JSONArray(source.mediaTypes)).put("defaultEnabled", source.defaultEnabled)
            .put("requiresAccount", source.requiresAccount).put("supportsSearch", source.supportsSearch)
            .put("permittedActions", JSONArray(source.permittedActions.sorted()))
            .put("eligibility", JSONObject().put("kind", source.eligibilityKind)
                .put("allowedCountries", JSONArray(source.allowedCountries)).put("eligible", source.eligible)
                .apply { source.eligibilityReason?.let { put("reason", it) } })
        return JSONObject().put("descriptor", descriptor.json()).put("source", value)
    }
    companion object {
        fun parse(value: JSONObject): ExternalSourceRecord = ExternalSourceRecord(
            ExternalSourceDescriptor.parse(value.getJSONObject("descriptor")),
            FreeLibrarySource.parse(value.getJSONObject("source"), external = true))
        fun saved(raw: String?): Map<String, ExternalSourceRecord> {
            if (raw == null) return emptyMap()
            require(raw.toByteArray(Charsets.UTF_8).size <= 1024 * 1024)
            val rows = JSONArray(raw)
            require(rows.length() <= 64)
            val records = (0 until rows.length()).map { parse(rows.getJSONObject(it)) }
            require(records.map { it.source.id }.distinct().size == records.size)
            return records.associateBy { it.source.id }
        }
    }
}

internal suspend fun CoreClient.inspectExternalSource(descriptor: ExternalSourceDescriptor, country: String = "unselected",
    current: () -> Boolean): ExternalSourceRecord {
    currentCoroutineContext().ensureActive()
    if (!current()) throw CancellationException("The source form changed.")
    val reply = freeLibraryCall("externalSourceInspect", JSONObject().put("source", descriptor.json()).put("country", country))
    currentCoroutineContext().ensureActive()
    if (!current()) throw CancellationException("The source form changed.")
    require(reply.getInt("schema") == 1)
    val record = ExternalSourceRecord.parse(reply)
    require(record.descriptor.kind == descriptor.kind)
    return record
}

internal fun freeLibraryRequestFields(operation: String, fields: JSONObject): JSONObject {
    val browse = setOf("sourceId", "country", "enabled", "freeLibrariesEnabled", "cursor", "query", "parentItemId")
    val allowed = when (operation) {
        "freeLibrarySources" -> setOf("country")
        "freeLibraryBrowse" -> browse
        "freeLibraryPlan" -> browse + setOf("itemId", "action")
        "externalSourceInspect" -> setOf("source", "country")
        "externalSourceBrowse" -> browse + "source"
        "externalSourcePlan" -> browse + setOf("source", "itemId", "action")
        "freeLibraryResource" -> setOf("sourceId", "itemId", "country", "enabled", "freeLibrariesEnabled", "action")
        "externalSourceResource" -> setOf("sourceId", "itemId", "country", "enabled", "freeLibrariesEnabled", "action", "source", "cursor")
        "publicLiveGuide" -> setOf("channelIds")
        "publicLiveDirectoryBrowse" -> setOf("providerId", "enabled", "freeTVEnabled", "country", "query", "cursor")
        "publicLiveDirectoryPlan" -> setOf("providerId", "enabled", "freeTVEnabled", "country", "channelId")
        "freeLibraryCancel" -> setOf("requestId")
        else -> error("Unsupported public-source operation.")
    }
    require(fields.keys().asSequence().all { it in allowed }) { "Unexpected public-source request field." }
    val copy = JSONObject(fields.toString())
    require(copy.toString().toByteArray(Charsets.UTF_8).size <= 16 * 1024) { "This source request is too large." }
    return copy
}

@Composable internal fun FreeLibraryArtworkView(item: FreeLibraryItem, modifier: Modifier) {
    val artwork = item.artwork ?: return
    if (!isExternalSourceId(item.sourceId) && isFreeLibraryArtwork(artwork.url)) {
        PublicCatalogArtwork(artwork.url, modifier)
        return
    }
    var bitmap by remember(artwork.url) { mutableStateOf<android.graphics.Bitmap?>(null) }
    LaunchedEffect(artwork.url) { bitmap = Artwork.publicSourcePortrait(artwork.url) }
    if (bitmap != null) Image(bitmap!!.asImageBitmap(), contentDescription = null, modifier = modifier,
        contentScale = ContentScale.Crop)
    else Box(modifier.background(MaterialTheme.colorScheme.surfaceVariant), contentAlignment = Alignment.Center) {
        Text(if (item.kind == "book") "Book" else "Artwork", style = MaterialTheme.typography.labelSmall)
    }
}

@Composable internal fun AddExternalSource(core: CoreClient, context: Context,
    access: FreeLibraryAccess, done: () -> Unit) {
    var kind by remember { mutableStateOf("rss") }
    var url by remember { mutableStateOf("") }
    var title by remember { mutableStateOf("") }
    var problem by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    AlertDialog(onDismissRequest = { if (!busy) done() }, title = { Text("Add public source") },
        text = {
            androidx.compose.foundation.lazy.LazyColumn(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                item {
                    Text("Choose a public feed or catalog. Your server and music-service accounts use their existing connection controls.")
                }
                item {
                    androidx.compose.foundation.lazy.LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        items(7) { index ->
                            val entry = listOf("rss" to "Podcast RSS", "opds" to "Books", "peertube" to "PeerTube",
                                "catalog" to "Catalog", "website" to "Website", "youtube" to "YouTube", "m3u" to "M3U channels")[index]
                            FilterChip(selected = kind == entry.first, enabled = !busy,
                                onClick = { kind = entry.first }, label = { Text(entry.second) })
                        }
                    }
                }
                item {
                    OutlinedTextField(url, { url = it.take(4096) }, enabled = !busy,
                        label = { Text("Public HTTPS address") }, singleLine = true)
                    OutlinedTextField(title, { title = it.take(120) }, enabled = !busy,
                        label = { Text("Name, optional") }, singleLine = true)
                }
                item {
                    Text("Website sources open the original service. YouTube channels and playlists can browse checked videos; selecting a video uses the official player after a fresh eligibility check. Books that require borrowing, payment or an unsupported reader open at their publisher.")
                    if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
                    problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                }
            }
        },
        confirmButton = {
            Button(enabled = !busy && url.isNotBlank(), onClick = {
                scope.launch {
                    busy = true; problem = null
                    try {
                        val descriptor = ExternalSourceDescriptor.input(kind, url, title)
                        val record = core.inspectExternalSource(descriptor, access.country) { FreeLibraryPreferences.read(context) == access }
                        FreeLibraryPreferences.saveExternal(context, record)
                        val error = FreeLibraryPreferences.storageError
                        if (error != null) problem = error else done()
                    } catch (cancelled: CancellationException) { throw cancelled }
                    catch (failure: Exception) { problem = failure.message ?: "This source could not be added." }
                    finally { busy = false }
                }
            }) { Text("Add source") }
        },
        dismissButton = { TextButton(onClick = done) { Text("Cancel") } })
}
