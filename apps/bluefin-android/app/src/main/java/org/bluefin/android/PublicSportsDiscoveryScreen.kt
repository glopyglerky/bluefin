package org.bluefin.android

import android.animation.ValueAnimator
import android.content.Intent
import android.database.ContentObserver
import android.graphics.Bitmap
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import java.time.LocalDate

internal class DiscoveryRoute(val title: String, val request: PublicSportsDiscoveryRequest, val owner: Account?) {
    fun accepts(account: Account?) = account == owner
    val load = PublicSportsDiscoveryLoad(request)
    var firstIndex = 0
    var offset = 0
    var visiblePosition = 0
}
private class DiscoveryNames {
    val values = mutableStateMapOf<String, DiscoveryRecord>()
    private val order = mutableListOf<String>()
    fun accept(record: DiscoveryRecord) {
        values[record.id] = record; order.remove(record.id); order.add(record.id)
        while (order.size > 80) values.remove(order.removeAt(0))
    }
}

@Composable internal fun PublicSportsDiscoveryScreen(model: LibraryModel, television: Boolean,
    connect: () -> Unit, selectLibraryChannel: (LibraryItem) -> Unit, done: () -> Unit) {
    var owner by remember(model.core) { mutableStateOf(model.core.account) }
    LaunchedEffect(model.core) {
        while (true) { if (model.core.account != owner) owner = model.core.account; delay(250) }
    }
    val context = LocalContext.current
    val following = rememberSportsDiscoveryFollowing()
    val followingNames = PublicSportsDiscoveryFollowing.names(context, following)
    var showFollowing by remember(owner) { mutableStateOf(false) }
    val routes = remember(model.core, owner) { mutableStateListOf(DiscoveryRoute("Explore sports", PublicSportsDiscoveryRequest(), owner)) }
    val names = remember(model.core, owner) { DiscoveryNames() }
    val route = routes.last()
    fun back() {
        route.load.invalidate()
        if (routes.size > 1) routes.removeAt(routes.lastIndex) else done()
    }
    fun open(title: String, request: PublicSportsDiscoveryRequest) {
        route.load.invalidate()
        if (routes.size < 5 && model.core.account == owner) routes.add(DiscoveryRoute(title, request, owner))
    }
    fun replace(title: String, request: PublicSportsDiscoveryRequest) {
        route.load.invalidate()
        if (model.core.account == owner) routes[routes.lastIndex] = DiscoveryRoute(title, request, owner)
    }
    BackHandler(onBack = ::back)
    DiscoveryPage(model, route, names, following, television, connect, selectLibraryChannel, ::back, ::open, ::replace,
        manageFollowing = { showFollowing = true })
    if (showFollowing) Dialog(onDismissRequest = { showFollowing = false },
        properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxWidth(if (television) 0.8f else 0.96f).fillMaxHeight(0.9f), shape = RoundedCornerShape(24.dp)) {
            LazyColumn(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                item { Text("Following on this device", style = MaterialTheme.typography.headlineSmall)
                    TextButton(onClick = { showFollowing = false }) { Text("Done") }
                    Text("Follows use the exact competition and participant identity. Broadcast access is separate.") }
                if (following.isEmpty()) item { Text("Follow a team, athlete or roster from its contest.") }
                items(following.sortedBy { it.key }, key = { it.key }) { target ->
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(names.values[target.competitionId]?.name ?: target.competitionId, style = MaterialTheme.typography.titleMedium)
                        Text(followingNames[target] ?: (target.participantKind + " · " + target.participantId))
                        Row(Modifier.horizontalScroll(rememberScrollState())) {
                            TextButton(onClick = {
                                if (model.core.account == owner) {
                                    route.load.invalidate()
                                    val sport = DiscoveryContract.competition(target.competitionId)[1]
                                    routes.clear()
                                    routes.add(DiscoveryRoute("Explore sports", PublicSportsDiscoveryRequest(), owner))
                                    routes.add(DiscoveryRoute(sport, PublicSportsDiscoveryRequest(sport = sport), owner))
                                    routes.add(DiscoveryRoute(names.values[target.competitionId]?.name ?: target.competitionId,
                                        PublicSportsDiscoveryRequest("publicSportsCompetition", competitionId = target.competitionId, date = LocalDate.now().toString()), owner))
                                    showFollowing = false
                                }
                            }) { Text("View competition") }
                            TextButton(onClick = { if (model.core.account == owner) PublicSportsDiscoveryFollowing.set(context, target, false) }) { Text("Unfollow") }
                        }
                    }
                }
            }
        }
    }
}

@Composable private fun DiscoveryPage(model: LibraryModel, route: DiscoveryRoute, names: DiscoveryNames,
    following: Set<DiscoveryFollowTarget>, television: Boolean, connect: () -> Unit, selectLibraryChannel: (LibraryItem) -> Unit,
    back: () -> Unit, open: (String, PublicSportsDiscoveryRequest) -> Unit,
    replace: (String, PublicSportsDiscoveryRequest) -> Unit, manageFollowing: () -> Unit) {
    val context = LocalContext.current
    val core = model.core
    val owner = route.owner
    val request = route.request
    val load = route.load
    val scope = rememberCoroutineScope()
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val list = remember(route) { LazyListState(route.firstIndex, route.offset) }
    var foreground by remember(lifecycle) { mutableStateOf(lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) }
    var active by remember(route) { mutableStateOf(true) }
    var serial by remember(route) { mutableLongStateOf(0) }
    var work by remember(route) { mutableStateOf<Job?>(null) }
    var detailWork by remember(route) { mutableStateOf<Job?>(null) }
    var participant by remember(route) { mutableStateOf<DiscoveryParticipant?>(null) }
    var selectedDriveId by remember(route) { mutableStateOf<String?>(null) }
    var dateDraft by remember(route) { mutableStateOf(request.date ?: LocalDate.now().toString()) }
    var dateProblem by remember(route) { mutableStateOf<String?>(null) }
    var sourceProblem by remember(route) { mutableStateOf<String?>(null) }
    val animate = discoveryAnimationsEnabled()
    fun current() = active && foreground && lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED) && route.accepts(core.account)
    fun retire() {
        serial++; work?.cancel(); detailWork?.cancel(); load.invalidate()
        work = null; detailWork = null
    }
    fun providerLink(url: String) {
        if (!current()) return
        sourceProblem = if (runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) }.isSuccess) null
            else "This device could not open the publisher listing. " + url
    }
    fun visibleRecords(): List<DiscoveryRecord> = load.window.recordsAt(list.layoutInfo.visibleItemsInfo.mapNotNull {
        (it.key as? String)?.takeIf { key -> key.startsWith("discovery-slot/") }?.substringAfter('/')?.toIntOrNull()
    })
    suspend fun resolveNames(records: List<DiscoveryRecord>, valid: () -> Boolean) {
        val missing = records.filter { it.nameStatus == "providerKey" && names.values[it.id] == null }
        for (batch in missing.chunked(2)) {
            if (!valid()) return
            val result = coroutineScope {
                batch.map { record -> async {
                    fun selected() = valid() && visibleRecords().any { it.id == record.id }
                    try {
                        if (!selected()) return@async null
                        core.publicSportsDiscovery(PublicSportsDiscoveryRequest("publicSportsCompetitionInfo",
                            competitionId = record.id), current = ::selected).competition
                    } catch (cancelled: CancellationException) { throw cancelled }
                    catch (_: Exception) { null }
                } }.awaitAll()
            }
            if (!valid()) return
            val visibleIds = visibleRecords().map { it.id }.toSet()
            result.filterNotNull().filter { it.id in visibleIds }.forEach(names::accept)
        }
    }
    fun page(point: PublicSportsDiscoveryWindow.Point, reset: Boolean = false, retry: Boolean = false): Job? {
        if (load.loading || !current()) return null
        work?.cancel(); detailWork?.cancel()
        val ticket = ++serial
        fun valid() = ticket == serial && current()
        return scope.launch {
            val fetch: suspend (PublicSportsDiscoveryRequest, String?, () -> Boolean) -> PublicSportsDiscoveryPage = { selection, cursor, selected ->
                core.publicSportsDiscovery(selection, cursor, selected)
            }
            val restoringFirstPage = reset || retry && load.retryReset
            if (retry) load.retry(::valid, fetch) else load.load(point, reset, ::valid, fetch)
            if (!valid()) return@launch
            if (restoringFirstPage && load.problem == null) list.scrollToItem(0)
            if (load.wantsDetails && valid()) load.loadDetails(::valid) { selection, cursor, selected ->
                core.publicSportsDiscovery(selection, cursor, selected)
            }
        }.also { work = it }
    }
    fun details() {
        if (!current() || load.detailLoading || load.loading) return
        detailWork?.cancel()
        detailWork = scope.launch {
            load.loadDetails(::current) { selection, cursor, selected -> core.publicSportsDiscovery(selection, cursor, selected) }
        }
    }
    fun setDate(day: String) {
        if (!publicSportsDate(day)) { dateProblem = "Enter a valid date from 1900 through 2200."; return }
        retire()
        replace(route.title, request.copy(date = day))
    }
    DisposableEffect(route, lifecycle) {
        active = true
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_STOP) { foreground = false; participant = null; selectedDriveId = null; retire() }
            if (event == Lifecycle.Event.ON_START) foreground = true
        }
        lifecycle.addObserver(observer)
        onDispose {
            route.firstIndex = list.firstVisibleItemIndex
            route.offset = list.firstVisibleItemScrollOffset
            active = false; retire(); lifecycle.removeObserver(observer)
        }
    }
    LaunchedEffect(route, foreground) {
        if (!current()) return@LaunchedEffect
        val point = load.window.pointAt(route.visiblePosition) ?: load.window.first
        page(point)?.join()
        while (request.polls && current()) {
            delay(30_000)
            if (current() && !load.loading && load.problem == null) {
                val selected = load.window.pointAt(route.visiblePosition) ?: load.window.first
                page(selected)?.join()
            }
        }
    }
    val visiblePositions by remember(list) { derivedStateOf {
        list.layoutInfo.visibleItemsInfo.mapNotNull {
            (it.key as? String)?.takeIf { key -> key.startsWith("discovery-slot/") }?.substringAfter('/')?.toIntOrNull()
        }
    } }
    val visible = (visiblePositions.minOrNull() ?: 0) to (visiblePositions.maxOrNull() ?: -1)
    LaunchedEffect(route, visiblePositions, load.revision, foreground) {
        val ticket = serial
        fun selected() = ticket == serial && current()
        if (selected()) resolveNames(load.window.recordsAt(visiblePositions), ::selected)
    }
    LaunchedEffect(route, visible) { route.visiblePosition = visible.first }
    LaunchedEffect(route, load.revision, load.loading, visible, foreground, load.problem) {
        if (current() && !load.loading && load.problem == null && load.response != null) {
            load.window.needed(visible.first, visible.second)?.let { page(it) }
        }
    }
    val response = load.response
    val summary = load.details
    val rowHeight = (when (request.operation) {
        "publicSportsDirectory" -> if (television) 184.dp else 160.dp
        "publicSportsContest" -> if (television) 248.dp else 232.dp
        else -> if (television) 256.dp else 236.dp
    }) * LocalDensity.current.fontScale.coerceAtLeast(1f)
    LazyColumn(state = list, modifier = Modifier.fillMaxSize().semantics { contentDescription = "Sports discovery" },
        contentPadding = PaddingValues(bottom = 28.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item(key = "discovery-heading") {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text(route.title, style = MaterialTheme.typography.headlineMedium, modifier = Modifier.weight(1f))
                    TextButton(onClick = { retire(); back() }) { Text("Back") }
                }
                response?.competition?.name?.let { Text(it, style = MaterialTheme.typography.titleLarge) }
                if (request.operation == "publicSportsDirectory") Text(
                    if (request.sport == null) "Choose a sport, then a competition."
                    else "Competitions are reported by ESPN. Historical entries may have no current schedule.")
                if (request.operation == "publicSportsCompetition") {
                    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedButton(onClick = { setDate(LocalDate.parse(request.date).minusDays(1).toString()) },
                            enabled = request.date!! > "1900-01-01") { Text("Previous day") }
                        Button(onClick = { setDate(LocalDate.now().toString()) }) { Text("Today") }
                        OutlinedButton(onClick = { setDate(LocalDate.parse(request.date).plusDays(1).toString()) },
                            enabled = request.date!! < "2200-12-31") { Text("Next day") }
                    }
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        TextEntry(dateDraft, { dateDraft = it.take(10) }, "Sports date · YYYY-MM-DD", television, modifier = Modifier.weight(1f))
                        TextButton(onClick = { setDate(dateDraft) }) { Text("Go") }
                    }
                    dateProblem?.let { Text(it) }
                }
                Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton(onClick = { page(load.window.first, true) }, enabled = !load.loading) { Text("Refresh sports") }
                    TextButton(onClick = manageFollowing) { Text("Following · " + following.size) }
                }
                if (load.loading) LinearProgressIndicator(Modifier.fillMaxWidth())
                load.problem?.let {
                    Text(it)
                    TextButton(onClick = { load.retryPoint?.let { point -> page(point, retry = true) } }, enabled = !load.loading) {
                        Text(if (load.continueEmpty) "Continue through empty pages" else "Retry exact sports page")
                    }
                }
                PublicSportsDiscoveryFollowing.problem?.let { Text(it) }
                if (response != null) {
                    if (response.availability == "empty") Text("No records were reported for this selection. Try another date or competition.")
                    if (response.availability == "unsupported") Text("The provider returned an unsupported format. This does not mean there are no events.")
                    if (response.availability == "partial" || response.unsupported > 0) Text("Some provider records could not be represented. Showing the verified records.")
                    Text((if (response.old() || load.problem != null) "Last available ESPN response · " else "ESPN · ") +
                        response.fetchedAt, style = MaterialTheme.typography.bodySmall)
                    response.total?.let { Text(it.toString() + " reported records", style = MaterialTheme.typography.bodySmall) }
                }
            }
        }
        response?.event?.let { event ->
            item(key = "discovery-event") {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(event.name, style = MaterialTheme.typography.titleLarge)
                    DiscoveryStatusLine(event.status)
                    event.date?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
                }
            }
        }
        response?.contest?.let { contest ->
            item(key = "discovery-live-state") {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(contest.grouping ?: contest.name ?: "Contest", style = MaterialTheme.typography.titleLarge)
                    contest.round?.let { Text(it) }
                    DiscoveryStatusLine(contest.status)
                    DiscoveryLiveState(contest, animate)
                    if (contest.capabilities.summary) {
                        OutlinedButton(onClick = ::details, enabled = !load.detailLoading && !load.loading) {
                            Text(if (load.detailLoading) "Loading statistics" else if (load.details == null)
                                "Load statistics and play-by-play" else "Refresh statistics and play-by-play")
                        }
                    } else if (contest.capabilities.plays == "unsupported")
                        Text("Play-by-play is not available for this format. Reported scores, rounds and metrics remain available.")
                    if (load.detailLoading) LinearProgressIndicator(Modifier.fillMaxWidth())
                    load.detailProblem?.let {
                        Text(it); TextButton(onClick = ::details, enabled = !load.detailLoading && !load.loading) { Text("Retry detailed feed") }
                    }
                }
            }
        }
        items(count = load.window.rowCount, key = { "discovery-slot/" + it }) { position ->
            val located = load.window.row(position)
            if (located == null) {
                Card(Modifier.fillMaxWidth().height(rowHeight)) {
                    Box(Modifier.fillMaxSize().padding(16.dp), contentAlignment = Alignment.CenterStart) {
                        Text("Loading earlier sports rows…")
                    }
                }
            } else {
                val row = located.row
                Card(Modifier.fillMaxWidth().height(rowHeight)) {
                    Column(Modifier.padding(if (television) 20.dp else 16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        when (row) {
                            is DiscoveryRow.Record -> {
                                val record = names.values[row.value.id] ?: row.value
                                Text(record.name, style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                if (record.nameStatus == "providerKey") Text("Provider key · " + record.slug, style = MaterialTheme.typography.bodySmall)
                                TextButton(onClick = {
                                    val next = if (request.sport == null) PublicSportsDiscoveryRequest(sport = record.sport)
                                        else PublicSportsDiscoveryRequest("publicSportsCompetition", competitionId = record.id, date = LocalDate.now().toString())
                                    retire(); open(record.name, next)
                                }, modifier = Modifier.semantics { contentDescription = if (request.sport == null) "Explore sport " + record.sport else "Explore competition " + record.id }) { Text(if (request.sport == null) "View competitions" else "View events") }
                            }
                            is DiscoveryRow.Event -> {
                                val event = row.value
                                Text(event.name, style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                DiscoveryStatusLine(event.status)
                                Text(discoveryKind(event.kind) + " · " + event.contestCount + " contests", style = MaterialTheme.typography.bodySmall)
                                TextButton(onClick = {
                                    retire(); open(event.name, request.copy(operation = "publicSportsEventContests", eventId = event.id))
                                }, modifier = Modifier.semantics { contentDescription = "Open sports event " + event.id }) { Text("View event contests") }
                            }
                            is DiscoveryRow.Contest -> {
                                val contest = row.value
                                Text(contest.grouping ?: contest.name ?: discoveryKind(contest.kind),
                                    style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                DiscoveryStatusLine(contest.status)
                                Text(contest.participants.joinToString(" · ") { it.name }, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                TextButton(onClick = {
                                    retire(); open(contest.name ?: "Contest", request.copy(operation = "publicSportsContest",
                                        contestId = contest.id, participantIds = contest.selectionIds))
                                }, modifier = Modifier.semantics { contentDescription = "Open sports contest " + contest.id }) { Text("View " + discoveryKind(contest.kind).lowercase()) }
                            }
                            is DiscoveryRow.Participant -> {
                                val person = row.value
                                DiscoveryParticipantLine(person, animate)
                                val target = DiscoveryFollowTarget(requireNotNull(request.competitionId), person.kind, person.id)
                                Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    OutlinedButton(onClick = { participant = person }) { Text("Scores and statistics") }
                                    TextButton(onClick = {
                                        if (current()) PublicSportsDiscoveryFollowing.set(context, target, target !in following, person.name)
                                    }, modifier = Modifier.semantics { contentDescription = (if (target in following) "Unfollow participant " else "Follow participant ") + person.kind + " " + person.id }) { Text(if (target in following) "Unfollow" else "Follow") }
                                }
                            }
                        }
                    }
                }
            }
        }
        (summary ?: response)?.contest?.let { contest ->
            if (summary != null) item(key = "discovery-summary-timestamp") {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Detailed summary", style = MaterialTheme.typography.titleLarge)
                    Text((if (load.detailsStale || load.detailProblem != null || summary.old()) "Last available summary · " else "Summary · ") + summary.fetchedAt,
                        style = MaterialTheme.typography.bodySmall)
                    DiscoveryLiveState(contest, animate && !load.detailsStale && load.detailProblem == null && !summary.old())
                }
            }
            if (contest.stats.isNotEmpty()) item(key = "discovery-statistics-title") { Text("Statistics", style = MaterialTheme.typography.titleLarge) }
            items(contest.stats, key = { "discovery-stat/" + it.name }) { stat ->
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(stat.label, style = MaterialTheme.typography.titleMedium)
                    val home = contest.participants.firstOrNull { it.side == "home" }?.name ?: "Home"
                    val away = contest.participants.firstOrNull { it.side == "away" }?.name ?: "Away"
                    Text(away + ": " + (stat.away ?: "Not reported") + " · " + home + ": " + (stat.home ?: "Not reported"))
                }
            }
            if (contest.plays.isNotEmpty()) item(key = "discovery-plays-title") { Text("Play-by-play", style = MaterialTheme.typography.titleLarge) }
            items(contest.plays.asReversed(), key = { "discovery-play/" + it.id }) { play ->
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(listOfNotNull(play.period?.let { "Period " + it }, play.clock, if (play.scoring) "Scoring play" else null).joinToString(" · "),
                        style = MaterialTheme.typography.bodySmall)
                    Text(play.text)
                }
            }
            if (contest.drives.isNotEmpty()) item(key = "discovery-drives-title") { Text("Drives", style = MaterialTheme.typography.titleLarge) }
            items(contest.drives, key = { "discovery-drive/" + it.id }) { drive ->
                Column {
                    drive.description?.let { Text(it) }; drive.result?.let { Text(it) }
                    Text(drive.plays.size.toString() + " reported plays", style = MaterialTheme.typography.bodySmall)
                    TextButton(onClick = { if (current()) selectedDriveId = drive.id }) { Text("View drive plays") }
                }
            }
        }
        response?.coverage?.let { coverage ->
            item(key = "discovery-coverage-heading") {
                Text("Event coverage", style = MaterialTheme.typography.titleLarge)
                Text("Publisher listings describe the parent event. They do not verify every session, your region, subscription access, or an in-app radio stream.")
                if (coverage.offers.isEmpty()) Text("No broadcaster listings were reported for this event.")
            }
            items(coverage.offers, key = { "discovery-offer/" + it.id }) { offer ->
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(offer.broadcaster, style = MaterialTheme.typography.titleMedium)
                    Text(listOfNotNull(offer.medium, offer.country?.let { "Reported country: " + it }, offer.market, offer.language).joinToString(" · "),
                        style = MaterialTheme.typography.bodySmall)
                    TextButton(onClick = { providerLink(offer.sourceUrl) }) { Text("View publisher listing") }
                }
            }
        }
        item(key = "discovery-personal-heading") {
            sourceProblem?.let { Text(it) }
            Text("Your sports channels", style = MaterialTheme.typography.titleLarge)
            Text("These library channels have not been verified as carrying this exact event.")
            if (owner == null) TextButton(onClick = { retire(); connect() }) { Text("Connect your library channels") }
            else if (model.sportsListings.isEmpty()) Text(if (model.busy) "Loading your library listings…" else "No sports broadcasts were reported by your library.")
        }
        items(if (owner == null) emptyList() else model.sportsListings, key = { "discovery-channel/" + it.first + "/" + it.second?.id }) { entry ->
            Column {
                Text(entry.first)
                entry.second?.let { channel ->
                    TextButton(onClick = { if (current()) { retire(); selectLibraryChannel(channel) } }) { Text("View " + channel.name) }
                }
            }
        }
    }
    selectedDriveId?.let { id ->
        val contest = (summary ?: response)?.contest
        val drive = contest?.drives?.firstOrNull { it.id == id }
        if (contest != null && drive != null) DiscoveryDriveDialog(contest, drive, (summary ?: response)?.fetchedAt,
            summary != null && (load.detailsStale || load.detailProblem != null || summary.old()), television) { selectedDriveId = null }
    }
    participant?.let { selected ->
        val person = load.window.participant(selected.id) ?: response?.contest?.participants?.find { it.id == selected.id } ?: selected
        DiscoveryParticipantDialog(person, requireNotNull(request.competitionId), following, television, animate,
            { participant = null }) { target, enabled, name ->
                if (current()) PublicSportsDiscoveryFollowing.set(context, target, enabled, name)
            }
    }
}

@Composable private fun DiscoveryDriveDialog(contest: DiscoveryContest, drive: DiscoveryDrive, fetchedAt: String?,
    stale: Boolean, television: Boolean, close: () -> Unit) {
    val membership = drive.plays.toSet()
    val plays = contest.plays.filter { it.id in membership }.asReversed()
    Dialog(onDismissRequest = close, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxWidth(if (television) 0.8f else 0.96f).fillMaxHeight(0.9f), shape = RoundedCornerShape(24.dp)) {
            LazyColumn(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                item {
                    Text(drive.result ?: "Reported drive", style = MaterialTheme.typography.headlineSmall)
                    drive.description?.let { Text(it) }
                    fetchedAt?.let { Text((if (stale) "Last available summary · " else "Summary · ") + it) }
                    TextButton(onClick = close) { Text("Done") }
                }
                if (plays.isEmpty()) item { Text("No individual plays were reported for this drive.") }
                items(plays, key = { it.id }) { play ->
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(listOfNotNull(play.period?.let { "Period " + it }, play.clock,
                            if (play.scoring) "Scoring play" else null).joinToString(" · "), style = MaterialTheme.typography.bodySmall)
                        Text(play.text)
                        val home = contest.participants.firstOrNull { it.side == "home" }?.name
                        val away = contest.participants.firstOrNull { it.side == "away" }?.name
                        if (play.homeScore != null || play.awayScore != null)
                            Text(listOfNotNull(home?.let { it + ": " + (play.homeScore ?: "Not reported") },
                                away?.let { it + ": " + (play.awayScore ?: "Not reported") }).joinToString(" · "))
                    }
                }
            }
        }
    }
}

@Composable private fun DiscoveryStatusLine(status: DiscoveryStatus) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        if (status.state == "in") Text("Live", color = MaterialTheme.colorScheme.primary, style = MaterialTheme.typography.labelLarge)
        Text(status.label, maxLines = 2, overflow = TextOverflow.Ellipsis)
        status.clock?.let { Text(it, style = MaterialTheme.typography.labelLarge) }
    }
}
@Composable private fun DiscoveryParticipantLine(person: DiscoveryParticipant, animate: Boolean) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        person.logo?.let { logo ->
            var bitmap by remember(person.id, logo) { mutableStateOf<Bitmap?>(null) }
            LaunchedEffect(person.id, logo) {
                val image = Artwork.publicSourcePortrait(logo)
                currentCoroutineContext().ensureActive(); bitmap = image
            }
            bitmap?.let { Image(it.asImageBitmap(), person.name + " logo", Modifier.size(36.dp), contentScale = ContentScale.Fit) }
        }
        Text(person.name, modifier = Modifier.weight(1f), style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
        Column(Modifier.animateContentSize(animationSpec = tween(if (animate) 250 else 0)), horizontalAlignment = Alignment.End) {
            person.score?.let { Text(it, style = MaterialTheme.typography.headlineSmall) }
            if (person.winner == true) Text("Winner", style = MaterialTheme.typography.labelSmall)
        }
    }
}
@Composable private fun DiscoveryParticipantDialog(person: DiscoveryParticipant, competition: String,
    following: Set<DiscoveryFollowTarget>, television: Boolean, animate: Boolean, close: () -> Unit,
    set: (DiscoveryFollowTarget, Boolean, String) -> Unit) {
    Dialog(onDismissRequest = close, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxWidth(if (television) 0.8f else 0.96f).fillMaxHeight(0.9f), shape = RoundedCornerShape(24.dp)) {
            LazyColumn(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                item {
                    DiscoveryParticipantLine(person, animate)
                    TextButton(onClick = close) { Text("Done") }
                    val target = DiscoveryFollowTarget(competition, person.kind, person.id)
                    Button(onClick = { set(target, target !in following, person.name) }) { Text(if (target in following) "Unfollow participant" else "Follow participant") }
                }
                items(person.members, key = { (it.id ?: "") + "/" + it.name }) { member ->
                    Column {
                        Text(member.name, style = MaterialTheme.typography.titleMedium)
                        member.id?.let { id ->
                            val target = DiscoveryFollowTarget(competition, "athlete", id)
                            TextButton(onClick = { set(target, target !in following, member.name) }) { Text(if (target in following) "Unfollow athlete" else "Follow athlete") }
                        }
                    }
                }
                items(person.metrics, key = { it.name }) { metric ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) { Text(metric.label); Text(metric.value) }
                }
                items(person.segments) { segment -> DiscoverySegmentView(segment) }
                if (person.segments.isEmpty() && person.metrics.isEmpty()) item { Text("No additional scores or statistics were reported for this participant.") }
            }
        }
    }
}
@Composable private fun DiscoverySegmentView(segment: DiscoverySegment) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text(segment.title); Text(segment.value + (segment.tiebreak?.let { " · Tie-break " + it } ?: "") +
                if (segment.winner == true) " · Winner" else "")
        }
        segment.children.forEach { child -> Box(Modifier.padding(start = 16.dp)) { DiscoverySegmentView(child) } }
    }
}
@Composable private fun DiscoveryLiveState(contest: DiscoveryContest, animate: Boolean) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (contest.status.state == "in") {
            val possession = contest.reported?.possession ?: contest.state.possession
            contest.participants.firstOrNull { it.id == possession }?.let { Text(it.name + " in possession", style = MaterialTheme.typography.titleMedium) }
            (contest.football?.down ?: contest.state.down)?.let { Text(it) }
            val yards = contest.football?.yards ?: contest.state.yards
            if (yards != null) {
                Text(yards.toString() + " yards to the end zone")
                val progress by animateFloatAsState((100 - yards) / 100f, tween(if (animate) 250 else 0), label = "Reported field position")
                BoxWithConstraints(Modifier.fillMaxWidth().height(20.dp).semantics {
                    contentDescription = "Reported distance to the end zone: " + yards + " yards" +
                        (contest.football?.firstDown?.let { "; first-down line " + it + " yards from the end zone" } ?: "")
                }) {
                    LinearProgressIndicator(progress = { progress }, modifier = Modifier.fillMaxWidth().align(Alignment.Center))
                    contest.football?.firstDown?.let { line ->
                        val x = maxWidth * ((100 - line) / 100f)
                        Box(Modifier.offset(x = (x - 1.dp).coerceAtLeast(0.dp)).width(2.dp).fillMaxHeight()
                            .background(MaterialTheme.colorScheme.primary))
                    }
                }
                contest.football?.firstDown?.let { Text("Reported first-down line: " + it + " yards from the end zone",
                    style = MaterialTheme.typography.bodySmall) }
            }
            val bases = contest.reported?.baseball
            bases?.inning?.let { Text((bases.half?.replaceFirstChar { it.uppercase() } ?: "Inning") + " " + it) }
            (bases?.balls ?: contest.state.balls)?.let { Text("Balls: " + it) }
            (bases?.strikes ?: contest.state.strikes)?.let { Text("Strikes: " + it) }
            (bases?.outs ?: contest.state.outs)?.let { Text("Outs: " + it) }
            val first = bases?.first ?: contest.state.first
            val second = bases?.second ?: contest.state.second
            val third = bases?.third ?: contest.state.third
            if (first != null || second != null || third != null) Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                DiscoveryBase("First", first); DiscoveryBase("Second", second); DiscoveryBase("Third", third)
            }
        }
        contest.latest?.let { Text("Latest reported play: " + it.text) }
    }
}
@Composable private fun DiscoveryBase(label: String, occupied: Boolean?) {
    Surface(shape = RoundedCornerShape(8.dp), border = BorderStroke(1.dp, MaterialTheme.colorScheme.primary),
        color = if (occupied == true) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surface,
        contentColor = if (occupied == true) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurface) {
        Text(label + ": " + if (occupied == true) "occupied" else if (occupied == false) "empty" else "not reported",
            Modifier.padding(8.dp), style = MaterialTheme.typography.bodySmall)
    }
}
@Composable private fun discoveryAnimationsEnabled(): Boolean {
    val context = LocalContext.current
    var enabled by remember(context) { mutableStateOf(ValueAnimator.areAnimatorsEnabled()) }
    DisposableEffect(context) {
        val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) { enabled = ValueAnimator.areAnimatorsEnabled() }
        }
        context.contentResolver.registerContentObserver(Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE), false, observer)
        onDispose { context.contentResolver.unregisterContentObserver(observer) }
    }
    return enabled
}
private fun discoveryKind(kind: String) = when (kind) {
    "teamMatch" -> "Team match"; "athleteMatch" -> "Athlete match"
    "leaderboard" -> "Leaderboard"; "tournament" -> "Tournament or event sessions"; else -> "Unsupported format"
}
