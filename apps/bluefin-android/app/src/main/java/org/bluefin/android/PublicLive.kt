package org.bluefin.android

import android.content.Context
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import org.json.JSONObject
import java.net.URI

/** Anonymous records from the released shared catalog, never a library media plan. */
data class PublicLiveChannel(val id: String, val name: String, val description: String,
    val streamUrl: String, val sourceUrl: String, val licenseUrl: String, val credit: String) {
    val item get() = LibraryItem(id, name, "TvChannel", description)
    companion object {
        private val streams = mapOf("public-live-ebs" to "ebs", "public-live-ebsplus" to "ebsplus")
        fun isIdentity(id: String) = streams.containsKey(id) || publicDirectoryIdentity(id)
        private fun text(value: JSONObject, key: String, limit: Int): String = value.getString(key).also {
            require(it.isNotBlank() && it.length <= limit && it.none { c -> c.code < 32 || c.code == 127 }) { "Invalid free TV metadata" }
        }
        private fun reference(value: JSONObject, key: String): String = text(value, key, 2048).also {
            val url = URI(it)
            require(url.scheme == "https" && url.host == "audiovisual.ec.europa.eu" &&
                url.port in listOf(-1, 443) && url.rawUserInfo == null && url.rawQuery == null && url.rawFragment == null) { "Invalid free TV source" }
        }
        fun parse(value: JSONObject): PublicLiveChannel {
            val id = text(value, "id", 64)
            val slug = requireNotNull(streams[id]) { "This free TV channel is unavailable" }
            val stream = text(value, "streamUrl", 2048)
            require(stream == "https://streams.prd.commavservices.eu/live/$slug/index.m3u8") { "Invalid free TV stream" }
            return PublicLiveChannel(id, text(value, "name", 128), text(value, "description", 2048), stream,
                reference(value, "sourceUrl"), reference(value, "licenseUrl"), text(value, "credit", 2048))
        }
        internal fun parseDirectory(value: JSONObject): PublicLiveChannel {
            val id = text(value, "id", 64); require(publicDirectoryIdentity(id))
            require(listOf("headers", "token", "server", "account", "referrer", "userAgent").none(value::has))
            val stream = text(value, "streamUrl", 3072)
            require(catalogPublicHttps(stream) && URI(stream).path.lowercase().endsWith(".m3u8"))
            val source = text(value, "sourceUrl", 3072); require(catalogPublicHttps(source))
            val rights = text(value, "licenseUrl", 256); require(rights == "https://github.com/iptv-org/iptv#legal")
            require(text(value, "country", 2).matches(Regex("[A-Z]{2}")))
            val categories = value.getJSONArray("categories"); require(categories.length() <= 16)
            repeat(categories.length()) { require(categories.getString(it).length <= 64 && categories.getString(it).none(Char::isISOControl)) }
            return PublicLiveChannel(id, text(value, "name", 200), text(value, "description", 4096), stream,
                source, rights, text(value, "credit", 2048))
        }
        fun parseCatalog(value: JSONObject): List<PublicLiveChannel> {
            val entries = value.getJSONArray("Items")
            require(entries.length() in 1..32) { "The free TV catalog is unavailable" }
            return (0 until entries.length()).map { parse(entries.getJSONObject(it)) }.also {
                require(it.map { channel -> channel.id }.distinct().size == it.size) { "Duplicate free TV channel" }
            }
        }
    }
}

object PublicLivePreference {
    private const val KEY = "freeTV.enabled"
    internal fun store(context: Context) = context.getSharedPreferences("bluefin.public-media", Context.MODE_PRIVATE)
    internal fun read(context: Context): PublicLiveAccess = runCatching {
        val values = store(context)
        PublicLiveAccess(values.getBoolean(KEY, true), values.getBoolean("freeTV.iptv-org.enabled", true),
            FreeLibraryPreferences.read(context).country, values.getLong("freeTV.revision", 0))
    }.getOrElse { PublicLiveAccess(false, false, "unselected", 0) }
    fun enabled(context: Context) = read(context).enabled
    private fun save(context: Context, key: String, enabled: Boolean) {
        val values = store(context)
        check(values.edit().putBoolean(key, enabled).putLong("freeTV.revision", values.getLong("freeTV.revision", 0) + 1).commit()) {
            "Free TV settings could not be saved."
        }
    }
    fun set(context: Context, enabled: Boolean) = save(context, KEY, enabled)
    internal fun directory(context: Context, enabled: Boolean) = save(context, "freeTV.iptv-org.enabled", enabled)
}

@Composable internal fun PublicLiveScreen(model: LibraryModel, television: Boolean,
    connect: () -> Unit, library: () -> Unit, play: (PublicLivePlayback) -> Unit) {
    val context = LocalContext.current
    val uri = LocalUriHandler.current
    val access = rememberPublicLiveAccess()
    val owner = model.core.account
    var revision by remember { mutableIntStateOf(0) }
    var channels by remember(access, owner) { mutableStateOf<List<PublicLiveChannel>>(emptyList()) }
    var loading by remember(access) { mutableStateOf(false) }
    var problem by remember(access) { mutableStateOf<String?>(null) }
    var draft by remember { mutableStateOf("") }
    var query by remember { mutableStateOf<String?>(null) }
    val window = remember(access, query, revision, owner) { PublicLiveDirectoryWindow() }
    var point by remember(window) { mutableStateOf(window.known.first()) }
    var pageRevision by remember(window) { mutableIntStateOf(0) }
    var directoryLoading by remember(window) { mutableStateOf(false) }
    var directoryError by remember(window) { mutableStateOf<String?>(null) }
    var notice by remember(window) { mutableStateOf("Public streams supplied by IPTV.org. Broadcasters retain their rights, advertising and regional restrictions.") }
    val entries = remember(window, pageRevision) { window.items }
    fun current() = model.core.account == owner && PublicLivePreference.read(context) == access
    LaunchedEffect(access, revision, owner) {
        channels = emptyList(); problem = null; loading = access.enabled
        if (access.enabled) try {
            val result = model.core.publicLiveChannels()
            currentCoroutineContext().ensureActive()
            if (current()) channels = result
        } catch (e: CancellationException) { throw e }
        catch (_: Exception) { if (current()) problem = "Free channels could not load. Try again." }
        finally { if (current()) loading = false }
    }
    LaunchedEffect(window, point) {
        if (!access.enabled || !access.directoryEnabled) return@LaunchedEffect
        directoryLoading = true; directoryError = null
        try {
            var nextPoint = point
            for (attempt in 0 until 5) {
                val page = model.core.publicLiveDirectory(access, query, nextPoint.cursor, ::current)
                if (!current()) throw CancellationException("Channel settings changed.")
                window.accept(nextPoint, page); notice = page.notice; pageRevision++
                val next = window.known.getOrNull(nextPoint.index + 1)
                if (page.items.isNotEmpty() || next == null) break
                if (attempt == 4) error("The directory returned five empty pages. Refresh channels to retry.")
                nextPoint = next
            }
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) { if (current()) directoryError = e.message ?: "The channel directory could not load." }
        finally { if (current()) directoryLoading = false }
    }
    fun setting(change: () -> Unit) { runCatching(change).onFailure { problem = it.message ?: "The setting could not be saved." } }
    LazyColumn(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(16.dp), contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            Text("Live TV", style = MaterialTheme.typography.headlineMedium)
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text("Show free channels")
                Switch(checked = access.enabled, onCheckedChange = { setting { PublicLivePreference.set(context, it) } })
            }
            Text("Public channels play without connecting a library. Programmes, advertising, regional availability and audio languages follow the broadcaster.")
        }
        if (model.core.account != null) item {
            Text("Your channels", style = MaterialTheme.typography.titleLarge)
            Button(onClick = library) { Text("Library channels and guide") }
        }
        if (loading) item { LinearProgressIndicator(Modifier.fillMaxWidth()) }
        problem?.let { message -> item { Text(message); Button(onClick = { revision++ }) { Text("Try free channels again") } } }
        items(channels, key = { it.id }) { channel ->
            PublicLiveCard(channel, television, access.permits(channel.id),
                play = { if (current()) play(PublicLivePlayback(channel, access)) },
                open = { link -> runCatching { uri.openUri(link) }.onFailure { problem = "This device could not open the broadcaster page." } })
        }
        item {
            Text("Channel directory", style = MaterialTheme.typography.titleLarge)
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text("IPTV.org public directory")
                Switch(checked = access.directoryEnabled, onCheckedChange = { setting { PublicLivePreference.directory(context, it) } })
            }
            Text(notice, style = MaterialTheme.typography.bodySmall)
            Text("Broadcaster country filter: " + if (access.country == "unselected") "All countries" else access.country)
            Text("Choose the content country in Libraries & sources. This filter does not grant regional viewing rights.", style = MaterialTheme.typography.bodySmall)
            TextEntry(draft, { draft = it.take(120) }, "Find a channel or category", television, Modifier.fillMaxWidth())
            Button(onClick = { query = draft.trim().takeIf(String::isNotBlank); revision++ }, enabled = access.enabled && access.directoryEnabled) { Text("Search channels") }
        }
        window.earlier?.let { earlier -> item {
            TextButton(onClick = { if (current() && !directoryLoading) point = earlier }, enabled = !directoryLoading) { Text("Earlier channels") }
        } }
        items(entries.filter { access.permits(it.id) }, key = { it.id }) { channel ->
            PublicLiveCard(channel, television, current(),
                play = { if (current()) play(PublicLivePlayback(channel, access)) },
                open = { link -> runCatching { uri.openUri(link) }.onFailure { directoryError = "This device could not open the broadcaster page." } })
        }
        if (directoryLoading) item { LinearProgressIndicator(Modifier.fillMaxWidth()) }
        directoryError?.let { message -> item { Text(message); Button(onClick = { revision++ }) { Text("Refresh channel directory") } } }
        if (access.enabled && access.directoryEnabled && !directoryLoading && directoryError == null && entries.isEmpty()) item { Text("No available channels matched this filter.") }
        window.next?.let { next -> item(key = "directory-next-${next.index}") {
            Spacer(Modifier.height(1.dp))
            if (!directoryLoading && directoryError == null) LaunchedEffect(next) { if (current()) point = next }
        } }
        if (model.core.account == null) item {
            Text("Your channels", style = MaterialTheme.typography.titleLarge)
            Button(onClick = connect) { Text("Connect a library") }
        }
    }
}
@Composable private fun PublicLiveCard(channel: PublicLiveChannel, television: Boolean, enabled: Boolean,
    play: () -> Unit, open: (String) -> Unit) {
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(channel.name, style = MaterialTheme.typography.titleLarge)
            Text(channel.description)
            Button(onClick = play, enabled = enabled) { Text("Watch " + channel.name) }
            Text(channel.credit, style = MaterialTheme.typography.bodySmall)
            if (television) {
                Text(channel.sourceUrl, style = MaterialTheme.typography.bodySmall)
                Text(channel.licenseUrl, style = MaterialTheme.typography.bodySmall)
            } else {
                TextButton(onClick = { open(channel.sourceUrl) }) { Text("Broadcaster and schedule") }
                TextButton(onClick = { open(channel.licenseUrl) }) { Text("Rights and use terms") }
            }
        }
    }
}
