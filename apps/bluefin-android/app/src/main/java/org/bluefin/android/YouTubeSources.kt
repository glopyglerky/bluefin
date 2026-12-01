package org.bluefin.android

import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private fun youtubeOriginalPage(input: String): String? = runCatching {
    val uri = Uri.parse(input)
    require(input.length <= 2048 && input.none { it.isISOControl() || it.isWhitespace() })
    require(uri.scheme == "https" && uri.host in setOf("youtube.com", "www.youtube.com", "m.youtube.com", "youtu.be") &&
        uri.userInfo == null && uri.port == -1)
    input
}.getOrNull()

/** Catalog reads and official playback keep the same current source and account fences. */
@Composable internal fun YouTubeSourceScreen(core: CoreClient, initialInput: String = "", sourceId: String? = null,
    done: () -> Unit) {
    val context = LocalContext.current
    val access = rememberFreeLibraryAccess()
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val scope = rememberCoroutineScope()
    val list = rememberLazyListState()
    var draft by remember(initialInput, sourceId) { mutableStateOf(initialInput.take(2048)) }
    var selection by remember(initialInput, sourceId, access) { mutableStateOf<YouTubePublicSelection?>(null) }
    var target by remember(initialInput, sourceId, access) { mutableStateOf<YouTubeEmbedTarget?>(null) }
    var catalog by remember(initialInput, sourceId, access) { mutableStateOf<YouTubeCatalogWindow?>(null) }
    var revision by remember { mutableIntStateOf(0) }
    var problem by remember(initialInput, sourceId) { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var work by remember { mutableStateOf<Job?>(null) }
    var generation by remember { mutableIntStateOf(0) }
    var viewAccount by remember { mutableStateOf(core.account) }
    var foreground by remember { mutableStateOf(lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) }
    var privacy by remember { mutableStateOf(false) }
    fun enabled() = foreground && core.account == viewAccount && access.masterEnabled &&
        (sourceId == null || access.permits(sourceId)) && FreeLibraryPreferences.read(context) == access && !core.cleanupPending
    fun cancel(clear: Boolean) {
        generation++;work?.cancel();work=null;busy=false;target=null
        if (clear) { selection=null;catalog=null;revision++ }
    }
    DisposableEffect(lifecycle, sourceId, access) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_STOP) { foreground=false;cancel(false) }
            else if (event == Lifecycle.Event.ON_START) foreground=true
        }
        val stores = FreeLibraryPreferences.stores(context)
        val listener = android.content.SharedPreferences.OnSharedPreferenceChangeListener { _, _ ->
            if (!enabled()) cancel(true)
        }
        lifecycle.addObserver(observer)
        stores.forEach { it.registerOnSharedPreferenceChangeListener(listener) }
        onDispose {
            generation++;work?.cancel()
            lifecycle.removeObserver(observer)
            stores.forEach { it.unregisterOnSharedPreferenceChangeListener(listener) }
        }
    }
    LaunchedEffect(core, initialInput, sourceId) {
        while (true) {
            if (core.account != viewAccount) { cancel(true);viewAccount=core.account;problem="The account changed. Review this public source again." }
            delay(250)
        }
    }
    suspend fun checkPlayer(input: String, current: () -> Boolean) {
        val parsed = core.youtubePublicSelection(input,current)
        if (!current()) return
        selection=parsed
        val eligibility=core.youtubePublicEligibility(parsed,current)
        if (!current()) return
        if (eligibility.availability != "ready") problem=eligibility.message
        else target=YouTubeEmbedTarget.checked(parsed,eligibility,System.currentTimeMillis()/1000)
    }
    fun showPage(page: YouTubeCatalogPage) {
        if (page.availability == "ready") { revision++;problem=null }
        else problem=page.message
    }
    fun loadPage(point: YouTubeCatalogWindow.Point) {
        val window=catalog ?: return
        if (busy || !enabled()) return
        work?.cancel();val own=++generation;val owner=core.account
        busy=true;problem=null
        fun current() = own==generation && owner==core.account && catalog===window && enabled()
        work=scope.launch {
            try {
                loadYouTubeCatalogPages(window,point,::current,
                    { cursor -> core.youtubePublicCatalog(window.source,cursor,::current) },::showPage)
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { if (current()) problem=failure.message ?: "This YouTube page could not load." }
            finally { if (own==generation) { busy=false;work=null } }
        }
    }
    fun playInput(input: String, window: YouTubeCatalogWindow?) {
        if (busy || !enabled()) return
        work?.cancel();val own=++generation;val owner=core.account
        busy=true;problem=null
        fun current() = own==generation && owner==core.account && catalog===window && enabled()
        work=scope.launch {
            try { checkPlayer(input,::current) }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { if (current()) problem=failure.message ?: "The selected video could not be checked." }
            finally { if (own==generation) { busy=false;work=null } }
        }
    }
    fun submit() {
        if (busy || !enabled()) return
        cancel(true);val own=generation;val owner=core.account;val input=draft.trim()
        busy=true;problem=null
        fun current() = own==generation && owner==core.account && enabled()
        work=scope.launch {
            try {
                // Source recognition stays in the shared pure Rust parser. A video
                // falls through to the existing pure video/playlist selector.
                val source=try { core.youtubePublicSource(input,::current) }
                    catch (cancelled: CancellationException) { throw cancelled }
                    catch (_: Exception) { null }
                if (!current()) return@launch
                if (source != null) {
                    val window=YouTubeCatalogWindow(source);catalog=window;revision++
                    fun catalogCurrent() = current() && catalog===window
                    loadYouTubeCatalogPages(window,window.first,::catalogCurrent,
                        { cursor -> core.youtubePublicCatalog(source,cursor,::catalogCurrent) },::showPage)
                } else checkPlayer(input,::current)
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { if (current()) problem=failure.message ?: "The selection could not be checked." }
            finally { if (own==generation) { busy=false;work=null } }
        }
    }
    if (target != null) {
        YouTubePlayerScreen(core,checkNotNull(target),access,sourceId,
            recheck={ target=null;problem="Check the selection again before reloading." },
            done={ target=null;if (catalog==null) done() })
        return
    }
    BackHandler { cancel(true);done() }
    val window=catalog
    val rows=window?.rows.orEmpty()
    val nearEnd by remember { derivedStateOf {
        val info=list.layoutInfo
        info.totalItemsCount>1 && (info.visibleItemsInfo.lastOrNull()?.index ?: -1)>=info.totalItemsCount-2
    } }
    val nearStart by remember { derivedStateOf { list.firstVisibleItemIndex<=1 } }
    LaunchedEffect(window,revision,busy,nearEnd,nearStart,problem,foreground) {
        if (!busy && problem==null && enabled() && rows.isNotEmpty()) {
            if (nearStart && window?.earlier!=null) loadPage(checkNotNull(window.earlier))
            else if (nearEnd && window?.next!=null) loadPage(checkNotNull(window.next))
        }
    }
    LazyColumn(state=list,modifier=Modifier.fillMaxSize().padding(12.dp),
        verticalArrangement=Arrangement.spacedBy(12.dp)) {
        item(key="source-controls") {
            Column(verticalArrangement=Arrangement.spacedBy(12.dp)) {
                Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.SpaceBetween) {
                    Text("YouTube",style=MaterialTheme.typography.headlineMedium)
                    TextButton(onClick={cancel(true);done()}) { Text("Done") }
                }
                Text("Browse a public channel, handle or playlist in YouTube's order, or select a video for its official player.")
                OutlinedTextField(draft,{
                    cancel(true);problem=null;draft=it.take(2048)
                },label={Text("YouTube video, playlist, channel or handle")},singleLine=true,
                    modifier=Modifier.fillMaxWidth().semantics { contentDescription="Public YouTube selection" })
                if (!access.masterEnabled || sourceId!=null && !access.permits(sourceId))
                    Text("This source is off. Enable it in Libraries & sources before browsing or playing.")
                if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
                problem?.let { Text(it,modifier=Modifier.semantics { contentDescription="YouTube eligibility status" }) }
                Text("Continue to accept YouTube's Terms of Service and the Bluefin YouTube privacy notice below.")
                Button(enabled=!busy && draft.isNotBlank() && enabled(),onClick=::submit) { Text("Agree and continue with YouTube") }
                val original=window?.source?.watchUrl ?: selection?.watchUrl ?: youtubeOriginalPage(draft.trim())
                if (original!=null) OutlinedButton(onClick={openYouTubePage(context,original) { problem=it }}) {
                    Text("Open original YouTube page")
                }
                TextButton(onClick={privacy=!privacy}) { Text("Bluefin YouTube privacy notice") }
                if (privacy) {
                    Text("Bluefin uses YouTube API Services. Its public catalog service sends the selected channel, handle, playlist or video identity to Google for public titles and per-video embedding and Made for Kids checks. These requests use no Bluefin account.")
                    Text("The official player connects to Google and may share your IP address, app identity, device information and cookies under Google's Privacy Policy. Bluefin displays progress only in this screen; it does not store YouTube watch history, analytics, Google credentials or extracted media. This applies to all videos, including videos marked Made for Kids.")
                    Text("Close the player or leave the app to stop playback. A source switch or account change also stops the current player.")
                    TextButton(onClick={openYouTubePage(context,"https://www.youtube.com/t/terms") { problem=it }}) { Text("YouTube Terms of Service") }
                    TextButton(onClick={openYouTubePage(context,"https://policies.google.com/privacy") { problem=it }}) { Text("Google Privacy Policy") }
                }
                if (window!=null) {
                    Text(window.source.label,style=MaterialTheme.typography.titleLarge)
                    val range=if (rows.isEmpty()) "No checked videos loaded." else
                        "Showing videos "+rows.first().number+"–"+rows.last().number+" in YouTube order."
                    Text(range,modifier=Modifier.semantics { contentDescription="YouTube catalog status" })
                    TextButton(enabled=!busy && enabled(),onClick=::submit) { Text("Refresh YouTube source") }
                    if (window.source.kind=="playlist") OutlinedButton(enabled=!busy && enabled(),
                        onClick={playInput(window.source.watchUrl,window)}) { Text("Check and play playlist") }
                }
            }
        }
        window?.earlier?.let { point ->
            item(key="earlier") {
                TextButton(enabled=!busy && enabled(),onClick={loadPage(point)}) { Text("Earlier YouTube videos") }
            }
        }
        items(rows,key={it.key}) { entry ->
            val row=entry.value
            Column(Modifier.fillMaxWidth().semantics { contentDescription="YouTube catalog video "+entry.number },
                verticalArrangement=Arrangement.spacedBy(6.dp)) {
                Text(row.title,style=MaterialTheme.typography.titleMedium)
                Text(row.eligibility.message,style=MaterialTheme.typography.bodySmall)
                Button(enabled=!busy && enabled() && row.eligibility.availability=="ready",
                    onClick={playInput(row.selection.watchUrl,window)},
                    modifier=Modifier.semantics { contentDescription="Check YouTube video "+row.selection.id }) { Text("Check and play video") }
                TextButton(onClick={openYouTubePage(context,row.selection.watchUrl) { problem=it }}) { Text("Open video on YouTube") }
            }
        }
        window?.next?.let { point ->
            item(key="next") {
                TextButton(enabled=!busy && enabled(),onClick={loadPage(point)}) { Text("More YouTube videos") }
            }
        }
        if (busy && rows.isNotEmpty()) item(key="loading") { Text("Loading YouTube videos…") }
    }
}
