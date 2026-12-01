package org.bluefin.android

import android.graphics.Bitmap
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.repeatOnLifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import java.time.LocalDate

@Stable
private class SportsLoad<T> {
    var feed by mutableStateOf<PublicSportsFeed<T>?>(null)
    var loading by mutableStateOf(false)
    var problem by mutableStateOf<String?>(null)
    var token: Any? = null
}
@Composable private fun <T> rememberSportsLoad(core: CoreClient, key: String, retry: Int, active: Boolean,
    fetch: suspend (() -> Boolean) -> PublicSportsFeed<T>): SportsLoad<T> {
    val owner = core.account
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val state = remember(core, owner, key) { SportsLoad<T>() }
    val foreground = rememberUpdatedState(active)
    val request = rememberUpdatedState(fetch)
    DisposableEffect(state) { onDispose { state.token = null } }
    LaunchedEffect(state, retry, active, lifecycle) {
        if (!active) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            val token = Any(); state.token = token
            val current = { state.token === token && foreground.value && core.account == owner }
            state.loading = true; state.problem = null
            try {
                val result = request.value(current)
                currentCoroutineContext().ensureActive()
                if (current()) state.feed = result
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (_: Exception) { if (current()) state.problem = "ESPN could not be reached for this selection. Try again." }
            finally { if (state.token === token) state.loading = false }
        }
    }
    return state
}

@Composable internal fun PublicSportsScreen(model: LibraryModel, television: Boolean,
    connect: () -> Unit, selectLibraryChannel: (LibraryItem) -> Unit) {
    var explore by remember(model.core.account) { mutableStateOf(false) }
    if (explore) {
        PublicSportsDiscoveryScreen(model, television, connect, selectLibraryChannel) { explore = false }
        return
    }
    var leagueId by rememberSaveable { mutableStateOf(PublicSportsLeague.NHL.id) }
    val league = PublicSportsLeague.from(leagueId) ?: PublicSportsLeague.NHL
    var tab by rememberSaveable { mutableStateOf("Scores") }
    var date by rememberSaveable { mutableStateOf(LocalDate.now().toString()) }
    var selected by remember(model.core.account, leagueId) { mutableStateOf<PublicSportsEvent?>(null) }
    val following = rememberPublicSportsFollowing()
    Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text("Sports", style = MaterialTheme.typography.headlineMedium)
        OutlinedButton(onClick = { explore = true }) { Text("Explore every reported sport and competition") }
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            PublicSportsLeague.entries.forEach { value ->
                FilterChip(selected = value == league, onClick = { leagueId = value.id },
                    label = { Text(value.title) })
            }
        }
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf("Scores", "Standings", "Following").forEach { value ->
                FilterChip(selected = tab == value, onClick = { tab = value }, label = { Text(value) })
            }
        }
        when (tab) {
            "Standings" -> SportsStandings(model.core, league, selected == null, television, following)
            "Following" -> SportsFollowing(model.core, league, selected == null, television, following)
            else -> SportsScores(model, league, date, { date = it }, selected == null, television, following,
                connect, selectLibraryChannel) { selected = it }
        }
    }
    selected?.let { event ->
        SportsGame(model.core, event, television, true, following) { if (selected == event) selected = null }
    }
}

@Composable private fun SportsScores(model: LibraryModel, league: PublicSportsLeague, date: String,
    changeDate: (String) -> Unit, active: Boolean, television: Boolean, following: Set<String>,
    connect: () -> Unit, selectLibraryChannel: (LibraryItem) -> Unit, select: (PublicSportsEvent) -> Unit) {
    val listingOwner = model.core.account
    var retry by remember { mutableIntStateOf(0) }
    var followedOnly by rememberSaveable { mutableStateOf(false) }
    var editDate by remember(date) { mutableStateOf(date) }
    var dateProblem by remember(date) { mutableStateOf<String?>(null) }
    val load = rememberSportsLoad(model.core, "scores/" + league.id + "/" + date, retry, active) { current ->
        model.core.publicSportsScoreboard(league, date, current)
    }
    val events = load.feed?.data?.filter { !followedOnly || it.follows(following) }
    LazyColumn(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(12.dp),
        contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = { changeDate(LocalDate.parse(date).minusDays(1).toString()) },
                    enabled = date > "1900-01-01") { Text("Previous day") }
                Button(onClick = { changeDate(LocalDate.now().toString()) }) { Text("Today") }
                OutlinedButton(onClick = { changeDate(LocalDate.parse(date).plusDays(1).toString()) },
                    enabled = date < "2200-12-31") { Text("Next day") }
            }
            Text(date, style = MaterialTheme.typography.titleLarge)
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                TextEntry(editDate, { editDate = it.take(10) }, "Game date · YYYY-MM-DD", television, modifier = Modifier.weight(1f))
                TextButton(onClick = {
                    if (publicSportsDate(editDate)) { dateProblem = null; changeDate(editDate) }
                    else dateProblem = "Enter a valid date from 1900 through 2200."
                }) { Text("Go") }
            }
            dateProblem?.let { Text(it) }
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(selected = !followedOnly, onClick = { followedOnly = false }, label = { Text("All games") })
                FilterChip(selected = followedOnly, onClick = { followedOnly = true }, label = { Text("Followed teams") })
                TextButton(onClick = { retry++ }, enabled = !load.loading) { Text("Refresh scores") }
            }
        }
        item { SportsLoadStatus(load.loading, load.problem, load.feed?.fetchedAt, load.feed?.stale == true) { retry++ } }
        if (events != null && events.isEmpty()) item {
            Text(if (load.feed?.data?.isEmpty() == true)
                "ESPN reports no " + league.title + " games for " + date + "."
                else "No games for your followed teams on this date. Choose All games or follow teams.")
        }
        items(events.orEmpty(), key = { it.key }) { event ->
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(if (television) 20.dp else 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(event.startLabel(), style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    SportsTeamLine(event.away, Modifier.fillMaxWidth())
                    SportsTeamLine(event.home, Modifier.fillMaxWidth())
                    Text(event.status.detail ?: "Game status not reported")
                    Button(onClick = { select(event) }) { Text("Game details · " + (event.shortName ?: event.name)) }
                }
            }
        }
        item {
            Text("Your sports channels", style = MaterialTheme.typography.titleLarge)
            Text("Scores do not grant access to a broadcast.")
            if (model.core.account == null) TextButton(onClick = connect) { Text("Connect your library channels") }
            else if (model.sportsListings.isEmpty()) Text(if (model.busy) "Loading your library listings…" else "No sports broadcasts were reported by your library.")
        }
        items(if (listingOwner == null) emptyList() else model.sportsListings, key = { it.first + "/" + it.second?.id }) { listing ->
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(listing.first)
                listing.second?.let { channel ->
                    OutlinedButton(onClick = { if (model.core.account == listingOwner) selectLibraryChannel(channel) }) { Text("View " + channel.name) }
                }
            }
        }
        item { SportsSource(league) }
    }
}
@Composable private fun SportsTeamLine(team: PublicSportsTeam, modifier: Modifier = Modifier) {
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        SportsLogo(team, Modifier.size(40.dp))
        Text(team.name, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
        team.score?.let { Text(it, style = MaterialTheme.typography.headlineSmall) }
    }
}
@Composable private fun SportsLogo(team: PublicSportsTeam, modifier: Modifier) {
    var bitmap by remember(team.id, team.logo) { mutableStateOf<Bitmap?>(null) }
    LaunchedEffect(team.id, team.logo) {
        team.logo?.takeIf(::publicSportsLogo)?.let { url ->
            val result = Artwork.publicSourcePortrait(url)
            currentCoroutineContext().ensureActive()
            bitmap = result
        }
    }
    Box(modifier, contentAlignment = Alignment.Center) {
        bitmap?.let { Image(it.asImageBitmap(), contentDescription = team.name + " logo", modifier = Modifier.fillMaxSize(), contentScale = ContentScale.Fit) }
            ?: Text(team.abbreviation ?: team.name.take(3), style = MaterialTheme.typography.labelMedium)
    }
}
@Composable private fun SportsLoadStatus(loading: Boolean, problem: String?, fetchedAt: String?, stale: Boolean, retry: () -> Unit) {
    if (loading) LinearProgressIndicator(Modifier.fillMaxWidth())
    problem?.let { Text(it); TextButton(onClick = retry, enabled = !loading) { Text("Retry sports feed") } }
    fetchedAt?.let { Text("ESPN · updated " + it + if (stale) " · saved response" else "", style = MaterialTheme.typography.bodySmall) }
}
@Composable private fun SportsSource(league: PublicSportsLeague) {
    val uri = LocalUriHandler.current
    var failure by remember { mutableStateOf(false) }
    TextButton(onClick = { runCatching { uri.openUri("https://www.espn.com/" + when (league) {
        PublicSportsLeague.EPL, PublicSportsLeague.MLS -> "soccer/"
        else -> league.id + "/"
    }) }.onFailure { failure = true } }) { Text("Scores and information: ESPN") }
    if (failure) Text("This device could not open ESPN. Visit www.espn.com.")
}
@Composable private fun SportsFollowing(core: CoreClient, league: PublicSportsLeague, active: Boolean,
    television: Boolean, following: Set<String>) {
    val context = LocalContext.current
    var retry by remember { mutableIntStateOf(0) }
    val load = rememberSportsLoad(core, "teams/" + league.id, retry, active) { current -> core.publicSportsTeams(league, current) }
    LazyColumn(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(12.dp), contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            Text("Follow " + league.title + " teams", style = MaterialTheme.typography.titleLarge)
            Text("Saved on this device. Your follows filter Scores without a library account.")
            SportsLoadStatus(load.loading, load.problem, load.feed?.fetchedAt, load.feed?.stale == true) { retry++ }
            PublicSportsFollowing.problem?.let { Text(it) }
        }
        items(load.feed?.data.orEmpty(), key = { it.id }) { team ->
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(if (television) 20.dp else 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    SportsTeamLine(team)
                    val saved = team.followKey(league) in following
                    OutlinedButton(onClick = { PublicSportsFollowing.set(context, team, league, !saved) }) {
                        Text(if (saved) "Unfollow " + team.name else "Follow " + team.name)
                    }
                }
            }
        }
        item { SportsSource(league) }
    }
}
@Composable private fun SportsStandings(core: CoreClient, league: PublicSportsLeague, active: Boolean,
    television: Boolean, following: Set<String>) {
    var retry by remember { mutableIntStateOf(0) }
    val load = rememberSportsLoad(core, "standings/" + league.id, retry, active) { current -> core.publicSportsStandings(league, current) }
    LazyColumn(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(12.dp), contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            Text(league.title + " standings", style = MaterialTheme.typography.titleLarge)
            SportsLoadStatus(load.loading, load.problem, load.feed?.fetchedAt, load.feed?.stale == true) { retry++ }
            TextButton(onClick = { retry++ }, enabled = !load.loading) { Text("Refresh standings") }
        }
        if (load.feed?.data?.isEmpty() == true) item { Text("ESPN has not reported standings for this league.") }
        load.feed?.data.orEmpty().forEach { group ->
            item(key = "group/" + group.id) { Text(group.name, style = MaterialTheme.typography.titleLarge) }
            items(group.entries, key = { group.id + "/" + it.team.id }) { standing ->
                Card(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(if (television) 20.dp else 16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        standing.rank?.let { Text("Rank " + it, style = MaterialTheme.typography.labelLarge) }
                        SportsTeamLine(standing.team)
                        if (standing.team.followKey(league) in following) Text("Following", color = MaterialTheme.colorScheme.primary)
                        standing.stats.forEach { (label, value) -> Text(label + ": " + value, style = MaterialTheme.typography.bodyMedium) }
                    }
                }
            }
        }
        item { SportsSource(league) }
    }
}
@Composable private fun SportsGame(core: CoreClient, selected: PublicSportsEvent, television: Boolean, active: Boolean,
    following: Set<String>, dismiss: () -> Unit) {
    var tab by rememberSaveable(selected.key) { mutableStateOf("Summary") }
    var retry by remember { mutableIntStateOf(0) }
    val context = LocalContext.current
    val uri = LocalUriHandler.current
    var sourceProblem by remember(selected.key) { mutableStateOf(false) }
    val load = rememberSportsLoad(core, "game/" + selected.key + "/" + selected.home.id + "/" + selected.away.id,
        retry, active) { current -> core.publicSportsEvent(selected, current) }
    val event = load.feed?.data ?: selected
    Dialog(onDismissRequest = dismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        BackHandler(onBack = dismiss)
        Surface(Modifier.fillMaxSize()) {
            Column(Modifier.fillMaxSize().padding(if (television) 28.dp else 16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                TextButton(onClick = dismiss) { Text("Back to scores") }
                Text(event.name, style = MaterialTheme.typography.headlineSmall)
                Text(event.startLabel(), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    listOf("Summary", "Stats", "Plays").forEach { value ->
                        FilterChip(selected = tab == value, onClick = { tab = value }, label = { Text(value) })
                    }
                    TextButton(onClick = { retry++ }, enabled = !load.loading) { Text("Refresh game") }
                }
                LazyColumn(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(12.dp), contentPadding = PaddingValues(bottom = 24.dp)) {
                    item { SportsLoadStatus(load.loading, load.problem, load.feed?.fetchedAt, load.feed?.stale == true) { retry++ } }
                    when (tab) {
                        "Stats" -> {
                            if (load.feed != null && event.stats.isEmpty()) item { Text("ESPN has not reported team statistics for this game.") }
                            items(event.stats, key = { it.name }) { stat ->
                                Card(Modifier.fillMaxWidth()) { Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                    Text(stat.label, style = MaterialTheme.typography.titleMedium)
                                    Text(event.away.name + ": " + (stat.away ?: "Not reported"))
                                    Text(event.home.name + ": " + (stat.home ?: "Not reported"))
                                } }
                            }
                        }
                        "Plays" -> {
                            if (load.feed != null && event.plays.isEmpty()) item { Text("ESPN has not reported play-by-play for this game.") }
                            items(event.plays, key = { it.id }) { play ->
                                Card(Modifier.fillMaxWidth()) { Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                    Text(listOfNotNull(play.period?.let { "Period " + it }, play.clock).joinToString(" · "),
                                        style = MaterialTheme.typography.labelLarge)
                                    Text(play.text, style = MaterialTheme.typography.bodyLarge)
                                    if (play.homeScore != null || play.awayScore != null)
                                        Text(event.away.abbreviation.orEmpty() + " " + play.awayScore.orEmpty() + " · " +
                                            event.home.abbreviation.orEmpty() + " " + play.homeScore.orEmpty())
                                    if (play.scoring) Text("Scoring play", color = MaterialTheme.colorScheme.primary)
                                } }
                            }
                        }
                        else -> {
                            item {
                                SportsTeamLine(event.away, Modifier.fillMaxWidth())
                                SportsTeamLine(event.home, Modifier.fillMaxWidth())
                                Text(event.status.detail ?: "Game status not reported", style = MaterialTheme.typography.titleMedium)
                                event.venue?.let { Text(it) }
                                if (event.broadcasts.isNotEmpty()) Text("Reported broadcasts: " + event.broadcasts.joinToString(", "))
                                load.feed?.detail?.rows?.forEach { (label, value) ->
                                    Text(label, style = MaterialTheme.typography.labelLarge)
                                    Text(value)
                                }
                            }
                            items(listOf(event.away, event.home), key = { it.id }) { team ->
                                val saved = team.followKey(event.league) in following
                                OutlinedButton(onClick = { PublicSportsFollowing.set(context, team, event.league, !saved) }) {
                                    Text(if (saved) "Unfollow " + team.name else "Follow " + team.name)
                                }
                            }
                            item {
                                Text("Your library determines access to its channels.")
                                val detail = load.feed?.detail
                                if (detail?.offers?.isNotEmpty() == true) {
                                    Text("Reported coverage", style = MaterialTheme.typography.titleMedium)
                                    detail.coverageObservedAt?.let { Text("ESPN · $it", style = MaterialTheme.typography.bodySmall) }
                                    detail.offers.forEach { offer ->
                                        Text(offer.broadcaster + " · " + offer.medium)
                                        Text(offer.note, style = MaterialTheme.typography.bodySmall)
                                        TextButton(onClick = { runCatching { uri.openUri(offer.sourceUrl) }.onFailure { sourceProblem = true } }) {
                                            Text("Open provider listing")
                                        }
                                    }
                                    if (sourceProblem) Text("This device could not open the provider page.")
                                } else Text("The provider has not supplied event-specific broadcast listings.")
                                Text("Provider listings do not establish a playable stream or subscription access.")
                            }
                        }
                    }
                    item { SportsSource(event.league) }
                }
            }
        }
    }
}
