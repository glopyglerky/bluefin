package org.bluefin.android

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.session.MediaSession
import androidx.media3.ui.PlayerView
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive

internal data class PickedDeviceMedia private constructor(val uri: String, val title: String, val mimeType: String,
    val occurrence: String = java.util.UUID.randomUUID().toString()) {
    companion object {
        fun read(context: Context, uri: Uri): PickedDeviceMedia {
            require(uri.scheme == "content") { "Choose a file with the system document picker." }
            val mime = context.contentResolver.getType(uri).orEmpty()
            require(mime.startsWith("audio/") || mime.startsWith("video/")) { "Choose an audio or video file." }
            val name = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
                if (it.moveToFirst()) it.getString(0)?.filterNot(Char::isISOControl)?.take(256) else null
            }?.takeIf(String::isNotBlank) ?: "Selected media"
            return PickedDeviceMedia(uri.toString(), name, mime)
        }
    }
}

/** Only the system-picker grant is opened. This route never resolves a server item or sends reports. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
@Composable internal fun PickedMediaPlaybackScreen(item: PickedDeviceMedia, model: LibraryModel, done: () -> Unit) {
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val owner = remember(item.occurrence) { model.core.account }
    var status by remember(item.occurrence) { mutableStateOf("Preparing selected file…") }
    var close by remember(item.occurrence) { mutableStateOf(false) }
    var ready by remember(item.occurrence) { mutableStateOf(false) }
    val player = remember(item.occurrence) { ExoPlayer.Builder(context).build().apply {
        setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA)
            .setContentType(if (item.mimeType.startsWith("audio/")) C.AUDIO_CONTENT_TYPE_MUSIC else C.AUDIO_CONTENT_TYPE_MOVIE).build(), true)
        setHandleAudioBecomingNoisy(true)
    } }
    val session = remember(player) { MediaSession.Builder(context, player).build() }
    DisposableEffect(player, lifecycle) {
        val lease = foregroundVideoReaders.register { close = true; player.stop(); player.clearMediaItems() }
        ready = lease != null
        val listener = object : Player.Listener {
            override fun onPlayerError(error: PlaybackException) { status = "Playback failed: " + error.errorCodeName; player.stop() }
            override fun onIsPlayingChanged(playing: Boolean) { if (playing) status = "Playing selected file" }
        }
        val observer = LifecycleEventObserver { _, event -> if (event == Lifecycle.Event.ON_STOP) {
            player.stop(); close = true
        } }
        player.addListener(listener); lifecycle.addObserver(observer)
        onDispose {
            lifecycle.removeObserver(observer); player.removeListener(listener)
            player.stop(); player.clearMediaItems(); session.release(); player.release()
            foregroundVideoReaders.finished(lease)
        }
    }
    LaunchedEffect(item.occurrence) {
        try {
            check(ready) { "Finish closing the previous player first." }
            MusicService.stopAndJoin()
            currentCoroutineContext().ensureActive()
            check(!close && model.core.account == owner && lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED))
            check(Uri.parse(item.uri).scheme == "content")
            player.setMediaItem(MediaItem.Builder().setMediaId(item.occurrence).setUri(item.uri).setMimeType(item.mimeType)
                .setMediaMetadata(MediaMetadata.Builder().setTitle(item.title).build()).build())
            player.prepare(); player.play()
            while (!close) {
                delay(250)
                if (model.core.account != owner || model.core.cleanupPending) {
                    player.stop(); player.clearMediaItems(); close = true
                }
            }
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { status = failure.message ?: "The selected file could not play." }
    }
    LaunchedEffect(close) { if (close) done() }
    BackHandler { close = true }
    Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(item.title, style = MaterialTheme.typography.headlineSmall)
        Text(status)
        AndroidView(factory = { PlayerView(it).apply { applyBluefinPlayerColors(); this.player = player; useController = true; requestFocus() } },
            modifier = Modifier.fillMaxWidth().weight(1f), update = { it.player = player; it.applyBluefinPlayerColors() })
        Text("On this device · selected with the system file picker", style = MaterialTheme.typography.bodySmall)
        Button(onClick = { close = true }) { Text("Back to library") }
    }
}
