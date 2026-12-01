package org.bluefin.android

import android.content.ComponentName
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.media3.common.C
import androidx.media3.common.Player
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@Composable private fun Modifier.collapseMusic(onCollapse: () -> Unit): Modifier {
    val latest by rememberUpdatedState(onCollapse)
    val slop = LocalViewConfiguration.current.touchSlop
    val distance = with(LocalDensity.current) { 72.dp.toPx() }
    return pointerInput(slop, distance) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            val gesture = MusicCollapseDrag(slop, distance)
            while (true) {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                if (event.changes.count { it.pressed } > 1) { gesture.cancel(); break }
                val change = event.changes.firstOrNull { it.id == down.id }
                if (change == null) { gesture.cancel(); break }
                val delta = change.position - down.position
                val owns = gesture.move(delta.x, delta.y)
                if (owns) change.consume()
                if (!change.pressed) {
                    if (gesture.finish()) latest()
                    break
                }
            }
        }
    }
}

private data class MusicDisplay(
    val title: String = "", val artist: String = "", val playing: Boolean = false,
    val position: Long = 0, val duration: Long = 0, val volume: Float = 1f
)

@Composable private fun musicDisplay(player: Player?): MusicDisplay {
    var value by remember(player) { mutableStateOf(MusicDisplay()) }
    LaunchedEffect(player) {
        while (player != null) {
            runCatching {
                MusicDisplay(player.mediaMetadata.title?.toString().orEmpty(),
                    player.mediaMetadata.artist?.toString().orEmpty(), player.isPlaying,
                    player.currentPosition.coerceAtLeast(0),
                    player.duration.takeIf { it != C.TIME_UNSET && it > 0 } ?: 0,
                    player.volume.coerceIn(0f, 1f))
            }.onSuccess { value = it }
            delay(200)
        }
    }
    return value
}

private fun musicTime(milliseconds: Long): String {
    val seconds = milliseconds.coerceAtLeast(0) / 1000
    return java.lang.String.format(java.util.Locale.ROOT, "%d:%02d", seconds / 60, seconds % 60)
}

@Composable private fun MusicTransport(player: Player?, allowed: () -> Boolean, display: MusicDisplay, compact: Boolean) {
    fun enabled(command: Int) = allowed() && player?.isCommandAvailable(command) == true
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
        TextButton(onClick = { if (enabled(Player.COMMAND_SEEK_TO_PREVIOUS)) player?.seekToPrevious() },
            enabled = enabled(Player.COMMAND_SEEK_TO_PREVIOUS),
            modifier = Modifier.semantics { contentDescription = "Previous music track" }) { Text(if (compact) "Back" else "Previous") }
        Button(onClick = {
            if (enabled(Player.COMMAND_PLAY_PAUSE)) {
                if (player?.isPlaying == true) player.pause() else player?.play()
            }
        }, enabled = enabled(Player.COMMAND_PLAY_PAUSE),
            modifier = Modifier.semantics { contentDescription = if (display.playing) "Pause music" else "Play music" }) {
            Text(if (display.playing) "Pause" else "Play")
        }
        TextButton(onClick = { if (enabled(Player.COMMAND_SEEK_TO_NEXT)) player?.seekToNext() },
            enabled = enabled(Player.COMMAND_SEEK_TO_NEXT),
            modifier = Modifier.semantics { contentDescription = "Next music track" }) { Text("Next") }
    }
}

@Composable private fun MusicSliders(player: Player?, allowed: () -> Boolean, display: MusicDisplay) {
    var seeking by remember(player) { mutableStateOf<Float?>(null) }
    var adjustingVolume by remember(player) { mutableStateOf<Float?>(null) }
    val duration = display.duration.coerceAtMost(7L * 24 * 60 * 60 * 1000)
    val seekable = allowed() && duration > 0 && player?.isCommandAvailable(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM) == true
    val shown = (seeking?.toLong() ?: display.position).coerceIn(0, maxOf(1, duration))
    Text(musicTime(shown) + " / " + musicTime(duration), style = MaterialTheme.typography.bodySmall)
    Slider(value = (seeking ?: shown.toFloat()).coerceIn(0f, maxOf(1f, duration.toFloat())),
        onValueChange = { seeking = it }, valueRange = 0f..maxOf(1f, duration.toFloat()), enabled = seekable,
        onValueChangeFinished = {
            seeking?.let { if (seekable && allowed()) player?.seekTo(it.toLong()) }
            seeking = null
        }, modifier = Modifier.fillMaxWidth().semantics { contentDescription = "Music position" })
    Text("Volume", style = MaterialTheme.typography.bodySmall)
    Slider(value = adjustingVolume ?: display.volume, onValueChange = { adjustingVolume = it; if (allowed()) player?.volume = it },
        onValueChangeFinished = { adjustingVolume = null },
        enabled = allowed() && player?.isCommandAvailable(Player.COMMAND_SET_VOLUME) == true,
        modifier = Modifier.fillMaxWidth().semantics { contentDescription = "Music volume" })
}

/** This surface changes presentation only. Its owner keeps the existing Media3 queue. */
@Composable internal fun ExpandedMusicPlayer(
    title: String, subtitle: String, status: String, player: Player?,
    allowed: () -> Boolean, collapse: () -> Unit, stop: () -> Unit,
    attribution: String = "", artworkItem: FreeLibraryItem? = null
) {
    val display = musicDisplay(player)
    BoxWithConstraints(Modifier.fillMaxSize().collapseMusic(collapse).padding(16.dp)
        .semantics { contentDescription = "Expanded Now Playing" }) {
        val landscape = maxWidth > maxHeight
        Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                IconButton(onClick = collapse, modifier = Modifier.semantics { contentDescription = "Collapse Now Playing" }) {
                    Icon(painterResource(R.drawable.bluefin_collapse), contentDescription = null)
                }
                Text("Now Playing", style = MaterialTheme.typography.titleMedium)
                TextButton(onClick = stop) { Text("Stop music") }
            }
            if (landscape) {
                Row(Modifier.weight(1f).fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(24.dp)) {
                    Column(Modifier.weight(1f).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(display.title.ifBlank { title }, style = MaterialTheme.typography.headlineSmall)
                        Text(display.artist.ifBlank { subtitle })
                        artworkItem?.let { FreeLibraryArtworkView(it, Modifier.fillMaxWidth().heightIn(max = 240.dp)) }
                        Text(status, style = MaterialTheme.typography.bodySmall)
                        if (attribution.isNotBlank()) Text(attribution, style = MaterialTheme.typography.bodySmall)
                    }
                    Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) {
                        MusicTransport(player, allowed, display, false)
                        MusicSliders(player, allowed, display)
                    }
                }
            } else {
                Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(display.title.ifBlank { title }, style = MaterialTheme.typography.headlineSmall)
                    Text(display.artist.ifBlank { subtitle })
                    artworkItem?.let { FreeLibraryArtworkView(it, Modifier.fillMaxWidth().heightIn(max = 240.dp)) }
                    Text(status, style = MaterialTheme.typography.bodySmall)
                    if (attribution.isNotBlank()) Text(attribution, style = MaterialTheme.typography.bodySmall)
                }
                MusicTransport(player, allowed, display, false)
                MusicSliders(player, allowed, display)
            }
        }
    }
}

@Composable private fun attachedMusicController(service: MusicService?): MediaController? {
    val context = LocalContext.current
    var controller by remember(service) { mutableStateOf<MediaController?>(null) }
    DisposableEffect(service) {
        var disposed = false
        val future = if (service == null) null else MediaController.Builder(context,
            SessionToken(context, ComponentName(context, MusicService::class.java))).buildAsync()
        future?.addListener({
            if (!disposed && MusicService.current() === service)
                runCatching { future.get() }.onSuccess { controller = it }
        }, androidx.core.content.ContextCompat.getMainExecutor(context))
        onDispose { disposed = true; future?.let(MediaController::releaseFuture) }
    }
    return controller
}

/** The bottom bar attaches only to an existing service. It never starts a queue. */
@Composable internal fun MusicNowPlaying(open: () -> Unit) {
    val context = LocalContext.current
    val core = remember(context) { BluefinRuntime.core(context) }
    var service by remember { mutableStateOf<MusicService?>(null) }
    LaunchedEffect(Unit) {
        while (true) {
            service = MusicService.current()?.takeIf { it.hasActivePlayback && !core.cleanupPending }
            delay(200)
        }
    }
    val owned = service ?: return
    val owner = remember(owned) { core.account }
    val player = attachedMusicController(owned)
    val display = musicDisplay(player)
    val allowed = { MusicService.current() === owned && owned.hasActivePlayback && core.account == owner && !core.cleanupPending }
    if (!allowed()) return
    Surface(Modifier.fillMaxWidth().semantics { contentDescription = "Bottom music mini-player" },
        tonalElevation = 0.dp, shadowElevation = 0.dp, color = MaterialTheme.colorScheme.surface) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton(onClick = { if (allowed()) open() }, modifier = Modifier.weight(1f)
                .semantics { contentDescription = "Open Now Playing" }) {
                Text(display.title.ifBlank { "Music" }, maxLines = 2)
            }
            Box(Modifier.widthIn(min = 200.dp, max = 260.dp)) { MusicTransport(player, allowed, display, true) }
        }
    }
}

/** Reopening the mini-player keeps the same service/session and queue position. */
@Composable internal fun CurrentMusicScreen(model: LibraryModel, done: () -> Unit) {
    val owned = remember { MusicService.current() }
    val owner = remember(owned) { model.core.account }
    val player = attachedMusicController(owned)
    val scope = rememberCoroutineScope()
    var status by remember { mutableStateOf("") }
    var publicSelection by remember { mutableStateOf<FreeLibraryPlayback?>(null) }
    val allowed = { owned != null && MusicService.current() === owned && owned.hasActivePlayback &&
        model.core.account == owner && !model.core.cleanupPending }
    LaunchedEffect(owned) {
        while (allowed()) {
            status = owned?.status.orEmpty()
            publicSelection = owned?.publicPlayback
            delay(200)
        }
        done()
    }
    BackHandler(onBack = done)
    ExpandedMusicPlayer(publicSelection?.item?.title ?: "Music", publicSelection?.item?.creator.orEmpty(), status, player, allowed,
        collapse = done, stop = { scope.launch { if (allowed()) MusicService.stopAndJoin(); done() } },
        attribution = publicSelection?.item?.let { it.attribution + "\n" + it.licenseName }.orEmpty(),
        artworkItem = publicSelection?.item?.takeIf { it.artwork != null })
}
