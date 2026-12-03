package org.bluefin.android

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.os.PersistableBundle
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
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
import kotlinx.coroutines.launch

/** Sender selection and receiver playback are separate, explicit actions. No code is saved in instance state. */
@Composable internal fun DevicePeerMusicPanel(core: CoreClient, coordinator: DeviceLinkCoordinator,
    view: DeviceLinkView?, television: Boolean, unavailable: Boolean, changed: suspend () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var catalog by remember { mutableStateOf<ImportedAudioCatalog?>(null) }
    var busy by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    var selectedPeer by remember { mutableStateOf<DeviceLinkPeer?>(null) }
    var selection by remember { mutableStateOf<Pair<DeviceLinkPeer, ImportedAudio>?>(null) }
    var removal by remember { mutableStateOf<ImportedAudio?>(null) }
    var query by remember { mutableStateOf("") }
    var visible by remember { mutableIntStateOf(20) }
    var draft by remember { mutableStateOf("") }
    var preview by remember { mutableStateOf<PeerMusicOffer?>(null) }
    var playing by remember { mutableStateOf<PeerMusicOffer?>(null) }
    suspend fun action(work: suspend () -> Unit) {
        if (busy) return
        busy = true
        try { work(); changed(); problem = null }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { problem = failure.message ?: "The song action could not finish. Try again." }
        finally { busy = false }
    }
    val importer = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) scope.launch { action { catalog = OwnedAudioFiles(context.applicationContext).importSelected(uri, coordinator) } }
    }
    LaunchedEffect(coordinator) { action { catalog = coordinator.importedAudio() } }
    LaunchedEffect(query) { visible = 20 }
    val canChange = !busy && !unavailable && view != null
    HorizontalDivider()
    Text("Share a local song", style = MaterialTheme.typography.titleLarge)
    Text("Choose an imported audio file and a linked device. You can share with several devices at once and stop each share separately. Each song code allows playback for up to ten minutes while Bluefin stays open.")
    if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    view?.music?.shares?.forEach { active ->
        Text("Sharing " + active.offer.item.title + " with " + active.peer.label)
        if (active.expiresAtUnixMs > System.currentTimeMillis()) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = {
                    val clip = ClipData.newPlainText("Bluefin shared song", active.offer.code())
                    clip.description.extras = PersistableBundle().apply { putBoolean("android.content.extra.IS_SENSITIVE", true) }
                    (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(clip)
                }, enabled = canChange) { Text("Copy song code") }
                OutlinedButton(onClick = {
                    runCatching { context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).apply {
                        type = "text/plain"; putExtra(Intent.EXTRA_TEXT, active.offer.code())
                    }, "Send Bluefin song code")) }.onFailure { problem = "The share menu is unavailable. Copy the song code." }
                }, enabled = canChange) { Text("Send code") }
            }
        } else Text("This song code has expired.")
        Button(onClick = { scope.launch { action { coordinator.stopSharing(active.offer.grantId) } } }, enabled = !busy) { Text("Stop sharing") }
    }
    OutlinedButton(onClick = {
        runCatching { importer.launch(arrayOf("audio/*")) }.onFailure { problem = "The system audio picker is unavailable on this device." }
    }, enabled = canChange) { Text("Import audio to share") }
    OutlinedButton(onClick = { scope.launch { action { catalog = coordinator.importedAudio() } } }, enabled = !busy) { Text("Refresh imported audio") }
    if (view?.peers?.isEmpty() == true) Text("Link another Bluefin device before sharing.")
    view?.peers?.forEach { peer ->
        FilterChip(selected = selectedPeer == peer, onClick = { selectedPeer = peer }, enabled = canChange, label = { Text(peer.label) })
    }
    TextEntry(query, { if (it.toByteArray(Charsets.UTF_8).size <= 512) query = it }, "Find imported audio", television, Modifier.fillMaxWidth())
    val matches = catalog?.items.orEmpty().filter { query.isBlank() || it.title.contains(query, ignoreCase = true) }
    if (catalog != null && matches.isEmpty()) Text(if (catalog!!.items.isEmpty()) "No imported audio yet." else "No matching imported audio.")
    matches.take(visible).forEach { track ->
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Column(Modifier.weight(1f)) {
                Text(track.title, style = MaterialTheme.typography.titleMedium)
                Text(track.format.uppercase() + " · imported on this device", style = MaterialTheme.typography.bodySmall)
            }
            TextButton(onClick = { selectedPeer?.let { selection = it to track } },
                enabled = canChange && selectedPeer in view?.peers.orEmpty() && view!!.music.shares.size < peerAudioMaximumShares) { Text("Share") }
            TextButton(onClick = { removal = track }, enabled = canChange) { Text("Remove") }
        }
    }
    if (matches.size > visible) TextButton(onClick = { visible = (visible + 20).coerceAtMost(10_000) }) { Text("Show more imported audio") }
    Text("Only share audio you are permitted to share. A device link does not grant access to other songs or connected libraries.",
        style = MaterialTheme.typography.bodySmall)
    HorizontalDivider()
    Text("Play a shared song", style = MaterialTheme.typography.titleLarge)
    TextEntry(draft, {
        if (it.toByteArray(Charsets.UTF_8).size <= peerAudioCodeBytes) { draft = it; preview = null }
    }, "Shared song code", television, Modifier.fillMaxWidth())
    OutlinedButton(onClick = {
        runCatching { PeerMusicOffer.decode(draft) }.onSuccess { offer ->
            if (offer.issuer in view?.peers.orEmpty()) { preview = offer; problem = null }
            else problem = "Link the device that shared this song first."
        }.onFailure { problem = "Enter a valid Bluefin shared song code." }
    }, enabled = canChange && draft.isNotBlank()) { Text("Review shared song") }
    preview?.let { offer ->
        Text(offer.item.title + " · " + offer.issuer.label)
        Button(onClick = { playing = offer; draft = ""; preview = null },
            enabled = canChange && view?.music?.reading == null && offer.issuer in view?.peers.orEmpty(),
            modifier = Modifier.semantics { contentDescription = "Play reviewed shared song" }) { Text("Play shared song") }
    }
    view?.music?.reading?.let { reader ->
        OutlinedButton(onClick = { scope.launch { action { coordinator.closeSong(reader.handle) } } }, enabled = !busy) {
            Text(if (reader.isActive) "Stop shared song" else "Retry closing shared song")
        }
    }
    selection?.let { (peer, track) ->
        AlertDialog(onDismissRequest = { selection = null },
            title = { Text("Share this song?") },
            text = { Text(track.title + " will be available only to " + peer.label + " for up to ten minutes. You can stop sharing at any time.") },
            confirmButton = { TextButton(onClick = { selection = null; scope.launch { action { coordinator.shareAudio(peer, track.id) } } }) { Text("Share song") } },
            dismissButton = { TextButton(onClick = { selection = null }) { Text("Cancel") } })
    }
    removal?.let { track ->
        AlertDialog(onDismissRequest = { removal = null }, title = { Text("Remove imported audio?") },
            text = { Text("Remove " + track.title + " from Bluefin and stop all of its active shares. The original selected file stays on your device.") },
            confirmButton = { TextButton(onClick = { removal = null; scope.launch { action { catalog = coordinator.removeAudio(track.id) } } }) { Text("Remove import") } },
            dismissButton = { TextButton(onClick = { removal = null }) { Text("Keep import") } })
    }
    playing?.let { offer ->
        Dialog(onDismissRequest = { playing = null }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
            Surface(Modifier.fillMaxSize()) {
                PeerSongPlaybackScreen(core, coordinator, offer) { playing = null; scope.launch { changed() } }
            }
        }
    }
}
