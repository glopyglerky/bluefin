package org.bluefin.android

import android.content.Intent
import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.ui.graphics.asImageBitmap
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.Job
import kotlin.coroutines.coroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.net.HttpURLConnection
import java.net.URI
import java.util.UUID
import android.net.Uri
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.layout.ContentScale
import androidx.core.view.WindowCompat
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import android.app.UiModeManager
import android.content.res.Configuration
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.lifecycle.ViewModelProvider
import org.json.JSONObject

class MainActivity : ComponentActivity() {
    private var interfaceMode = Configuration.UI_MODE_TYPE_UNDEFINED
    internal var passkeyAppearanceOwner: Any? = null
    internal lateinit var meshInbox: MeshIntentInbox
        private set

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        meshInbox = ViewModelProvider(this)[MeshIntentInbox::class.java]
        receiveMeshIntent(intent)
        interfaceMode = resources.configuration.uiMode and Configuration.UI_MODE_TYPE_MASK
        updateSystemAppearance(resources.configuration)
        val television = (getSystemService(UI_MODE_SERVICE) as UiModeManager).currentModeType == Configuration.UI_MODE_TYPE_TELEVISION
        setContent {
            MaterialTheme(colorScheme = bluefinColorScheme()) {
                Surface(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing), color = MaterialTheme.colorScheme.background) { Bluefin(television) }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        receiveMeshIntent(intent)
    }

    private fun receiveMeshIntent(incoming: Intent) {
        if (incoming.action == Intent.ACTION_VIEW) {
            incoming.dataString?.let(meshInbox::offer)
        }
        // Intent data must not become saved application state or be replayed on recreation.
        setIntent(Intent(this, MainActivity::class.java).setAction(Intent.ACTION_MAIN))
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        if (passkeyAppearanceOwner == null || (newConfig.uiMode and Configuration.UI_MODE_TYPE_MASK) != interfaceMode) {
            // Only a visible passkey attempt keeps its owner through a night-mode change.
            recreate()
            return
        }
        // Compose observes the new configuration without retiring a sign-in attempt.
        updateSystemAppearance(newConfig)
    }

    @Suppress("DEPRECATION")
    private fun updateSystemAppearance(configuration: Configuration) {
        theme.applyStyle(R.style.Theme_Bluefin, true)
        val background = getColor(R.color.bluefin_icon_background)
        window.setBackgroundDrawableResource(R.color.bluefin_icon_background)
        window.statusBarColor = background
        window.navigationBarColor = background
        val light = (configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) != Configuration.UI_MODE_NIGHT_YES
        WindowCompat.getInsetsController(window, window.decorView).apply {
            isAppearanceLightStatusBars = light
            isAppearanceLightNavigationBars = light
        }
    }
}
@Composable private fun Action(label: String, enabled: Boolean = true, modifier: Modifier = Modifier, click: () -> Unit) {
    var focused by remember { mutableStateOf(false) }
    Button(onClick = click, enabled = enabled,
        colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.secondary, contentColor = MaterialTheme.colorScheme.onSecondary),
        modifier = modifier
        .onFocusChanged { focused = it.isFocused }
        .border(if (focused) 3.dp else 0.dp, if (focused) MaterialTheme.colorScheme.primary else Color.Transparent, RoundedCornerShape(24.dp))) { Text(label) }
}
@Composable fun Bluefin(television: Boolean, model: LibraryModel = viewModel()) {
    var accountScreen by rememberSaveable { mutableStateOf(false) }
    var downloadsScreen by remember { mutableStateOf(false) }
    var queueIndex by remember { mutableStateOf<Int?>(null) }
    var offline by remember { mutableStateOf(false) }
    var playing by remember { mutableStateOf<LibraryItem?>(null) }
    var queueScreen by remember { mutableStateOf(false) }
    val meshInbox = (LocalContext.current as? MainActivity)?.meshInbox
    LaunchedEffect(meshInbox?.openRequested) {
        if (meshInbox?.openRequested == true) {
            playing = null
            queueIndex = null
            accountScreen = true
            downloadsScreen = false
            queueScreen = false
            meshInbox.opened()
        }
    }
    val current = playing
    if (current != null) {
        key(current.id) { PlaybackScreen(current, model, offline, queueIndex?.let { model.queue.drop(it).takeWhile { song -> song.audio } } ?: listOf(current)) { ended ->
            val next = queueIndex?.plus(1)
            if (ended && next != null && next < model.queue.size) { queueIndex = next; playing = model.queue[next] }
            else { playing = null; queueIndex = null }
        } }
        return
    }
    BackHandler(enabled = accountScreen || downloadsScreen || queueScreen || model.canGoBack) {
        when {
            accountScreen -> accountScreen = false
            downloadsScreen -> downloadsScreen = false
            queueScreen -> queueScreen = false
            else -> model.goBack()
        }
    }
    val disconnected = model.core.account == null && !model.demo
    val openConnection = { accountScreen = true; downloadsScreen = false; queueScreen = false }
    val browse: (String) -> Unit = { name ->
        accountScreen = false; downloadsScreen = false; queueScreen = false; model.openSection(name)
    }
    NativeNavigationScaffold(
        television = television,
        selected = model.section,
        connected = model.core.account != null,
        onSection = browse,
        onConnect = openConnection,
        onUtility = { name ->
            accountScreen = false; downloadsScreen = false; queueScreen = false
            when (name) {
                "Search" -> model.openSection("Search")
                "Collections" -> model.openSection("Library")
                "Queue" -> queueScreen = true
                "Downloads" -> { downloadsScreen = true; if (model.core.account != null) model.downloads() }
                else -> accountScreen = true
            }
        }
    ) {
        Column(Modifier.fillMaxSize().padding(horizontal = if (television) 28.dp else 16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            if (model.demo) Text("Sample library", style = MaterialTheme.typography.labelLarge)
            model.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            if (model.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
            when {
                accountScreen -> AccountScreen(model, television) { accountScreen = false }
                downloadsScreen && disconnected -> ConnectionExplainer("Downloads", "Connect a library to save permitted audio for offline listening.", openConnection)
                downloadsScreen -> Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text("Offline audio", style = MaterialTheme.typography.headlineMedium)
                    Text("Downloads stay in app-private storage for this account. Server download rights are required.")
                    Action("Refresh", !model.demo) { model.downloads() }
                    model.downloads.forEach { raw ->
                        val v = JSONObject(raw); val id = v.optString("itemId")
                        Text("${v.optString("name", id)} · ${v.optString("state")} · ${v.optLong("bytes")} bytes")
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Action("Play downloaded", v.optString("state") == "completed") {
                                queueIndex = null; offline = true
                                playing = LibraryItem(id, v.optJSONObject("item")?.optString("Name", id) ?: id, "Audio")
                            }
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                Action("Cancel") { model.downloads("downloadCancel", id) }
                                Action("Remove") { model.downloads("downloadRemove", id) }
                            }
                        }
                    }
                    if (model.downloads.isEmpty()) Text("No downloaded audio.")
                }
                queueScreen && disconnected -> ConnectionExplainer("Your play queue", "Connect a library and add media from its details to build a play queue.", openConnection)
                queueScreen -> Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text("Play queue", style = MaterialTheme.typography.headlineMedium)
                    if (model.queue.isEmpty()) Text("Add a movie, episode, song or channel from its detail page.")
                    LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        items(model.queue.withIndex().toList(), key = { it.index }) { indexed ->
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                Action("Play ${indexed.value.name}") { offline = false; queueIndex = indexed.index; playing = indexed.value }
                                Action("Remove") { model.remove(indexed.index) }
                            }
                        }
                    }
                }
                disconnected && model.section == "Home" -> DisconnectedHome(model, television, openConnection, browse)
                (model.section == "Search" || disconnected && model.section in setOf("Movies", "TV Shows", "Music")) && model.selected == null ->
                    SearchResultsScreen(model, television) { offline = false; queueIndex = null; playing = it }
                disconnected -> ConnectionExplainer(model.section, when (model.section) {
                    "Sports" -> "Connect a library with sports listings to find games and channels you can watch."
                    "Live TV" -> "Connect a library with Live TV to browse its channels and program guide."
                    else -> "Connect a library to browse your movies, shows, music and saved collections."
                }, openConnection)
                model.unifiedMusicRoot && !model.demo && model.core.account != null -> UnifiedMusicScreen(model, television) { item ->
                    if (item.audio) { offline = false; queueIndex = null; playing = item } else model.select(item)
                }
                else -> {
                    Text(model.section, style = MaterialTheme.typography.headlineMedium)
                    val detail = model.selected
                    if (detail != null) {
                        Detail(detail, model, { offline = false; queueIndex = null; playing = detail })
                    } else if (model.section == "Home") {
                        LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(20.dp)) {
                            items(model.homeShelves) { shelf ->
                                Text(shelf.title, style = MaterialTheme.typography.titleLarge)
                                LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                    items(shelf.items, key = { it.id }) { item ->
                                        Box(Modifier.width(if (television) 240.dp else 160.dp)) {
                                            LibraryTile(item, model) { model.select(item) }
                                        }
                                    }
                                }
                            }
                        }
                        if (model.homeShelves.isEmpty() && !model.busy) Text("Your Home fills from the media and activity on your server.")
                    } else if (model.section == "Sports") {
                        LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            items(model.sportsListings) { listing ->
                                Text(listing.first, style = MaterialTheme.typography.titleMedium)
                                listing.second?.let { channel -> Action("View " + channel.name) { model.select(channel) } }
                            }
                        }
                        if (model.sportsListings.isEmpty() && !model.busy) Text("No sports listings are available from this server.")
                    } else {
                        LazyVerticalGrid(columns = GridCells.Adaptive(if (television) 240.dp else 160.dp), modifier = Modifier.weight(1f),
                            horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            items(model.rows, key = { it.id }) { item -> LibraryTile(item, model) { model.select(item) } }
                        }
                        if (model.rows.isEmpty() && !model.busy) Text("No items found.")
                        if (model.hasMore) Action("Load more", !model.busy) { model.more() }
                    }
                }
            }
        }
    }
}
@Composable private fun DisconnectedHome(
    model: LibraryModel,
    television: Boolean,
    connect: () -> Unit,
    browse: (String) -> Unit
) {
    var category by remember { mutableStateOf("Movies") }
    val query = when (category) {
        "TV Shows" -> "Planet Earth"
        "Music" -> "Miles Davis"
        else -> "Spirited Away"
    }
    val openCopy: (LibraryItem) -> Unit = { if (model.core.account != null) model.select(it) }
    LazyColumn(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(20.dp),
        contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(if (television) 28.dp else 20.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                    Text("Movies, shows and music", style = MaterialTheme.typography.headlineMedium)
                    Text("Find something you love. Browse public catalogs now, or connect a library to bring your own collection to Bluefin.")
                    Button(onClick = connect) { Text("Connect") }
                    OutlinedButton(onClick = { browse("Search") }) { Text("Search all media") }
                }
            }
        }
        item {
            Text("Start exploring", style = MaterialTheme.typography.titleLarge)
            Row(Modifier.horizontalScroll(rememberScrollState()).focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf("Movies", "TV Shows", "Music").forEach { name ->
                    FilterChip(selected = category == name, onClick = { category = name }, label = { Text(name) })
                }
            }
            Text("A starting point: “$query”. These are live catalog search results.", style = MaterialTheme.typography.bodyMedium)
        }
        item(key = category) {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                when (category) {
                    "TV Shows" -> PublicTvResults(model.core, query, openCopy)
                    "Music" -> PublicMusicResults(model.core, query, openCopy)
                    else -> PublicFilmResults(model.core, query, openCopy)
                }
                OutlinedButton(onClick = { browse(category) }) { Text("Explore ${category.lowercase()}") }
            }
        }
        item {
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text("Your collection belongs here", style = MaterialTheme.typography.titleLarge)
                    Text("Connect with a Bluefin QR code or connection code, or use a server address. Available sign-in options can include a password, passkey or Quick Connect.")
                    OutlinedButton(onClick = connect) { Text("Connect") }
                }
            }
        }
    }
}

@Composable private fun ConnectionExplainer(title: String, message: String, connect: () -> Unit) {
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(vertical = 20.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Text(title, style = MaterialTheme.typography.headlineMedium)
        Text(message, style = MaterialTheme.typography.bodyLarge)
        Button(onClick = connect) { Text("Connect") }
        Text("You can keep exploring public catalogs from Home, Movies, TV Shows or Music.",
            style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable private fun SearchResultsScreen(model: LibraryModel, television: Boolean, play: (LibraryItem) -> Unit) {
    var term by rememberSaveable(model.section) { mutableStateOf(model.query) }
    val search = remember { FocusRequester() }
    val filters = model.searchFilters
    val openCatalogCopy: (LibraryItem) -> Unit = { item ->
        if (item.playable) play(item) else model.select(item)
    }
    val connected = model.core.account != null
    val catalogQuery = model.query.ifBlank {
        if (!connected && !model.demo && model.section != "Search") when (filters.scope) {
            MediaSearchScope.SHOWS -> "Planet Earth"
            MediaSearchScope.MUSIC -> "Miles Davis"
            else -> "Spirited Away"
        } else ""
    }
    val publicSearch = !model.demo && filters.studio == null && filters.tag == null && filters.collection == null && catalogQuery.length >= 2
    LazyColumn(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item(key = "search-controls") {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                TextEntry(term, { term = it }, "Search titles, artists, and channels", television,
                    modifier = Modifier.fillMaxWidth(), next = if (!model.busy) search else null)
                Action("Search", !model.busy, Modifier.focusRequester(search)) { model.submitSearch(term) }
                if (connected || model.demo) SearchRefinements(model)
                else {
                    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        listOf(MediaSearchScope.ALL, MediaSearchScope.MOVIES, MediaSearchScope.SHOWS, MediaSearchScope.MUSIC).forEach { scope ->
                            FilterChip(selected = filters.scope == scope, onClick = { model.refine(MediaSearchFilters(scope = scope)) },
                                label = { Text(when (scope) {
                                    MediaSearchScope.ALL -> "All media"
                                    MediaSearchScope.MOVIES -> "Movies"
                                    MediaSearchScope.SHOWS -> "TV Shows"
                                    else -> "Music"
                                }) })
                        }
                    }
                    if (model.query.isBlank() && catalogQuery.isNotEmpty()) Text("A starting point: “$catalogQuery”. Search for any title above.",
                        style = MaterialTheme.typography.bodyMedium)
                    else if (model.query.length < 2) Text("Search public catalogs for a movie, show, artist, album or song.")
                }
            }
        }
        if (publicSearch && filters.scope in listOf(MediaSearchScope.ALL, MediaSearchScope.SHOWS)) {
            item(key = "public-tv") { Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                PublicTvResults(model.core, catalogQuery, openCatalogCopy)
            } }
        }
        if (publicSearch && filters.scope in listOf(MediaSearchScope.ALL, MediaSearchScope.MOVIES)) {
            item(key = "public-films") { Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                PublicFilmResults(model.core, catalogQuery, openCatalogCopy)
            } }
        }
        if (publicSearch && filters.scope in listOf(MediaSearchScope.ALL, MediaSearchScope.MUSIC)) {
            item(key = "public-music") { Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                PublicMusicResults(model.core, catalogQuery, openCatalogCopy)
            } }
        }
        if (connected || model.demo) {
            item(key = "library-label") { Text(if (model.demo) "Sample library" else "Your library", style = MaterialTheme.typography.titleLarge) }
            items(model.rows, key = { "library-" + it.id }) { item -> LibraryTile(item, model) { model.select(item) } }
            if (model.rows.isEmpty() && !model.busy) item { Text("No matching items in your library.") }
            if (model.hasMore) item { Action("Load more", !model.busy) { model.more() } }
        }
    }
}
@Composable private fun PublicTvResults(core: CoreClient, query: String, openCopy: (LibraryItem) -> Unit) {
    var selected by remember(query) { mutableStateOf<PublicTvTitle?>(null) }
    var titles by remember(query) { mutableStateOf<List<PublicTvTitle>?>(null) }
    var failed by remember(query) { mutableStateOf(false) }
    LaunchedEffect(core, query) {
        try {
            titles = core.publicTvSearch(query)
        } catch (error: CancellationException) {
            throw error
        } catch (_: Exception) {
            failed = true
        }
    }
    Text("TV catalog", style = MaterialTheme.typography.titleLarge)
    val results = titles
    when {
        failed -> Text("Could not load TVmaze results.")
        results == null -> Text("Searching TV catalog…")
        results.isEmpty() -> Text("No matches from TVmaze.")
        else -> {
            LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                items(results, key = { it.id }) { item ->
                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                        PublicTvArtwork(item, Modifier.width(60.dp).height(84.dp))
                        Action(listOfNotNull(item.name, item.year).joinToString(" · ")) {
                            selected = item
                        }
                    }
                }
            }
        }
    }
    selected?.let { title ->
        PublicMediaDetails(core, title.id.toString(), "series", title.name, title.imdbId, title.artwork,
            null, title.details, openCopy, { selected = null })
    }
}
@Composable private fun PublicFilmResults(core: CoreClient, query: String, openCopy: (LibraryItem) -> Unit) {
    var titles by remember(query) { mutableStateOf<List<PublicFilmTitle>?>(null) }
    var failed by remember(query) { mutableStateOf(false) }
    var selected by remember(query) { mutableStateOf<PublicFilmTitle?>(null) }
    LaunchedEffect(core, query) {
        try { titles = core.publicFilmSearch(query) }
        catch (error: CancellationException) { throw error }
        catch (_: Exception) { failed = true }
    }
    Text("Film catalog", style = MaterialTheme.typography.titleLarge)
    val results = titles
    when {
        failed -> Text("Could not load film results.")
        results == null -> Text("Searching film catalog…")
        results.isEmpty() -> Text("No matches from Wikidata.")
        else -> LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            items(results, key = { it.id }) { item ->
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    PublicCatalogArtwork(item.artwork, Modifier.width(60.dp).height(84.dp))
                    Action(item.name) { selected = item }
                }
            }
        }
    }
    selected?.let { title ->
        PublicMediaDetails(core, title.id, "movie", title.name, null, title.artwork,
            title.artworkCredit, title.details, openCopy, { selected = null })
    }
}
@Composable private fun PublicMediaDetails(
    core: CoreClient, id: String, kind: String, name: String, imdbId: String?,
    artwork: String?, credit: PublicArtworkCredit?, initial: PublicTitleSources?,
    openCopy: (LibraryItem) -> Unit, dismiss: () -> Unit
) {
    val context = LocalContext.current
    var sources by remember(id, kind) { mutableStateOf<PublicTitleSources?>(null) }
    var failure by remember(id, kind) { mutableStateOf<String?>(null) }
    LaunchedEffect(core, id, kind) {
        try { sources = core.publicTitleSources(id, kind, imdbId) }
        catch (error: CancellationException) { throw error }
        catch (_: Exception) { failure = "Provider lookup is temporarily unavailable." }
    }
    val destinations = (sources?.links.orEmpty() + initial?.links.orEmpty()).distinctBy { it.url }
    val libraryIdentity = videoCatalogLibraryIdentity(kind, initial, imdbId, sources)
    val credits = sources?.credits.orEmpty()
    val open: (String) -> Unit = { url ->
        runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) }
            .onFailure { failure = "Could not open this destination." }
    }
    Dialog(onDismissRequest = dismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize()) {
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(24.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Action("Back", click = dismiss)
                Text(name, style = MaterialTheme.typography.headlineLarge)
                PublicCatalogArtwork(artwork, Modifier.width(130.dp).height(182.dp))
                credit?.let {
                    TextButton(onClick = { open(it.url) }) { Text(it.author) }
                    it.licenseUrl?.let { license -> TextButton(onClick = { open(license) }) { Text(it.license) } }
                }
                (sources?.description ?: initial?.description)?.let { Text(it) }
                CatalogLibrarySection(core, libraryIdentity) { item ->
                    dismiss()
                    openCopy(item)
                }
                if (libraryIdentity != null) CatalogOffersSection(core, libraryIdentity)
                else if (sources != null) Text("Regional availability needs a verified catalog match for this title.")
                if (destinations.isNotEmpty()) {
                    Text("Title links", style = MaterialTheme.typography.titleLarge)
                    destinations.forEach { link -> Action("Open on " + link.provider) { open(link.url) } }
                }
                failure?.let { Text(it) }
                if (sources == null && failure == null) Text("Loading title details…")
                if (credits.isNotEmpty()) {
                    Text("Credits", style = MaterialTheme.typography.titleLarge)
                    credits.forEach { Text(it.name + " · " + it.role) }
                }
            }
        }
    }
}
@Composable private fun SearchRefinements(model: LibraryModel) {
    val filters = model.searchFilters
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        SearchChoice(filters.scope.title, MediaSearchScope.entries.map { it.title }) { index ->
            model.refine(filters.copy(scope = MediaSearchScope.entries[index]))
        }
        SearchChoice(filters.studio?.name ?: "All studios", listOf("All studios") + model.searchFacets.studios.map { it.name }) { index ->
            model.refine(filters.copy(studio = model.searchFacets.studios.getOrNull(index - 1)))
        }
        SearchChoice(filters.tag ?: "All tags / services", listOf("All tags / services") + model.searchFacets.tags) { index ->
            model.refine(filters.copy(tag = model.searchFacets.tags.getOrNull(index - 1)))
        }
        SearchChoice(filters.collection?.name ?: "All collections", listOf("All collections") + model.searchFacets.collections.map { it.name }) { index ->
            model.refine(filters.copy(collection = model.searchFacets.collections.getOrNull(index - 1)))
        }
    }
    Text("Studios, service tags and collections come from your server's media metadata.", style = MaterialTheme.typography.bodySmall)
    model.facetsMessage?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
}
@Composable private fun SearchChoice(label: String, choices: List<String>, choose: (Int) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    Box {
        OutlinedButton(onClick = { expanded = true }) { Text(label) }
        DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
            choices.forEachIndexed { index, title ->
                DropdownMenuItem(text = { Text(title) }, onClick = { expanded = false; choose(index) })
            }
        }
    }
}
@Composable private fun LibraryTile(item: LibraryItem, model: LibraryModel, click: () -> Unit) {
    var focus by remember { mutableStateOf(false) }
    Card(onClick = click, modifier = Modifier.fillMaxWidth().onFocusChanged { focus = it.hasFocus }
        .border(if (focus) 3.dp else 0.dp, if (focus) MaterialTheme.colorScheme.primary else Color.Transparent, RoundedCornerShape(12.dp))) {
        Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            val aspect = when (item.type) {
                "Movie", "Series", "Season" -> 2f / 3f
                "MusicAlbum", "MusicArtist", "Audio" -> 1f
                else -> 16f / 9f
            }
            Box(Modifier.fillMaxWidth().aspectRatio(aspect).clip(RoundedCornerShape(12.dp))
                .background(Brush.linearGradient(listOf(MaterialTheme.colorScheme.surfaceVariant, MaterialTheme.colorScheme.surface, MaterialTheme.colorScheme.background)))) {
                ItemArtwork(item, model, Modifier.fillMaxSize())
            }
            Text(item.name, style = MaterialTheme.typography.titleMedium, maxLines = 2)
        }
    }
}
@Composable private fun Detail(item: LibraryItem, model: LibraryModel, play: () -> Unit) {
    val context = LocalContext.current
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Text(item.name, style = MaterialTheme.typography.headlineLarge)
        Text(item.type, color = MaterialTheme.colorScheme.primary)
        Text(item.overview.ifEmpty { "No description available." })
        if (item.playable) {
            Action(if (item.ticks > 0) "Resume" else "Play", click = play)
            Action("Add to queue") { model.add(item) }
        } else Action("Browse contents") { model.children(item) }
        if (item.audio) Action("Download audio", !model.busy) { model.download(item) }
        item.catalogIdentity?.let { CatalogOffersSection(model.core, it) }
        item.providerLinks.forEach { (name, url) ->
            Action("Open $name") {
                if (safeProviderUrl(url)) runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) }
                    .onFailure { model.message("No app is available to open this provider page.") }
            }
        }
        model.guide.forEach { Text(it) }
        if (item.type == "TvChannel") Text("Playback requires a server-authorized tuner or provider source. This app does not supply broadcasts.")
        Action("Back", click = model::goBack)
    }
}
@Composable private fun AccountScreen(model: LibraryModel, television: Boolean, done: () -> Unit) {
    val meshInbox = (LocalContext.current as? MainActivity)?.meshInbox
    val mesh = rememberMeshConnection(model.core, meshInbox) { visible ->
        model.accountReady { if (visible) done() }
    }
    var licenses by rememberSaveable { mutableStateOf(false) }
    val incomingSequence = meshInbox?.first?.sequence
    LaunchedEffect(incomingSequence) {
        if (incomingSequence != null) licenses = false
    }
    if (licenses) { LegalNotices { licenses = false }; return }
    var server by rememberSaveable { mutableStateOf("") }
    var user by rememberSaveable { mutableStateOf("") }
    // Passwords deliberately never use saved instance state.
    var password by remember { mutableStateOf("") }
    var connection by remember { mutableStateOf<AndroidAccountOptions?>(null) }
    var checking by remember { mutableStateOf(false) }
    var mode by remember { mutableStateOf("") }
    var status by remember { mutableStateOf("") }
    var connectGeneration by remember { mutableIntStateOf(0) }
    LaunchedEffect(connectGeneration) {
        if (connectGeneration == 0) return@LaunchedEffect
        checking = true
        status = ""
        try {
            val address = server.trim().let { if (it.contains("://")) it else "https://$it" }.trimEnd('/')
            val info = model.core.accountRequest(address, "info")
            check(info.has("Id") || info.has("ServerName")) { "The address did not return media server information." }
            val options = try {
                model.core.accountRequest(address, "accountOptions")
            } catch (error: CancellationException) { throw error }
            catch (_: Exception) {
                val legacy = runCatching { model.core.accountRequest(address, "quickConnectEnabled") }.getOrNull()
                JSONObject().put("quickConnect", legacy?.optBoolean("enabled") == true)
            }
            connection = AndroidAccountOptions(address, info.optString("ServerName", "Sign in"), options)
        } catch (error: CancellationException) { throw error }
        catch (error: Exception) { status = error.message ?: "Could not connect to this server." }
        finally { checking = false }
    }
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.TopCenter) {
        Column(Modifier.widthIn(max = if (television) 800.dp else 560.dp).fillMaxWidth()
            .verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(if (model.core.account == null) "Connect" else "Settings", style = MaterialTheme.typography.headlineMedium)
            TextButton(onClick = done) { Text("Done") }
            Action("Software licenses") { licenses = true }
            if (model.demo) {
                Text("You are exploring a sample library.")
                Action("Leave sample library") { model.leavePreview(); done() }
            }
            meshInbox?.notice?.let { notice ->
                Text(notice, color = MaterialTheme.colorScheme.error)
                TextButton(onClick = meshInbox::clearNotice) { Text("Dismiss") }
            }
            if (model.core.account != null) mesh.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            if (model.core.account != null && !model.cleanupPending && !model.core.cleanupPending) {
                var peer by remember { mutableStateOf("") }
                var address by remember { mutableStateOf("") }
                val peerFocus = remember { FocusRequester() }
                val addressFocus = remember { FocusRequester() }
                val pinFocus = remember { FocusRequester() }
                val httpsFocus = remember { FocusRequester() }
                val signOutFocus = remember { FocusRequester() }
                MusicServicesHandoff(model.core.account, television)
                val legacyRoute = model.core.account?.meshSessionId == null
                if (legacyRoute) {
                    Text("Optional pinned Iroh route · obtain and verify the peer ID independently")
                    TextEntry(peer, { peer = it }, "Verified peer ID", television,
                        Modifier.fillMaxWidth().focusRequester(peerFocus), next = addressFocus,
                        imeAction = ImeAction.Next)
                    TextEntry(address, { address = it }, "Numeric IP:port", television,
                        Modifier.fillMaxWidth().focusRequester(addressFocus), next = pinFocus,
                        previous = peerFocus, keyboardType = KeyboardType.Uri)
                    Action("Use pinned route", modifier = if (television) Modifier.focusRequester(pinFocus)
                        .focusProperties { up = addressFocus; down = httpsFocus } else Modifier) {
                        model.pinIroh(peer.trim(), address.trim())
                    }
                    Action("Use standard HTTPS", modifier = if (television) Modifier.focusRequester(httpsFocus)
                        .focusProperties { up = pinFocus; down = if (model.busy) FocusRequester.Default else signOutFocus } else Modifier) {
                        model.clearIroh()
                    }
                } else {
                    Text("Connected securely with your Bluefin invitation.")
                }
                Action("Sign out", !model.busy, if (television) Modifier.focusRequester(signOutFocus)
                    .focusProperties { up = if (legacyRoute) httpsFocus else FocusRequester.Default } else Modifier) { password = ""; model.signOut(); done() }
            } else if (model.cleanupPending || model.core.cleanupPending) {
                Text(model.core.cleanupMessage.ifBlank { model.cleanupMessage })
                Action("Finish sign out / retry cleanup", !model.busy) { password = ""; model.signOut() }
            } else {
                MeshConnect(mesh, television) {
                    val connected = connection
                    if (connected == null) {
                        val continueFocus = remember { FocusRequester() }
                        val canContinue = NativeCore.available && !checking && server.isNotBlank()
                        Text("Connect to your server")
                        TextEntry(server, { server = it }, "HTTPS server URL", television,
                            Modifier.fillMaxWidth(), next = if (canContinue) continueFocus else null,
                            imeAction = ImeAction.Done, keyboardType = KeyboardType.Uri)
                        Action(if (checking) "Connecting…" else "Continue", canContinue,
                            Modifier.focusRequester(continueFocus)) { connectGeneration++ }
                    } else {
                        Text(connected.name, style = MaterialTheme.typography.headlineSmall)
                        when (mode) {
                            "" -> {
                                Action("Sign in") { mode = "password" }
                                if (connected.options.optBoolean("passkeys")) Action("Sign in with a passkey") { mode = "passkey" }
                                if (connected.options.optBoolean("quickConnect")) Action("Quick Connect") { mode = "code" }
                                if (connected.options.optBoolean("allowSignups")) Action("Create account") { mode = "create" }
                            }
                            "passkey", "code" -> AndroidAccountChallenge(mode, connected.address, model.core, television) {
                                model.accountReady(done)
                            }
                            else -> {
                                val creating = mode == "create"
                                val userFocus = remember { FocusRequester() }
                                val passwordFocus = remember { FocusRequester() }
                                val submitFocus = remember { FocusRequester() }
                                val admitted = !model.busy && user.isNotBlank() &&
                                    password.length >= if (creating) 15 else 1
                                TextEntry(user, { user = it }, "Username", television,
                                    Modifier.fillMaxWidth().focusRequester(userFocus), next = passwordFocus, imeAction = ImeAction.Next)
                                TextEntry(password, { password = it }, "Password", television,
                                    Modifier.fillMaxWidth().focusRequester(passwordFocus), next = if (admitted) submitFocus else null,
                                    previous = userFocus, keyboardType = KeyboardType.Password, secret = true)
                                if (creating) Text("Use at least 15 characters. Your server administrator can grant library access.")
                                Action(if (creating) "Create account" else "Sign in", admitted, Modifier.focusRequester(submitFocus)) {
                                    val submitted = password
                                    password = ""
                                    model.login(connected.address, user, submitted, creating, onRefused = {
                                        mode = ""; connectGeneration++
                                    }, done = done)
                                }
                            }
                        }
                        if (mode.isNotEmpty()) Action("Back to sign-in options", !model.busy) { mode = ""; password = "" }
                        Action("Change server", !model.busy && !checking && mode !in setOf("passkey", "code")) {
                            connection = null; mode = ""; user = ""; password = ""; status = ""
                        }
                    }
                    if (status.isNotEmpty()) Text(status, color = MaterialTheme.colorScheme.error)
                    if (!NativeCore.available) {
                        Text("Server playback is unavailable in this build.",
                            color = MaterialTheme.colorScheme.error)
                    }
                }
                if (!model.demo) {
                    TextButton(onClick = { model.explorePreview(); done() }) { Text("Explore the sample library") }
                }
            }
        }
    }
}

private data class AndroidAccountOptions(val address: String, val name: String, val options: JSONObject)

@Composable private fun AndroidAccountChallenge(mode: String, server: String, core: CoreClient, television: Boolean, done: () -> Unit) {
    val context = LocalContext.current
    val host = context as? MainActivity
    val appearanceOwner = remember(mode, server) { Any() }
    if (mode == "passkey") DisposableEffect(host, appearanceOwner) {
        host?.passkeyAppearanceOwner = appearanceOwner
        onDispose { host?.let { if (it.passkeyAppearanceOwner === appearanceOwner) it.passkeyAppearanceOwner = null } }
    }
    val dark = isSystemInDarkTheme()
    val latestDark by rememberUpdatedState(dark)
    var status by remember(mode, server) { mutableStateOf("Preparing sign-in…") }
    var code by remember(mode, server) { mutableStateOf("") }
    var page by remember(mode, server) { mutableStateOf<URI?>(null) }
    var qrUrl by remember(mode, server) { mutableStateOf<URI?>(null) }
    var imageError by remember(mode, server) { mutableStateOf("") }
    val images = remember(mode, server) { mutableStateMapOf<Boolean, android.graphics.Bitmap>() }
    val imageFetch = remember(mode, server) { Mutex() }
    LaunchedEffect(qrUrl, dark) {
        val target = qrUrl ?: return@LaunchedEffect
        imageError = ""
        if (images.containsKey(dark)) return@LaunchedEffect
        try {
            val next = imageFetch.withLock { fetchPasskeyQr(target, dark) }
            if (qrUrl == target) images[dark] = next
        } catch (error: CancellationException) { throw error }
        catch (_: Exception) { if (qrUrl == target) imageError = "The QR image could not load. Try the other sign-in options." }
    }
    LaunchedEffect(mode, server) {
        val owner = coroutineContext[Job]
        val device = UUID.randomUUID().toString()
        val passkey = mode == "passkey"
        var proof: JSONObject? = null
        var completed = false
        try {
            val challenge = core.accountRequest(server, if (passkey) "passkeyInitiate" else "quickConnectInitiate",
                JSONObject().put("deviceId", device))
            val secret = if (passkey) null else challenge.getString("Secret")
            if (passkey) {
                proof = challenge.getJSONObject("proof")
                val base = "${server.trimEnd('/')}/Bluefin/Accounts/Passkey"
                val url = challenge.getString("url")
                val qr = challenge.getString("qr_url")
                check(url.startsWith("$base#") && url.removePrefix("$base#").matches(Regex("[a-f0-9]{32}")) &&
                    qr == "$base/QR/${url.substringAfter('#')}") { "Invalid passkey link." }
                page = URI(url)
                val canonicalQr = URI(qr)
                val initialAppearance = latestDark
                images[initialAppearance] = imageFetch.withLock { fetchPasskeyQr(canonicalQr, initialAppearance) }
                qrUrl = canonicalQr
            }
            code = challenge.getString(if (passkey) "code" else "Code")
            status = if (passkey) "Confirm the code in your browser." else "Enter this code in a client signed in to your server."
            repeat(98) {
                delay(3000)
                val fields = if (passkey) JSONObject().put("proof", proof) else JSONObject().put("secret", secret).put("deviceId", device)
                if (passkey || core.accountRequest(server, "quickConnectStatus", fields).optBoolean("Authenticated")) {
                    val accepted = withContext(NonCancellable) {
                        core.exchangeSignIn(server, device, if (passkey) "passkeyExchange" else "quickConnectAuthenticate", fields)
                            .also { accepted ->
                                completed = accepted
                                if (accepted && owner?.isActive == false) core.logout()
                            }
                    }
                    if (accepted && owner?.isActive != false) { done(); return@LaunchedEffect }
                }
            }
            status = "This sign-in request expired."
        } catch (error: CancellationException) { throw error }
        catch (error: Exception) { status = error.message ?: "Sign in failed." }
        finally {
            host?.let { if (it.passkeyAppearanceOwner === appearanceOwner) it.passkeyAppearanceOwner = null }
            qrUrl = null
            images.clear()
            if (!completed && proof != null) {
                withContext(NonCancellable) {
                    runCatching { core.accountRequest(server, "passkeyCancel", JSONObject().put("proof", proof)) }
                }
            }
        }
    }
    Text(status)
    if (code.isNotEmpty()) Text(code, style = MaterialTheme.typography.headlineMedium)
    if (qrUrl != null) PasskeyQrImage(images[dark], imageError, dark, television)
    if (!television) page?.let { target ->
        Action("Open passkey page") { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(target.toString()))) }
    }
}


private suspend fun fetchPasskeyQr(canonicalQr: URI, dark: Boolean): android.graphics.Bitmap = withContext(Dispatchers.IO) {
    // The caller has already checked the exact bare route against the passkey page.
    val appearance = if (dark) "dark" else "light"
    val connection = URI("$canonicalQr?appearance=$appearance").toURL().openConnection() as HttpURLConnection
    connection.instanceFollowRedirects = false
    connection.connectTimeout = 5000
    connection.readTimeout = 5000
    try {
        check(connection.responseCode == 200 && connection.contentType == "image/png")
        val data = ByteArray(65_537)
        var size = 0
        connection.inputStream.use { input ->
            while (size < data.size) {
                val n = input.read(data, size, data.size - size)
                if (n < 0) break
                size += n
            }
        }
        check(size < data.size)
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(data, 0, size, bounds)
        check(bounds.outMimeType == "image/png" && bounds.outWidth in 1..4096 && bounds.outHeight in 1..4096 &&
            bounds.outWidth.toLong() * bounds.outHeight <= 8L * 1024 * 1024)
        checkNotNull(BitmapFactory.decodeByteArray(data, 0, size)) { "The QR image could not be decoded." }
    } finally { connection.disconnect() }
}

@Composable internal fun PasskeyQrImage(image: android.graphics.Bitmap?, error: String, dark: Boolean, television: Boolean) {
    var expanded by remember { mutableStateOf(false) }
    val enlargeFocus = remember { FocusRequester() }
    val doneFocus = remember { FocusRequester() }
    val minimumWidth = with(LocalDensity.current) { 320.toDp() }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val width = minOf(maxWidth, maxOf(320.dp, minimumWidth))
        if (image != null) Image(image.asImageBitmap(), contentDescription = "Scan to sign in with a passkey",
            modifier = Modifier.width(width).aspectRatio(image.width.toFloat() / image.height), contentScale = ContentScale.Fit)
        else Text(error.ifEmpty { "Preparing QR image…" })
    }
    Action("Show larger QR code", image != null, Modifier.focusRequester(enlargeFocus)) { expanded = true }
    if (expanded) key(dark) {
        Dialog(onDismissRequest = { expanded = false }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
            Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing)) {
                    Row(Modifier.fillMaxWidth().padding(16.dp), horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically) {
                        Text("Sign-in QR code", modifier = Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
                        Action("Done", modifier = Modifier.focusRequester(doneFocus)) { expanded = false }
                    }
                    if (image != null) Image(image.asImageBitmap(), contentDescription = "Full-size Bluefin sign-in QR code",
                        modifier = Modifier.fillMaxWidth().weight(1f), contentScale = ContentScale.Fit)
                    else Box(Modifier.fillMaxWidth().weight(1f), contentAlignment = Alignment.Center) {
                        Text(error.ifEmpty { "Preparing QR image…" })
                    }
                }
            }
            LaunchedEffect(Unit) { if (television) doneFocus.requestFocus() }
        }
    }
}
