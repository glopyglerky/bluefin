package org.bluefin.android

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.collect
import java.util.Locale

private fun openFreeLibraryLink(context: Context, url: String, failed: (String) -> Unit) {
    if (!freeLibraryHttps(url) && !externalSourceHttps(url)) { failed("This source link is unavailable."); return }
    if (runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) }.isFailure)
        failed("No app on this device can open this link: $url")
}

@Composable internal fun FreeLibrariesHome(core: CoreClient, television: Boolean, title: String = "Home",
    kinds: Set<String>? = null, manage: () -> Unit, search: () -> Unit, connect: () -> Unit,
    play: (FreeLibraryPlayback) -> Unit) {
    LazyColumn(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(20.dp),
        contentPadding = PaddingValues(bottom = 24.dp)) {
        item { Text(title, style = MaterialTheme.typography.headlineMedium) }
        item { FreeLibraryShelves(core, television, kinds, manage, play) }
        item {
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = search) { Text("Search all media") }
                OutlinedButton(onClick = connect) { Text("Your library connection") }
            }
        }
    }
}

@Composable internal fun FreeLibraryShelves(core: CoreClient, television: Boolean, kinds: Set<String>? = null,
    manage: () -> Unit, play: (FreeLibraryPlayback) -> Unit) {
    val context = LocalContext.current
    val access = rememberFreeLibraryAccess()
    val owner = core.account
    var shelves by remember(access, kinds, owner) { mutableStateOf<List<Pair<FreeLibrarySource, List<FreeLibraryItem>>>>(emptyList()) }
    var loading by remember(access, kinds) { mutableStateOf(access.masterEnabled) }
    var problem by remember(access, kinds) { mutableStateOf<String?>(null) }
    var retry by remember { mutableIntStateOf(0) }
    var selected by remember { mutableStateOf<FreeLibraryItem?>(null) }
    fun current() = core.account == owner && FreeLibraryPreferences.read(context) == access
    LaunchedEffect(access, kinds, retry, owner) {
        selected = selected?.takeIf(access::permits)
        loading = access.masterEnabled; problem = null
        if (!access.masterEnabled) return@LaunchedEffect
        try {
            val sources = core.freeLibrarySources(access, ::current)
                .filter { it.eligible && access.permits(it.id) && (kinds == null || it.mediaTypes.any(kinds::contains)) }
                .sortedBy { !it.id.startsWith("custom-") }
            val values = coroutineScope {
                sources.map { source -> async {
                    try {
                        val page = core.freeLibraryBrowse(source.id, access, current = ::current)
                        source to Result.success(page.items.filter { access.permits(it) && (kinds == null || it.kind in kinds) })
                    } catch (cancelled: CancellationException) { throw cancelled }
                    catch (failure: Exception) { source to Result.failure<List<FreeLibraryItem>>(failure) }
                } }.awaitAll()
            }
            currentCoroutineContext().ensureActive()
            if (current()) {
                shelves = values.mapNotNull { (source, result) -> result.getOrNull()?.let { source to it } }
                val unavailable = values.filter { it.second.isFailure }.map { it.first.title }
                problem = unavailable.takeIf { it.isNotEmpty() }?.joinToString(prefix = "Could not refresh: ", postfix = ". Other sources remain available.")
            }
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (error: Exception) { if (current()) problem = error.message ?: "Free libraries could not load." }
        finally { if (current()) loading = false }
    }
    Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text("Free libraries", style = MaterialTheme.typography.titleLarge)
            TextButton(onClick = manage) { Text("Libraries & sources") }
        }
        if (!access.masterEnabled) Text("Free libraries are turned off.")
        if (loading) LinearProgressIndicator(Modifier.fillMaxWidth())
        problem?.let { message -> Text(message); Button(onClick = { retry++ }) { Text("Try again") } }
        shelves.filter { access.permits(it.first.id) }.forEach { (source, entries) ->
            if (entries.isNotEmpty()) {
                Text(source.title, style = MaterialTheme.typography.titleMedium)
                LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    items(entries, key = { it.key }) { item ->
                        FreeLibraryTile(item, television) { selected = item }
                    }
                }
            }
        }
        if (access.masterEnabled && access.country == "unselected")
            Text("Choose a content country in Libraries & sources to check public-domain films, books and audiobooks.",
                style = MaterialTheme.typography.bodySmall)
        if (!loading && access.masterEnabled && shelves.isEmpty() && problem == null)
            Text("Enable a source in Libraries & sources.")
    }
    selected?.takeIf(access::permits)?.let { item ->
        FreeLibraryItemDialog(core, item, access, television, play) { selected = null }
    }
}

@Composable private fun FreeLibraryTile(item: FreeLibraryItem, television: Boolean, select: () -> Unit) {
    val width = if (television) 220.dp else 156.dp
    Card(onClick = select, modifier = Modifier.width(width)) {
        item.artwork?.let { FreeLibraryArtworkView(item, Modifier.fillMaxWidth().height(width * 0.66f)) }
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(item.title, style = MaterialTheme.typography.titleMedium, maxLines = 3)
            Text(item.creator, style = MaterialTheme.typography.bodySmall, maxLines = 2)
            Text(if (item.hasChildren) { if (isExternalSourceId(item.sourceId)) "Browse catalog" else if (item.kind == "audiobook") "Audiobook · all chapters" else "Browse all files" }
                else if ("read" in item.permittedActions && item.kind == "book") "Read in Bluefin"
                else if ("play" in item.permittedActions) "Play in Bluefin" else "Open original source",
                style = MaterialTheme.typography.labelSmall)
        }
    }
}

@Composable internal fun FreeLibraryManager(core: CoreClient, television: Boolean,
    connect: () -> Unit, onDevice: () -> Unit, play: (FreeLibraryPlayback) -> Unit, done: () -> Unit) {
    val context = LocalContext.current
    val access = rememberFreeLibraryAccess()
    var sources by remember(access.country) { mutableStateOf<List<FreeLibrarySource>>(emptyList()) }
    var problem by remember { mutableStateOf<String?>(null) }
    var retry by remember { mutableIntStateOf(0) }
    var selectedSource by remember { mutableStateOf<FreeLibrarySource?>(null) }
    var chooseCountry by remember { mutableStateOf(false) }
    var addSource by remember { mutableStateOf(false) }
    var youtube by remember { mutableStateOf<Pair<String, String?>?>(null) }
    LaunchedEffect(access, retry) {
        selectedSource = selectedSource?.takeIf { access.permits(it.id) }
        try {
            sources = core.freeLibrarySources(access) { FreeLibraryPreferences.read(context) == access }
            problem = null
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (error: Exception) { problem = error.message ?: "Sources could not load." }
    }
    youtube?.let { request ->
        YouTubeSourceScreen(core, request.first, request.second, done = { youtube = null })
        return
    }
    val source = selectedSource?.takeIf { access.permits(it.id) }
    if (source != null) {
        FreeLibraryBrowser(core, source, access, television, play = play, done = { selectedSource = null })
        return
    }
    BackHandler(onBack = done)
    LazyColumn(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(16.dp),
        contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            Text("Libraries & sources", style = MaterialTheme.typography.headlineMedium)
            TextButton(onClick = done) { Text("Done") }
            Text("A small catalog is ready immediately. More titles load as you browse. Media streams only when you choose it.")
        }
        item {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text("Free libraries", style = MaterialTheme.typography.titleLarge)
                Switch(checked = access.masterEnabled, onCheckedChange = { FreeLibraryPreferences.master(context, it) },
                    modifier = Modifier.semantics { contentDescription = "Show free libraries" })
            }
            TextButton(onClick = { chooseCountry = true }) {
                Text("Content country: " + if (access.country == "unselected") "Choose a country"
                    else Locale.Builder().setRegion(access.country).build().getDisplayCountry())
            }
        }
        FreeLibraryPreferences.storageError?.let { message -> item { Text(message, color = MaterialTheme.colorScheme.error) } }
        item {
            OutlinedButton(onClick = { FreeLibraryPreferences.removeSamplePack(context) }) { Text("Remove preloaded sample pack") }
            if (access.removedItems.isNotEmpty()) TextButton(onClick = { FreeLibraryPreferences.restore(context) }) {
                Text("Restore removed free titles")
            }
        }
        problem?.let { message -> item { Text(message); Button(onClick = { retry++ }) { Text("Try again") } } }
        items(sources, key = { it.id }) { sourceRow ->
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        Text(sourceRow.title, style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
                        Switch(checked = access.enabled(sourceRow.id),
                            onCheckedChange = { FreeLibraryPreferences.source(context, sourceRow.id, it) })
                    }
                    Text(sourceRow.description)
                    Text(sourceRow.mediaTypes.joinToString(" · ") + " · No account required",
                        style = MaterialTheme.typography.bodySmall)
                    Text(if (isExternalSourceId(sourceRow.id)) "Available actions follow each item's publisher permissions."
                        else if ("read" in sourceRow.permittedActions) "Complete reviewed books can be read in Bluefin."
                        else if ("play" in sourceRow.permittedActions) "Playback is available for eligible items."
                        else "Listen or download on the provider's original page.", style = MaterialTheme.typography.bodySmall)
                    if (!sourceRow.eligible) Text(sourceRow.eligibilityReason ?: "Unavailable in the selected country.")
                    val custom = access.customSources[sourceRow.id]
                    if (custom != null && custom.descriptor.kind == "youtube") {
                        Button(onClick = { youtube = custom.descriptor.url to sourceRow.id },
                            enabled = access.permits(sourceRow.id)) { Text("Review YouTube source") }
                        TextButton(onClick = { openFreeLibraryLink(context, custom.descriptor.url) { problem = it } },
                            enabled = access.permits(sourceRow.id)) { Text("Open original YouTube page") }
                    } else if (custom != null && custom.descriptor.kind == "website" &&
                        sourceRow.permittedActions == setOf("openSource")) {
                        OutlinedButton(onClick = { openFreeLibraryLink(context, custom.descriptor.url) { problem = it } },
                            enabled = access.permits(sourceRow.id)) { Text("Open original service") }
                    } else {
                        Button(onClick = { selectedSource = sourceRow },
                            enabled = sourceRow.eligible && access.permits(sourceRow.id)) { Text("Browse " + sourceRow.title) }
                    }
                    if (custom != null) TextButton(onClick = { FreeLibraryPreferences.removeExternal(context, sourceRow.id) }) {
                        Text("Remove source")
                    }
                }
            }
        }
        item {
            Button(onClick = { addSource = true }) { Text("Add source") }
            OutlinedButton(onClick = { youtube = "" to null }, enabled = access.masterEnabled) { Text("Browse or play YouTube") }
            Text("Add podcast RSS, OPDS books, PeerTube, M3U channels, public catalogs or YouTube sources. YouTube channels and playlists browse public videos in provider order; playback uses the official player after a fresh eligibility check.",
                style = MaterialTheme.typography.bodySmall)
        }
        item {
            Text("Your servers", style = MaterialTheme.typography.titleLarge)
            OutlinedButton(onClick = connect) { Text("Connect or manage a library") }
            Text("Connect your own library for your movies, shows, music, and channels.",
                style = MaterialTheme.typography.bodySmall)
        }
        item {
            Text("Music services", style = MaterialTheme.typography.titleLarge)
            MusicServicesHandoff(core.account, television)
        }
        item {
            Text("On this device", style = MaterialTheme.typography.titleLarge)
            OutlinedButton(onClick = onDevice) { Text("Open audio or video file") }
            Text("Choose one file with the system picker. Playback stays in this foreground screen.",
                style = MaterialTheme.typography.bodySmall)
        }
    }
    if (addSource) AddExternalSource(core, context, access) { addSource = false }
    if (chooseCountry) {
        Dialog(onDismissRequest = { chooseCountry = false }) {
            Surface(shape = MaterialTheme.shapes.large) {
                val choices = remember { Locale.getISOCountries().sortedBy { Locale.Builder().setRegion(it).build().getDisplayCountry() } }
                LazyColumn(Modifier.fillMaxWidth().heightIn(max = 560.dp).padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    item {
                        Text("Content country", style = MaterialTheme.typography.titleLarge)
                        Text("Public-domain collections require an explicit country choice.")
                        val suggestion = Locale.getDefault().country.takeIf { it in Locale.getISOCountries() }
                        suggestion?.let { code ->
                            TextButton(onClick = { FreeLibraryPreferences.country(context, code); chooseCountry = false }) {
                                Text("Use " + Locale.Builder().setRegion(code).build().getDisplayCountry())
                            }
                        }
                        TextButton(onClick = { FreeLibraryPreferences.country(context, "unselected"); chooseCountry = false }) {
                            Text("Leave country unselected")
                        }
                    }
                    items(choices, key = { it }) { code ->
                        TextButton(onClick = { FreeLibraryPreferences.country(context, code); chooseCountry = false }) {
                            Text(Locale.Builder().setRegion(code).build().getDisplayCountry() + " · " + code)
                        }
                    }
                }
            }
        }
    }
}

@Composable private fun FreeLibraryBrowser(core: CoreClient, source: FreeLibrarySource, access: FreeLibraryAccess,
    television: Boolean, initialBook: FreeLibraryItem? = null, play: (FreeLibraryPlayback) -> Unit, done: () -> Unit) {
    val context = LocalContext.current
    var book by remember(source.id, initialBook?.id) { mutableStateOf(initialBook?.takeUnless { isExternalSourceId(it.sourceId) }) }
    var catalogs by remember(source.id) { mutableStateOf(listOf((initialBook?.takeIf { isExternalSourceId(it.sourceId) }?.catalogCursor) to (initialBook?.title ?: source.title))) }
    val baseCursor = catalogs.last().first
    var draft by remember(source.id) { mutableStateOf("") }
    var query by remember(source.id) { mutableStateOf<String?>(null) }
    var refresh by remember { mutableIntStateOf(0) }
    val owner = core.account
    val window = remember(source.id, book?.id, query, access, baseCursor, refresh, owner) { FreeLibraryWindow(source.id, baseCursor) }
    var point by remember(window) { mutableStateOf(window.known.first()) }
    var retryPoint by remember(window) { mutableStateOf(window.known.first()) }
    var pageRevision by remember(window) { mutableIntStateOf(0) }
    val rows = remember(window, pageRevision) { window.items }
    var loading by remember(window) { mutableStateOf(false) }
    var problem by remember(window) { mutableStateOf<String?>(null) }
    var retry by remember { mutableIntStateOf(0) }
    var selected by remember { mutableStateOf<FreeLibraryItem?>(null) }
    val listState = rememberLazyListState()
    fun current() = core.account == owner && FreeLibraryPreferences.read(context) == access && access.permits(source.id)
    fun back() { if (catalogs.size > 1) catalogs = catalogs.dropLast(1)
        else if (book != null && initialBook == null) book = null else done() }
    BackHandler(onBack = ::back)
    LaunchedEffect(window, point, retry) {
        loading = true; problem = null
        try {
            loadFreeLibraryPages(window, point, ::current,
                fetch = { cursor -> core.freeLibraryBrowse(source.id, access, cursor,
                    if (book == null) query else null, book?.id, ::current) },
                publish = { pageRevision++ }, retryPoint = { retryPoint = it })
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (error: Exception) { if (current()) problem = error.message ?: "This library could not load." }
        finally { if (current()) loading = false }
    }
    LaunchedEffect(listState, window) {
        var previousIndex = 0; var previousOffset = 0
        snapshotFlow { Triple(listState.firstVisibleItemIndex, listState.firstVisibleItemScrollOffset, listState.isScrollInProgress) }
            .collect { (index, offset, scrolling) ->
                val backward = index < previousIndex || index == previousIndex && offset < previousOffset
                previousIndex = index; previousOffset = offset
                if (scrolling && backward && index <= 2 && !loading && problem == null && current())
                    window.earlier?.let { point = it }
            }
    }
    LazyColumn(Modifier.fillMaxSize(), state = listState, verticalArrangement = Arrangement.spacedBy(12.dp),
        contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            TextButton(onClick = ::back) { Text(if (book != null && initialBook == null) "Back to catalog" else "Back to sources") }
            Text(book?.title ?: catalogs.last().second, style = MaterialTheme.typography.headlineMedium)
            book?.let { selectedBook ->
                Text(selectedBook.attribution, style = MaterialTheme.typography.bodySmall)
                if (selectedBook.kind == "audiobook") Button(onClick = {
                    if (current() && access.permits(selectedBook)) play(FreeLibraryPlayback(selectedBook, access))
                }) { Text("Listen to all chapters") }
                TextButton(onClick = { FreeLibraryPreferences.remove(context, selectedBook); back() }) {
                    Text("Remove from free libraries")
                }
            }
            if (book == null && source.supportsSearch) {
                TextEntry(draft, { draft = it.take(120) }, "Search " + source.title, television, Modifier.fillMaxWidth())
                Button(onClick = { query = draft.trim().takeIf(String::isNotBlank); refresh++ }) { Text("Search") }
            }
        }
        window.earlier?.let { earlier -> item(key = "earlier") {
            TextButton(onClick = { if (!loading && current()) { point = earlier; retry++ } }, enabled = !loading) { Text("Earlier titles") }
        } }
        items(rows.filter(access::permits), key = { it.key }) { item ->
            Card(onClick = {
                if (item.hasChildren && isExternalSourceId(item.sourceId)) {
                    item.catalogCursor?.let { catalogs = catalogs + (it to item.title); query = null; draft = "" }
                } else if (item.hasChildren) book = item else selected = item
            }, modifier = Modifier.fillMaxWidth()) {
                Row(Modifier.padding(12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    item.artwork?.let { FreeLibraryArtworkView(item, Modifier.size(72.dp)) }
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(item.title, style = MaterialTheme.typography.titleMedium)
                        Text(item.creator, style = MaterialTheme.typography.bodySmall)
                        Text(if (item.hasChildren) { if (isExternalSourceId(item.sourceId)) "Browse catalog" else if (item.kind == "audiobook") "Browse all chapters" else "Browse all files" } else item.licenseName, style = MaterialTheme.typography.labelSmall)
                    }
                }
            }
        }
        if (loading) item { LinearProgressIndicator(Modifier.fillMaxWidth()) }
        problem?.let { message -> item {
            Text(message)
            Button(onClick = { point = retryPoint; retry++ }) { Text("Try again") }
            TextButton(onClick = { refresh++ }) { Text("Refresh source") }
        } }
        if (!loading && problem == null && rows.isEmpty()) item { Text("No matching titles were returned.") }
        window.next?.let { following ->
            item(key = "next-${following.index}") {
                Spacer(Modifier.height(1.dp))
                if (!loading && problem == null) LaunchedEffect(following) { if (current()) point = following }
            }
        }
    }
    selected?.takeIf(access::permits)?.let { item ->
        FreeLibraryItemDialog(core, item, access, television, play) { selected = null }
    }
}

@Composable private fun FreeLibraryItemDialog(core: CoreClient, item: FreeLibraryItem, access: FreeLibraryAccess,
    television: Boolean, play: (FreeLibraryPlayback) -> Unit, done: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var problem by remember(item.key) { mutableStateOf<String?>(null) }
    var busy by remember(item.key) { mutableStateOf(false) }
    var reading by remember(item.key) { mutableStateOf(false) }
    var source by remember(item.sourceId, access) { mutableStateOf<FreeLibrarySource?>(null) }
    LaunchedEffect(item.key, access) {
        if (item.hasChildren) {
            try { source = core.freeLibrarySources(access) { FreeLibraryPreferences.read(context) == access }
                .firstOrNull { it.id == item.sourceId } }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (error: Exception) { problem = error.message ?: "The work’s files could not load." }
        }
    }
    Dialog(onDismissRequest = done, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
            Column(Modifier.fillMaxSize().padding(if (television) 28.dp else 16.dp)) {
                if (item.hasChildren && source != null) {
                    FreeLibraryBrowser(core, source!!, access, television, item, play, done)
                } else {
                    LazyColumn(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        item {
                            TextButton(onClick = done) { Text("Done") }
                            Text(item.title, style = MaterialTheme.typography.headlineMedium)
                            item.artwork?.let { FreeLibraryArtworkView(item, Modifier.fillMaxWidth().height(220.dp)) }
                            Text(item.creator, style = MaterialTheme.typography.titleMedium)
                            Text(item.description)
                            Text(item.attribution, style = MaterialTheme.typography.bodySmall)
                            Text(item.licenseName)
                            item.artwork?.let { Text("Artwork: " + it.attribution, style = MaterialTheme.typography.bodySmall) }
                            if (item.allowedCountries.isNotEmpty())
                                Text("Available in: " + item.allowedCountries.joinToString(), style = MaterialTheme.typography.bodySmall)
                        }
                        if ("play" in item.permittedActions && !item.hasChildren) item {
                            Button(onClick = {
                                if (FreeLibraryPreferences.read(context) == access && access.permits(item))
                                    play(FreeLibraryPlayback(item, access))
                            }, enabled = !busy) { Text("Play") }
                        }
                        if (!item.hasChildren && ("read" in item.permittedActions && item.kind == "book" ||
                            item.kind == "image" && "download" in item.permittedActions)) item {
                            Button(onClick = { reading = true }, enabled = !busy) {
                                Text(if (item.kind == "image") "View image" else "Read in Bluefin")
                            }
                        }
                        if ("download" in item.permittedActions && !item.hasChildren) item {
                            OutlinedButton(onClick = {
                                scope.launch {
                                    busy = true; problem = null
                                    try {
                                        val plan = core.freeLibraryPlan(item, access, "download") { FreeLibraryPreferences.read(context) == access }
                                        currentCoroutineContext().ensureActive()
                                        openFreeLibraryLink(context, plan.streamUrl) { problem = it }
                                    } catch (cancelled: CancellationException) { throw cancelled }
                                    catch (error: Exception) { problem = error.message ?: "The download link is unavailable." }
                                    finally { busy = false }
                                }
                            }, enabled = !busy) { Text("Open download") }
                            Text("Your browser or another installed app handles this explicit download.", style = MaterialTheme.typography.bodySmall)
                        }
                        item {
                            if ("openSource" in item.permittedActions)
                                TextButton(onClick = { openFreeLibraryLink(context, item.sourceUrl) { problem = it } }) { Text("Original source") }
                            TextButton(onClick = { openFreeLibraryLink(context, item.licenseUrl) { problem = it } }) { Text("License and credits") }
                            OutlinedButton(onClick = {
                                FreeLibraryPreferences.remove(context, item); done()
                            }) { Text("Remove from free libraries") }
                            if (item.hasChildren && source == null && problem == null) LinearProgressIndicator(Modifier.fillMaxWidth())
                            problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                        }
                    }
                }
            }
        }
    }
    if (reading) FreeLibraryBookReader(core, item, access) { reading = false }
}
