package org.bluefin.android

import android.net.Uri
import android.os.Handler
import android.os.Looper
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
import androidx.media3.datasource.BaseDataSource
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DataSpec
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.session.MediaSession
import androidx.media3.ui.PlayerView
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import java.io.IOException
import java.util.concurrent.atomic.AtomicReference

/** A Media3 loading thread reads at most 60 KiB from the exact native handle. No URL fallback or disk cache. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
internal class PeerAudioDataSource(private val reader: PeerMusicReader) : BaseDataSource(true) {
    val resourceUri: Uri = Uri.parse("bluefin-peer-audio://" + reader.occurrence + "/track." + reader.offer.item.format)
    private var opened = false
    private var position = 0L
    private var remaining = 0L
    override fun open(dataSpec: DataSpec): Long {
        if (opened || !reader.isActive || dataSpec.uri != resourceUri || dataSpec.httpMethod != DataSpec.HTTP_METHOD_GET ||
            dataSpec.httpBody != null || dataSpec.httpRequestHeaders.isNotEmpty() ||
            dataSpec.position !in 0..reader.offer.item.byteLength) throw IOException("Invalid shared song range.")
        transferInitializing(dataSpec)
        position = dataSpec.position
        val available = reader.offer.item.byteLength - position
        if (dataSpec.length != C.LENGTH_UNSET.toLong() && dataSpec.length < 0) throw IOException("Invalid shared song length.")
        remaining = if (dataSpec.length == C.LENGTH_UNSET.toLong()) available else minOf(available, dataSpec.length)
        opened = true; transferStarted(dataSpec)
        return remaining
    }
    override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
        require(offset >= 0 && length >= 0 && offset <= buffer.size - length)
        if (!opened || !reader.isActive) throw IOException("The shared song is closed.")
        if (length == 0) return 0
        if (remaining == 0L) return C.RESULT_END_OF_INPUT
        val count = minOf(length.toLong(), remaining, peerAudioRangeBytes.toLong()).toInt()
        val bytes = reader.read(position, count)
        try {
            System.arraycopy(bytes, 0, buffer, offset, bytes.size)
            position += bytes.size; remaining -= bytes.size
            bytesTransferred(bytes.size)
            return bytes.size
        } finally { bytes.fill(0) }
    }
    override fun getUri(): Uri? = resourceUri.takeIf { opened }
    override fun close() {
        if (opened) { opened = false; transferEnded() }
        // Media3 reopens this data source on seek. The playback occurrence owns native close.
    }
}

@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
@Composable internal fun PeerSongPlaybackScreen(core: CoreClient, coordinator: DeviceLinkCoordinator,
    offer: PeerMusicOffer, done: () -> Unit) {
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val owner = remember { core.account }
    val reader = remember { AtomicReference<PeerMusicReader?>(null) }
    val player = remember { ExoPlayer.Builder(context)
        .setMediaSourceFactory(DefaultMediaSourceFactory(DataSource.Factory {
            PeerAudioDataSource(checkNotNull(reader.get()) { "The shared song is not open." })
        })).build().apply {
            setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MUSIC).build(), true)
            setHandleAudioBecomingNoisy(true)
        } }
    val session = remember(player) { MediaSession.Builder(context, player).build() }
    var status by remember { mutableStateOf("Opening shared song…") }
    var closing by remember { mutableStateOf(false) }
    var disposed by remember { mutableStateOf(false) }
    var started by remember { mutableStateOf(false) }
    var exit by remember { mutableStateOf(false) }
    var lease by remember { mutableStateOf<VideoReaders.Lease?>(null) }
    fun stop() {
        closing = true; reader.get()?.invalidate()
        if (!disposed) { player.stop(); player.clearMediaItems() }
    }
    DisposableEffect(player, lifecycle) {
        lease = foregroundVideoReaders.register { stop() }
        val listener = object : Player.Listener {
            override fun onIsPlayingChanged(playing: Boolean) { if (playing) status = "Playing shared song" }
            override fun onPlayerError(error: PlaybackException) { status = "Shared song unavailable: " + error.errorCodeName; stop() }
            override fun onPlaybackStateChanged(state: Int) { if (state == Player.STATE_ENDED) { status = "Song finished"; stop() } }
        }
        val observer = LifecycleEventObserver { _, event -> if (event == Lifecycle.Event.ON_STOP) stop() }
        player.addListener(listener); lifecycle.addObserver(observer)
        onDispose {
            lifecycle.removeObserver(observer); player.removeListener(listener); stop()
            disposed = true; session.release(); player.release()
            if (!started) foregroundVideoReaders.finished(lease)
        }
    }
    LaunchedEffect(player) {
        started = true
        val captured = lease
        fun checkCurrent() {
            check(!closing && !disposed && lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED) &&
                core.account == owner && !core.cleanupPending) { "The shared song player was closed." }
        }
        try {
            check(captured != null) { "Finish closing the previous player first." }
            MusicService.stopAndJoin()
            checkCurrent()
            val opened = coordinator.openSong(offer)
            // The coroutine cannot abandon a native reader between its receipt and local ownership.
            withContext(NonCancellable) {
                reader.set(opened)
                opened.closed.invokeOnCompletion {
                    Handler(Looper.getMainLooper()).post { foregroundVideoReaders.finished(captured) }
                }
            }
            currentCoroutineContext().ensureActive(); checkCurrent()
            val uri = PeerAudioDataSource(opened).resourceUri
            player.setMediaItem(MediaItem.Builder().setMediaId(opened.occurrence).setUri(uri).setMimeType(offer.item.mimeType)
                .setMediaMetadata(MediaMetadata.Builder().setTitle(offer.item.title).build()).build())
            player.prepare(); player.play()
            while (!closing) {
                delay(250)
                if (!opened.isActive || core.account != owner || core.cleanupPending) stop()
            }
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { status = failure.message ?: "The shared song could not play." }
        finally {
            withContext(NonCancellable) {
                stop()
                try {
                    reader.get()?.let { coordinator.closeSong(it.handle) }
                    foregroundVideoReaders.finished(captured)
                } catch (failure: Exception) {
                    // Keep custody until a later explicit close succeeds; its completion callback releases this lease.
                    if (!disposed) status = "The shared song stopped. Retry closing it from Connect."
                }
            }
        }
    }
    LaunchedEffect(exit) { if (exit) done() }
    BackHandler { stop(); exit = true }
    Column(Modifier.fillMaxSize().padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(offer.item.title, style = MaterialTheme.typography.headlineSmall)
        Text(status)
        AndroidView(factory = { PlayerView(it).apply { applyBluefinPlayerColors(); this.player = player; useController = true; requestFocus() } },
            modifier = Modifier.fillMaxWidth().weight(1f), update = { it.player = player; it.applyBluefinPlayerColors() })
        Text("Shared by " + offer.issuer.label + " · access ends when stopped, revoked or expired.", style = MaterialTheme.typography.bodySmall)
        Button(onClick = { stop(); exit = true }) { Text("Stop shared song") }
    }
}
