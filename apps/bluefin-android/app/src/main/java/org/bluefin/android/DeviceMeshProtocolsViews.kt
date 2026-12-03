package org.bluefin.android

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.PersistableBundle
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Foreground recovery for the protected installation, independent of a library account. */
@Composable internal fun ObserveDeviceMeshProtocols(core: CoreClient) {
    val context = LocalContext.current.applicationContext
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val scope = rememberCoroutineScope()
    DisposableEffect(context, lifecycle, core) {
        val nearby = DevicePeerNearby(context, core.deviceLinks)
        val network = MeshNetworkObserver(context) {
            scope.launch {
                nearby.refreshSoon()
                try { core.deviceLinks.meshNetworkChanged() }
                catch (cancelled: CancellationException) { throw cancelled }
                catch (_: Exception) { /* The device screen reports protected-store failures. */ }
            }
        }
        fun update() {
            if (lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) { network.start(); nearby.start() }
            else { network.stop(); nearby.stop() }
        }
        val observer = LifecycleEventObserver { _, _ -> update() }
        lifecycle.addObserver(observer); update()
        onDispose { lifecycle.removeObserver(observer); network.stop(); nearby.close() }
    }
    LaunchedEffect(core, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                try { core.deviceLinks.refreshMesh() }
                catch (cancelled: CancellationException) { throw cancelled }
                catch (_: Exception) { /* Keep the protected identity for an explicit retry. */ }
                delay(10_000)
            }
        }
    }
}

private fun copyMeshCode(context: Context, label: String, code: String) {
    val clip = ClipData.newPlainText(label, code)
    clip.description.extras = PersistableBundle().apply { putBoolean("android.content.extra.IS_SENSITIVE", true) }
    (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(clip)
}

@Composable internal fun DeviceMeshProtocolsPanel(coordinator: DeviceLinkCoordinator, view: DeviceLinkView?,
    television: Boolean, unavailable: Boolean, changed: suspend () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var pending by remember { mutableStateOf(emptySet<String>()) }
    var problem by remember { mutableStateOf<String?>(null) }
    var groupName by remember { mutableStateOf("") }
    var groupCode by remember { mutableStateOf("") }
    var groupPeers by remember { mutableStateOf(emptySet<DeviceLinkPeer>()) }
    var recipient by remember { mutableStateOf<DeviceLinkPeer?>(null) }
    var sharedText by remember { mutableStateOf("") }
    var incomingCode by remember { mutableStateOf("") }
    var preview by remember { mutableStateOf<DeviceBlobOffer?>(null) }
    var received by remember { mutableStateOf<ByteArray?>(null) }
    val latestReceived by rememberUpdatedState(received)
    DisposableEffect(Unit) { onDispose { latestReceived?.fill(0) } }
    suspend fun action(key: String, work: suspend () -> Unit) {
        if (key in pending) return
        pending = pending + key
        try { work(); changed(); problem = null }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { problem = failure.message ?: "The device mesh action could not finish. Try again." }
        finally { pending = pending - key }
    }
    val importer = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        val peer = recipient
        if (uri != null && peer != null) scope.launch {
            action("import") {
                val bytes = withContext(Dispatchers.IO) {
                    readSelectedMeshBlob { checkNotNull(context.contentResolver.openInputStream(uri)) { "This file is unavailable." } }
                }
                try { coordinator.shareMeshBlob(peer, bytes) } finally { bytes.fill(0) }
            }
        }
    }
    val exporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        val bytes = received?.copyOf()
        if (uri != null && bytes != null) scope.launch {
            try { action("save") { withContext(Dispatchers.IO) {
                checkNotNull(context.contentResolver.openOutputStream(uri)) { "The selected file cannot be written." }.use { it.write(bytes) }
            } } } finally { bytes.fill(0) }
        } else bytes?.fill(0)
    }
    val mesh = view?.mesh ?: DeviceMeshView()
    val canChange = !unavailable && view != null
    val ready = canChange && mesh.enabled && mesh.snapshot.running
    HorizontalDivider()
    Text("Device mesh", style = MaterialTheme.typography.titleLarge)
    Text(if (!mesh.enabled) "Device mesh paused." else if (mesh.snapshot.running) "Device mesh is running." else "Device mesh is starting or unavailable.")
    Text("Pairing saves a device identity. Choose group membership and file sharing separately.")
    mesh.problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    if (pending.isNotEmpty()) LinearProgressIndicator(Modifier.fillMaxWidth())
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedButton(onClick = { scope.launch { action("refresh") { coordinator.meshNetworkChanged() } } },
            enabled = canChange && "refresh" !in pending) { Text("Refresh connections") }
        OutlinedButton(onClick = { scope.launch { action("power") { coordinator.setMeshEnabled(!mesh.enabled) } } },
            enabled = canChange && "power" !in pending) { Text(if (mesh.enabled) "Pause mesh" else "Resume mesh") }
    }
    if (!mesh.snapshot.running && mesh.enabled) OutlinedButton(onClick = {
        scope.launch { action("start") { coordinator.setMeshEnabled(true) } }
    }, enabled = canChange && "start" !in pending) { Text("Start device mesh") }
    mesh.snapshot.peers.forEach { peer ->
        Text(peer.peer.label + " · " + peer.phase)
        peer.lastError?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
    }
    Text("Notification groups", style = MaterialTheme.typography.titleMedium)
    Text("Create a group or enter its code. On each device, select the linked devices allowed in that group. Notifications contain change hints, without files or library access.")
    TextEntry(groupName, { if (it.toByteArray(Charsets.UTF_8).size <= 160) groupName = it }, "Group name", television, Modifier.fillMaxWidth())
    TextEntry(groupCode, { if (it.length <= 69) groupCode = it }, "Group code (empty for a new group)", television, Modifier.fillMaxWidth())
    view?.peers?.forEach { peer ->
        FilterChip(selected = peer in groupPeers, onClick = { groupPeers = if (peer in groupPeers) groupPeers - peer else groupPeers + peer },
            enabled = canChange, label = { Text(peer.label) })
    }
    Button(onClick = { scope.launch { action("group") {
        coordinator.joinMeshGroup(groupName.trim(), groupCode, groupPeers.filter { it in view?.peers.orEmpty() })
        groupName = ""; groupCode = ""; groupPeers = emptySet()
    } } }, enabled = canChange && groupName.isNotBlank() && groupPeers.isNotEmpty() && "group" !in pending) {
        Text(if (groupCode.isBlank()) "Create group" else "Join group")
    }
    mesh.groups.forEach { group ->
        Text(group.name + " · " + group.peerEndpoints.size + " approved devices")
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton(onClick = { copyMeshCode(context, "Bluefin group code", group.code()) }) { Text("Copy group code") }
            TextButton(onClick = {
                groupName = group.name; groupCode = group.code()
                groupPeers = view?.peers.orEmpty().filter { it.endpointId in group.peerEndpoints }.toSet()
            }, enabled = canChange) { Text("Manage devices") }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton(onClick = { scope.launch { action("notify-" + group.topic) { coordinator.notifyMeshGroup(group.topic) } } },
                enabled = ready && "notify-" + group.topic !in pending) { Text("Send change hint") }
            TextButton(onClick = { scope.launch { action("leave-" + group.topic) { coordinator.leaveMeshGroup(group.topic) } } },
                enabled = canChange && "leave-" + group.topic !in pending) { Text("Leave group") }
        }
    }
    mesh.notices.takeLast(5).forEach { Text(it, style = MaterialTheme.typography.bodySmall) }
    HorizontalDivider()
    Text("Share a small file or text", style = MaterialTheme.typography.titleMedium)
    Text("Choose one linked recipient for each file grant. Files and text can be up to 32 KiB. Grants last ten minutes and stop when this mesh is paused or the app process ends. Received files can be up to 4 MiB. Larger songs use Share a local song below.")
    view?.peers?.forEach { peer ->
        FilterChip(selected = recipient == peer, onClick = { recipient = peer }, enabled = canChange, label = { Text(peer.label) })
    }
    TextEntry(sharedText, { if (it.toByteArray(Charsets.UTF_8).size <= meshImportMaximumBytes) sharedText = it }, "Text to share", television, Modifier.fillMaxWidth())
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedButton(onClick = { recipient?.let { peer -> scope.launch { action("text") {
            val bytes = sharedText.toByteArray(Charsets.UTF_8)
            try { coordinator.shareMeshBlob(peer, bytes); sharedText = "" } finally { bytes.fill(0) }
        } } } }, enabled = ready && recipient in view?.peers.orEmpty() && sharedText.isNotEmpty() && "text" !in pending) { Text("Share text") }
        OutlinedButton(onClick = { runCatching { importer.launch(arrayOf("*/*")) }
            .onFailure { problem = "The system file picker is unavailable on this device. You can share text." } },
            enabled = ready && recipient in view?.peers.orEmpty() && "import" !in pending) { Text("Choose file to share") }
    }
    mesh.snapshot.grants.forEach { grant ->
        Text(grant.offer.hash.take(12) + " · " + grant.offer.size + " bytes · " + grant.peer.label)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton(onClick = { copyMeshCode(context, "Bluefin file code", grant.offer.code()) },
                enabled = grant.offer.expiresAtUnixMs > System.currentTimeMillis()) { Text("Copy file code") }
            TextButton(onClick = { scope.launch { action(grant.offer.grantId) { coordinator.revokeMeshBlob(grant.offer.grantId) } } },
                enabled = canChange && grant.offer.grantId !in pending) { Text("Stop sharing file") }
        }
    }
    Text("Receive a shared file", style = MaterialTheme.typography.titleMedium)
    TextEntry(incomingCode, { if (it.toByteArray(Charsets.UTF_8).size <= 8192) { incomingCode = it; preview = null } },
        "File code", television, Modifier.fillMaxWidth())
    OutlinedButton(onClick = {
        runCatching { DeviceBlobOffer.decode(incomingCode) }.onSuccess { offer ->
            if (offer.issuer in view?.peers.orEmpty()) { preview = offer; problem = null }
            else problem = "Link the device that shared this file first."
        }.onFailure { problem = "Enter a valid Bluefin file code." }
    }, enabled = ready && incomingCode.isNotBlank()) { Text("Review file") }
    preview?.let { offer ->
        Text(offer.size.toString() + " bytes from " + offer.issuer.label + " · " + offer.hash.take(12))
        Button(onClick = { scope.launch { action("receive") {
            val bytes = coordinator.receiveMeshBlob(offer)
            received?.fill(0); received = bytes; incomingCode = ""; preview = null
        } } }, enabled = ready && "receive" !in pending && offer.issuer in view?.peers.orEmpty()) { Text("Receive verified file") }
    }
    received?.let { bytes ->
        Text("Received and verified " + bytes.size + " bytes.")
        OutlinedButton(onClick = { runCatching { exporter.launch("Bluefin-shared-file.bin") }
            .onFailure { problem = "The system file saver is unavailable on this device." } }, enabled = "save" !in pending) { Text("Save received file") }
        TextButton(onClick = { received?.fill(0); received = null }) { Text("Discard received file") }
    }
}
