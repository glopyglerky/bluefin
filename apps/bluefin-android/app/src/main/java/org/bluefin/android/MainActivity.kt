package org.bluefin.android

import android.content.Intent
import androidx.compose.foundation.Image
import androidx.compose.ui.graphics.asImageBitmap
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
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
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import kotlinx.coroutines.launch
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.lifecycle.ViewModelProvider
import org.json.JSONObject

class MainActivity : ComponentActivity() {
    private var interfaceMode = Configuration.UI_MODE_TYPE_UNDEFINED
    private var nightMode = Configuration.UI_MODE_NIGHT_UNDEFINED
    internal var passkeyAppearanceOwner: Any? = null
    internal lateinit var meshInbox: MeshIntentInbox
        private set

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        meshInbox = ViewModelProvider(this)[MeshIntentInbox::class.java]
        receiveMeshIntent(intent)
        interfaceMode = resources.configuration.uiMode and Configuration.UI_MODE_TYPE_MASK
        nightMode = resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK
        updateSystemAppearance(resources.configuration)
        setContent {
            MaterialTheme(colorScheme = bluefinColorScheme()) {
                Surface(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing), color = MaterialTheme.colorScheme.background) {
                    BoxWithConstraints(Modifier.fillMaxSize()) {
                        Bluefin(bluefinUsesTelevisionLayout(maxWidth.value, maxHeight.value))
                    }
                }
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
        val nextNight = newConfig.uiMode and Configuration.UI_MODE_NIGHT_MASK
        val nightChanged = nextNight != nightMode
        nightMode = nextNight
        if ((newConfig.uiMode and Configuration.UI_MODE_TYPE_MASK) != interfaceMode ||
            nightChanged && passkeyAppearanceOwner == null) {
            // Keep the existing night-mode ownership rule. Size and orientation never recreate the Activity.
            recreate()
            return
        }
        // Compose reads the new window constraints; selected details, players and pending work keep their owner.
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
    ObserveMeshConnection(model.core)
    ObserveDeviceMeshProtocols(model.core)
    var accountScreen by rememberSaveable { mutableStateOf(false) }
    var deviceLinkScreen by rememberSaveable { mutableStateOf(false) }
    var deviceLinkIssueRequest by remember { mutableLongStateOf(0L) }
    var deviceLinkIssueSerial by remember { mutableLongStateOf(0L) }
    var downloadsScreen by remember { mutableStateOf(false) }
    var queueIndex by remember { mutableStateOf<Int?>(null) }
    var offline by remember { mutableStateOf(false) }
    var playing by remember { mutableStateOf<LibraryItem?>(null) }
    var queueScreen by remember { mutableStateOf(false) }
    var libraryLiveTV by rememberSaveable { mutableStateOf(false) }
    var librariesScreen by rememberSaveable { mutableStateOf(false) }
    var freePlayback by remember { mutableStateOf<FreeLibraryPlayback?>(null) }
    var livePlayback by remember { mutableStateOf<PublicLivePlayback?>(null) }
    var currentMusicOpen by remember { mutableStateOf(false) }
    var pickedMedia by remember { mutableStateOf<PickedDeviceMedia?>(null) }
    val fileContext = LocalContext.current
    val fileScope = rememberCoroutineScope()
    val documentPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) fileScope.launch {
            try { pickedMedia = withContext(Dispatchers.IO) { PickedDeviceMedia.read(fileContext, uri) } }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { model.message(failure.message ?: "The selected file could not open.") }
        }
    }
    val openDeviceMedia: () -> Unit = {
        runCatching { documentPicker.launch(arrayOf("audio/*", "video/*")) }
            .onFailure { model.message("This device has no system document picker. Connect a media library instead.") }
    }
    val meshInbox = (LocalContext.current as? MainActivity)?.meshInbox
    LaunchedEffect(meshInbox?.openRequested) {
        if (meshInbox?.openRequested == true) {
            playing = null
            freePlayback = null
            livePlayback = null
            currentMusicOpen = false
            pickedMedia = null
            librariesScreen = false
            queueIndex = null
            accountScreen = meshInbox.first?.kind == MeshLinkKind.CALLBACK
            deviceLinkScreen = !accountScreen
            downloadsScreen = false
            queueScreen = false
            meshInbox.opened()
        }
    }
    pickedMedia?.let { selected ->
        Dialog(onDismissRequest = { if (pickedMedia == selected) pickedMedia = null },
            properties = DialogProperties(usePlatformDefaultWidth = false)) {
            Surface(Modifier.fillMaxSize()) { key(selected.occurrence) {
                PickedMediaPlaybackScreen(selected, model) { if (pickedMedia == selected) pickedMedia = null }
            } }
        }
    }
    if (currentMusicOpen) {
        Dialog(onDismissRequest = { currentMusicOpen = false },
            properties = DialogProperties(usePlatformDefaultWidth = false)) {
            Surface(Modifier.fillMaxSize()) { CurrentMusicScreen(model) { currentMusicOpen = false } }
        }
    }
    val current = playing
    val publicSelection = freePlayback
    val channelSelection = livePlayback
    if (current != null && (publicSelection != null || channelSelection != null)) {
        // Preserve the public catalog/channel view below the foreground player.
        val close = {
            if (freePlayback == publicSelection && livePlayback == channelSelection) {
                playing = null; freePlayback = null; livePlayback = null; queueIndex = null
            }
        }
        Dialog(onDismissRequest = close, properties = DialogProperties(usePlatformDefaultWidth = false)) {
            Surface(Modifier.fillMaxSize()) {
                key(publicSelection?.key ?: requireNotNull(channelSelection).key) {
                    PlaybackScreen(current, model, freeLibrary = publicSelection, publicChannel = channelSelection) { close() }
                }
            }
        }
    } else if (current != null) {
        key(current.id) { PlaybackScreen(current, model, offline, queueIndex?.let { model.queue.drop(it).takeWhile { song -> song.audio } } ?: listOf(current)) { ended ->
            val next = queueIndex?.plus(1)
            if (ended && next != null && next < model.queue.size) { queueIndex = next; playing = model.queue[next] }
            else { playing = null; queueIndex = null }
        } }
        return
    }
    BackHandler(enabled = deviceLinkScreen || librariesScreen || accountScreen || downloadsScreen || queueScreen || model.canGoBack) {
        when {
            deviceLinkScreen -> deviceLinkScreen = false
            librariesScreen -> librariesScreen = false
            accountScreen -> accountScreen = false
            downloadsScreen -> downloadsScreen = false
            queueScreen -> queueScreen = false
            else -> model.goBack()
        }
    }
    val disconnected = model.core.account == null && !model.demo
    val publicBrowse = disconnected || model.homeLibraryUnavailable
    val openConnection = { deviceLinkIssueRequest = 0; deviceLinkScreen = true; accountScreen = false; downloadsScreen = false; queueScreen = false; librariesScreen = false }
    val openAccount = { accountScreen = true; deviceLinkScreen = false; downloadsScreen = false; queueScreen = false; librariesScreen = false }
    val showDeviceCode = { openConnection(); deviceLinkIssueSerial++; deviceLinkIssueRequest = deviceLinkIssueSerial }
    val openLibraries = { librariesScreen = true; deviceLinkScreen = false; accountScreen = false; downloadsScreen = false; queueScreen = false }
    val playFree: (FreeLibraryPlayback) -> Unit = { selection ->
        currentMusicOpen = false; livePlayback = null; freePlayback = selection; offline = false; queueIndex = null; playing = selection.item.libraryItem
    }
    val browse: (String) -> Unit = { name ->
        deviceLinkScreen = false; accountScreen = false; downloadsScreen = false; queueScreen = false; librariesScreen = false; libraryLiveTV = false; model.openSection(name)
    }
    NativeNavigationScaffold(
        television = television,
        selected = model.section,
        connected = model.core.account != null,
        onSection = browse,
        onConnect = openConnection,
        onLogo = showDeviceCode,
        bottom = { MusicNowPlaying { currentMusicOpen = true } },
        onUtility = { name ->
            deviceLinkScreen = false; accountScreen = false; downloadsScreen = false; queueScreen = false; librariesScreen = false
            when (name) {
                "Libraries & sources" -> librariesScreen = true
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
                deviceLinkScreen -> DeviceLinksScreen(model.core, television, deviceLinkIssueRequest, meshInbox,
                    issueHandled = { request -> if (deviceLinkIssueRequest == request) deviceLinkIssueRequest = 0 }, account = openAccount) { deviceLinkScreen = false }
                librariesScreen -> FreeLibraryManager(model.core, television, openConnection, openDeviceMedia, playFree) { librariesScreen = false }
                accountScreen -> AccountScreen(model, television, openLibraries) { accountScreen = false }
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
                model.section == "Home" && !model.demo && model.selected == null && model.homeShelves.isEmpty() ->
                    FreeLibrariesHome(model.core, television, manage = openLibraries,
                        search = { browse("Search") }, connect = openConnection, play = playFree)
                publicBrowse && !model.demo && model.section in setOf("Movies", "TV Shows", "Music") && model.selected == null && model.query.isBlank() ->
                    FreeLibrariesHome(model.core, television, title = model.section,
                        kinds = when (model.section) { "Movies" -> setOf("movie"); "TV Shows" -> setOf("episode"); else -> setOf("audio", "audiobook", "musicVideo") },
                        manage = openLibraries, search = { browse("Search") }, connect = openConnection, play = playFree)
                (model.section == "Search" || publicBrowse && model.section in setOf("Movies", "TV Shows", "Music")) && model.selected == null ->
                    SearchResultsScreen(model, television, browse, showDeviceCode) { offline = false; queueIndex = null; playing = it }
                model.section == "Live TV" && !model.demo && !libraryLiveTV -> PublicLiveScreen(model, television,
                    openConnection, { libraryLiveTV = true }) { selection ->
                        currentMusicOpen = false; freePlayback = null; livePlayback = selection
                        offline = false; queueIndex = null; playing = selection.channel.item
                    }
                model.section == "Sports" && !model.demo && model.selected == null ->
                    PublicSportsScreen(model, television, openConnection) { model.select(it) }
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
                            item { FreeLibraryShelves(model.core, television, manage = openLibraries, play = playFree) }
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

@Composable private fun SearchResultsScreen(model: LibraryModel, television: Boolean,
    explore: (String) -> Unit, connect: () -> Unit, play: (LibraryItem) -> Unit) {
    val landing = model.section == "Search" && model.query.isBlank()
    var term by rememberSaveable(model.section) { mutableStateOf(model.query) }
    val search = remember { FocusRequester() }
    val filters = model.searchFilters
    val openCatalogCopy: (LibraryItem) -> Unit = { item ->
        if (item.playable) play(item) else model.select(item)
    }
    val connected = model.core.account != null && !model.homeLibraryUnavailable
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
            val controls: @Composable () -> Unit = {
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
            if (landing) SearchBrowseWelcome(television, connect, controls) else controls()
        }
        if (landing) item(key = "search-explore") { SearchBrowseExplore(television, explore) }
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
        if (!landing && (connected || model.demo)) {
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
    openCopy: (LibraryItem) -> Unit, dismiss: () -> Unit, checkLibrary: Boolean = true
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
                if (checkLibrary) {
                    CatalogLibrarySection(core, libraryIdentity) { item ->
                        dismiss()
                        openCopy(item)
                    }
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
@Composable private fun AccountScreen(model: LibraryModel, television: Boolean, libraries: () -> Unit, done: () -> Unit) {
    val accountScope = rememberCoroutineScope()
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
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.TopCenter) {
        Column(Modifier.widthIn(max = if (television) 800.dp else 560.dp).fillMaxWidth()
            .verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(if (model.core.account == null) "Connect" else "Settings", style = MaterialTheme.typography.headlineMedium)
            TextButton(onClick = done) { Text("Done") }
            Action("Libraries & sources") { libraries() }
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
                MusicServicesHandoff(model.core.account, television)
                Text("Connected through the encrypted Bluefin mesh.")
                Action("Sign out", !model.busy) { model.signOut(); done() }
            } else if (model.core.legacyAccountRetained) {
                Text(model.core.cleanupMessage)
                Text("Public libraries and music on this device are still available.")
            } else if (model.core.meshAdmissionNeedsRetry) {
                Text(model.core.cleanupMessage)
                mesh.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                Action("Retry secure connection", !model.busy && !mesh.busy) {
                    accountScope.launch { mesh.resume() }
                }
                Action("Finish sign out / retry cleanup", !model.busy && !mesh.busy) { model.signOut() }
            } else if (model.cleanupPending || model.core.cleanupPending) {
                Text(model.core.cleanupMessage.ifBlank { model.cleanupMessage })
                Action("Finish sign out / retry cleanup", !model.busy) { model.signOut() }
            } else {
                MeshConnect(mesh, television)
                if (!model.demo) {
                    TextButton(onClick = { model.explorePreview(); done() }) { Text("Explore the sample library") }
                }
            }
        }
    }
}

@Composable internal fun PasskeyQrImage(image: android.graphics.Bitmap?, error: String, dark: Boolean, television: Boolean,
    title: String = "Sign-in QR code", description: String = "Scan to sign in with a passkey") {
    var expanded by remember { mutableStateOf(false) }
    val enlargeFocus = remember { FocusRequester() }
    val doneFocus = remember { FocusRequester() }
    val minimumWidth = with(LocalDensity.current) { 320.toDp() }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val width = minOf(maxWidth, maxOf(320.dp, minimumWidth))
        if (image != null) Image(image.asImageBitmap(), contentDescription = description,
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
                        Text(title, modifier = Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
                        Action("Done", modifier = Modifier.focusRequester(doneFocus)) { expanded = false }
                    }
                    if (image != null) Image(image.asImageBitmap(), contentDescription = "Full-size " + description,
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
