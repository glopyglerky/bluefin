package org.bluefin.android

import android.content.ComponentName
import androidx.activity.compose.BackHandler
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The service owns public audio; closing this sheet keeps its admitted queue alive. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
@Composable internal fun FreeLibraryAudioScreen(selection: FreeLibraryPlayback, model: LibraryModel, done: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val owner = remember(selection.key) { model.core.account }
    var controller by remember(selection.key) { mutableStateOf<MediaController?>(null) }
    var issue by remember(selection.key) { mutableStateOf<String?>(null) }
    var status by remember(selection.key) { mutableStateOf("Preparing audio…") }
    DisposableEffect(selection.key) {
        val future = MediaController.Builder(context, SessionToken(context,
            ComponentName(context, MusicService::class.java))).buildAsync()
        var disposed = false
        future.addListener({
            if (!disposed) {
                try {
                    controller = future.get()
                    check(model.core.account == owner && !model.core.cleanupPending &&
                        FreeLibraryPreferences.read(context) == selection.access) {
                        "The account or source selection changed."
                    }
                    MusicService.startFree(context, selection)
                } catch (failure: Exception) { issue = failure.message ?: "Audio could not start." }
            }
        }, androidx.core.content.ContextCompat.getMainExecutor(context))
        onDispose { disposed = true; MediaController.releaseFuture(future) }
    }
    LaunchedEffect(selection.key) {
        while (true) {
            delay(250)
            MusicService.freeStatus(selection.key)?.let { status = it }
        }
    }
    BackHandler(onBack = done)
    val allowed = { model.core.account == owner && !model.core.cleanupPending &&
        MusicService.current()?.publicPlayback?.key == selection.key &&
        FreeLibraryPreferences.read(context) == selection.access }
    ExpandedMusicPlayer(selection.item.title, selection.item.creator, issue ?: status, controller, allowed,
        collapse = done, stop = {
            scope.launch {
                if (MusicService.current()?.publicPlayback?.key == selection.key) MusicService.stopAndJoin()
                done()
            }
        }, attribution = selection.item.attribution + "\n" + selection.item.licenseName,
        artworkItem = selection.item.takeIf { it.artwork != null })

}
