package org.bluefin.android

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.PersistableBundle
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** A presentation owner for the captured server account, independent of deviceLinks. */
@Composable internal fun ConnectedLibraryDevicesScreen(core: CoreClient, television: Boolean, done: () -> Unit) {
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val scope = rememberCoroutineScope()
    val account = remember(core) { core.account }
    val owner = remember(core, account) { ConnectedLibraryOwner(
        current = { account?.meshSessionId != null && account.token.isEmpty() && core.account == account },
        request = { body -> core.callOwned(checkNotNull(account), "connectedLibraryDevice", JSONObject().put("request", body)) }) }
    val currentAccount by core.meshRecoveryOwner.collectAsState()
    var snapshot by remember(owner) { mutableStateOf<ConnectedLibrarySnapshot?>(null) }
    var busy by remember(owner) { mutableStateOf(false) }
    var problem by remember(owner) { mutableStateOf<String?>(null) }
    var editing by remember { mutableStateOf(false) }
    var pickerPending by remember { mutableStateOf(false) }
    var exportBytes by remember { mutableStateOf<ByteArray?>(null) }
    val latestExport by rememberUpdatedState(exportBytes)
    var claim by remember { mutableStateOf("") }
    var codeLifetime by rememberSaveable { mutableStateOf(DeviceLinkCodeLifetime.ThirtyMinutes) }
    var groupName by remember { mutableStateOf("") }
    var groupCode by remember { mutableStateOf("") }
    var groupPeers by remember { mutableStateOf(emptySet<String>()) }
    var note by remember { mutableStateOf("") }
    var selectedHash by remember { mutableStateOf("") }
    var recipient by remember { mutableStateOf("") }
    var incoming by remember { mutableStateOf("") }
    var removing by remember { mutableStateOf<ConnectedLibraryPeer?>(null) }
    suspend fun update(work: suspend () -> Unit) {
        if (busy || !owner.isCurrent) return
        busy = true
        try { work(); if (owner.isCurrent) { snapshot = owner.snapshot; problem = owner.problem } }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { if (owner.isCurrent) problem = failure.message ?: "The connected device operation failed." }
        finally { if (owner.isCurrent) busy = false }
    }
    fun send(action: String, fields: JSONObject = JSONObject()) { scope.launch { update { owner.send(action, fields) } } }
    fun command(action: String, fields: JSONObject = JSONObject()) { scope.launch { update { owner.protocol(action, fields) } } }
    DisposableEffect(owner) { onDispose { owner.retire(); latestExport?.fill(0) } }
    LaunchedEffect(currentAccount) {
        if (currentAccount != account || !owner.isCurrent) { owner.retire(); snapshot = null; done() }
    }
    LaunchedEffect(owner, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            update { owner.send("status") }
            while (owner.isCurrent) {
                delay(2_000)
                if (!editing && !pickerPending && snapshot?.protocols?.received == null) update { owner.send("status") }
            }
        }
    }
    val importer = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        pickerPending = false
        if (uri != null && uri.scheme == "content" && owner.isCurrent) scope.launch {
            update {
                val bytes = withContext(Dispatchers.IO) { readConnectedLibraryInput { checkNotNull(context.contentResolver.openInputStream(uri)) } }
                try { if (owner.isCurrent) owner.importData(bytes, "Selected file") } finally { bytes.fill(0) }
            }
        }
    }
    val imageImporter = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        pickerPending = false
        if (uri != null && uri.scheme == "content" && owner.isCurrent) scope.launch {
            update {
                val bytes = withContext(Dispatchers.IO) { readConnectedLibraryInput(8 * 1024 * 1024) { checkNotNull(context.contentResolver.openInputStream(uri)) } }
                try { val code = core.decodeMeshImage(bytes); if (owner.isCurrent) claim = code }
                finally { bytes.fill(0) }
            }
        }
    }
    val exporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        pickerPending = false
        val selected = exportBytes; exportBytes = null
        if (uri != null && uri.scheme == "content" && selected != null && owner.isCurrent) scope.launch {
            try { update { withContext(Dispatchers.IO) {
                check(owner.isCurrent) { "The connected library changed." }
                checkNotNull(context.contentResolver.openOutputStream(uri)).use { it.write(selected) }
            } } } finally { selected.fill(0) }
        } else selected?.fill(0)
    }
    val focus = Modifier.fillMaxWidth().onFocusChanged { editing = it.hasFocus }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Row(Modifier.fillMaxWidth()) {
            Text("Connected library device", Modifier.weight(1f), style = MaterialTheme.typography.headlineMedium)
            TextButton(onClick = done) { Text("Done") }
        }
        Text("Manage the connected library’s own Bluefin installation through your encrypted account. Administrator access is required.")
        Text("Closing this screen leaves that installation’s mesh services and approved groups running.")
        OutlinedButton(onClick = { send("status") }, enabled = !busy) { Text("Refresh connected device") }
        if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        snapshot?.let { value ->
            HorizontalDivider(); Text("Library device links", style = MaterialTheme.typography.titleLarge)
            Text("Device status: ${value.state}"); value.error?.let { Text(it) }
            if (value.code != null && value.expires != null) {
                ConnectedLibraryQr(core, owner, value.code, television)
                ConnectedLibraryCode(value.code)
                Text("Expires ${DateFormat.getTimeInstance().format(Date(value.expires))}. This code remains active on the library until used, closed or expired.")
                OutlinedButton(onClick = { send("close") }, enabled = !busy) { Text("Close this code") }
            } else if (value.issuing) {
                Text("The library is finishing its issued device link. Refresh to check its receipt.")
                OutlinedButton(onClick = { send("close") }, enabled = !busy) { Text("Close this code") }
            } else {
                val canIssue = !busy && value.pendingPhase == null
                DeviceLinkLifetimePicker(codeLifetime, { codeLifetime = it }, canIssue)
                Button(onClick = { send("issue", JSONObject().put("lifetimeSeconds", codeLifetime.seconds)) },
                    enabled = canIssue) { Text("Create one-use device code") }
            }
            if (value.pendingPhase != null) {
                Text("Saved request: ${value.pendingPhase}. The same request and identity are retained.")
                Button(onClick = { send("resume") }, enabled = !busy) { Text("Resume device link") }
                if (value.canCancelPending) OutlinedButton(onClick = { send("cancelPending") }, enabled = !busy) { Text("Cancel unconfirmed request") }
                if (value.pendingPhase != "acknowledging" && value.expires != null && value.expires <= System.currentTimeMillis())
                    OutlinedButton(onClick = { send("clearExpired") }, enabled = !busy) { Text("Clear expired request") }
            } else {
                TextEntry(claim, { if (it.toByteArray(Charsets.UTF_8).size <= 3072) claim = it }, "Another device’s connection code", television, focus)
                Button(onClick = { send("claim", JSONObject().put("code", claim.trim())) }, enabled = !busy && claim.isNotBlank()) { Text("Link library to this device") }
                OutlinedButton(onClick = {
                    pickerPending = true
                    runCatching { imageImporter.launch(arrayOf("image/png", "image/jpeg")) }.onFailure { pickerPending = false; problem = "Image picker unavailable. Enter the connection code." }
                }, enabled = !busy && !pickerPending) { Text("Import QR image") }
            }
            value.peers.forEach { peer -> Row(Modifier.fillMaxWidth()) {
                Text(peer.label, Modifier.weight(1f)); TextButton(onClick = { removing = peer }, enabled = !busy) { Text("Remove link") }
            } }
            if (value.peers.isEmpty()) Text("No devices linked to this library installation.")
            Text("Pairing identifies a peer. File grants and notification groups require separate permission.")
            val p = value.protocols
            HorizontalDivider(); Text("Library device network", style = MaterialTheme.typography.titleLarge)
            Text(if (p.paused) "Files and notifications are paused." else if (p.running) "The library’s mesh services are running." else if (p.starting) "Starting mesh services…" else "Waiting for an available route. Saved devices and groups are retained.")
            p.routes.forEach { route -> Text("${route.peer.label} · ${route.phase}"); route.error?.let { Text(it, style = MaterialTheme.typography.bodySmall) } }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = { command(if (p.paused) "resume" else "pause") }, enabled = !busy) { Text(if (p.paused) "Resume mesh" else "Pause mesh") }
                OutlinedButton(onClick = { command(if (p.running) "networkChanged" else "refresh") }, enabled = !busy) { Text("Retry library network") }
            }
            Text("Pausing closes file grants and clears temporary data. Saved devices and approved groups remain.")
            if (p.error.isNotEmpty()) Text(p.error, color = MaterialTheme.colorScheme.error)
            Text("Library notification groups", style = MaterialTheme.typography.titleLarge)
            p.groups.forEach { group ->
                Text(group.label, style = MaterialTheme.typography.titleMedium); Text("${group.peers.size} approved devices"); ConnectedLibraryCode(group.code)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton(onClick = { groupName = group.label; groupCode = group.code; groupPeers = group.peers.toSet() }, enabled = !busy) { Text("Edit members") }
                    TextButton(onClick = { command("notify", JSONObject().put("topic", group.topic).put("change", "connections")) }, enabled = !busy) { Text("Send notice") }
                    TextButton(onClick = { command("groupLeave", JSONObject().put("topic", group.topic)) }, enabled = !busy) { Text("Leave") }
                }
            }
            TextEntry(groupName, { if (it.toByteArray(Charsets.UTF_8).size <= 160) groupName = it }, "Group name", television, focus)
            TextEntry(groupCode, { if (it.length <= 69) groupCode = it }, "Group code (empty for a new group)", television, focus)
            value.peers.forEach { peer -> FilterChip(selected = peer.id in groupPeers, onClick = { groupPeers = if (peer.id in groupPeers) groupPeers - peer.id else groupPeers + peer.id }, enabled = !busy, label = { Text(peer.label) }) }
            Button(onClick = {
                val members = groupPeers.filter { id -> value.peers.any { it.id == id } }.sorted()
                val fields = JSONObject().put("label", groupName.trim()).put("peers", JSONArray(members))
                if (groupCode.isNotBlank()) fields.put("code", groupCode.trim())
                command(if (groupCode.isBlank()) "groupCreate" else "groupJoin", fields)
            }, enabled = !busy && groupName.isNotBlank() && groupPeers.isNotEmpty()) { Text(if (groupCode.isBlank()) "Create notification group" else "Join or update group") }
            Text("Only explicitly selected devices enter the scope. Notifications do not grant file access.")
            p.events.takeLast(6).forEach { Text(it, style = MaterialTheme.typography.bodySmall) }
            HorizontalDivider(); Text("Share a library device file", style = MaterialTheme.typography.titleLarge)
            Text("Import up to 32 KiB into temporary storage on the connected library, then grant each recipient separately.")
            TextEntry(note, { if (it.toByteArray(Charsets.UTF_8).size <= connectedDeviceMaximumImport) note = it }, "Note to import", television, focus)
            Button(onClick = { val bytes = note.toByteArray(Charsets.UTF_8); scope.launch { try { update { owner.importData(bytes, "Shared note") } } finally { bytes.fill(0) } } }, enabled = !busy && note.isNotEmpty()) { Text("Import note to library device") }
            OutlinedButton(onClick = {
                pickerPending = true
                runCatching { importer.launch(arrayOf("*/*")) }.onFailure { pickerPending = false; problem = "File picker unavailable. You can import a note." }
            }, enabled = !busy && !pickerPending) { Text("Choose small file to import") }
            p.imports.forEach { item -> FilterChip(selected = selectedHash == item.hash, onClick = { selectedHash = item.hash }, enabled = !busy, label = { Text("${item.label} · ${item.bytes} bytes") }) }
            if (p.imports.isNotEmpty()) {
                Text("Choose the file recipient")
                value.peers.forEach { peer -> FilterChip(selected = recipient == peer.id, onClick = { recipient = peer.id }, enabled = !busy, label = { Text(peer.label) }) }
                Button(onClick = { command("share", JSONObject().put("hash", selectedHash).put("peer", recipient)) }, enabled = !busy && p.imports.any { it.hash == selectedHash } && value.peers.any { it.id == recipient }) { Text("Share file with recipient") }
            }
            p.shares.forEach { grant ->
                Text(grant.label, style = MaterialTheme.typography.titleMedium); Text("${grant.bytes} bytes → Bluefin ${grant.peer.take(12)}")
                Text("Expires ${DateFormat.getTimeInstance().format(Date(grant.expires))}"); ConnectedLibraryCode(grant.code)
                OutlinedButton(onClick = { command("revoke", JSONObject().put("grant", grant.grant)) }, enabled = !busy) { Text("Revoke file grant") }
            }
            Text("Revocation blocks future reads. It cannot recall bytes already received.")
            HorizontalDivider(); Text("Receive on the library device", style = MaterialTheme.typography.titleLarge)
            Text("The linked sender grants access to the library installation. Verified downloads are limited to 4 MiB.")
            TextEntry(incoming, { if (it.length <= 8192) incoming = it }, "File grant from a linked sender", television, focus)
            if (p.receiving) {
                Text("Received ${p.receivedBytes} verified bytes.")
                OutlinedButton(onClick = { command("cancelReceive") }, enabled = !busy) { Text("Cancel file receive") }
            } else Button(onClick = { command("receive", JSONObject().put("code", incoming.trim())) }, enabled = !busy && incoming.isNotBlank()) { Text("Receive file") }
            p.received?.let { received ->
                Text("Verified file · ${received.size} bytes from Bluefin ${received.sender.take(12)}"); Text(received.hash, style = MaterialTheme.typography.bodySmall)
                Text("Automatic refresh is paused while this result is held. Save, clear or explicitly refresh it.")
                OutlinedButton(onClick = {
                    exportBytes?.fill(0); exportBytes = received.bytes(); pickerPending = true
                    runCatching { exporter.launch("bluefin-${received.hash}.bin") }.onFailure { exportBytes?.fill(0); exportBytes = null; pickerPending = false; problem = "File export is unavailable on this device." }
                }, enabled = !busy && !pickerPending) { Text("Save verified file on this device") }
                OutlinedButton(onClick = { command("clearReceived") }, enabled = !busy) { Text("Clear received file") }
            }
        }
        Spacer(Modifier.height(24.dp))
    }
    removing?.let { peer -> AlertDialog(onDismissRequest = { removing = null }, title = { Text("Remove library device link?") },
        text = { Text("${peer.label} loses this library’s file grants and notification membership. Already received copies cannot be recalled.") },
        confirmButton = { TextButton(onClick = { removing = null; send("remove", JSONObject().put("endpoint", peer.endpoint())) }) { Text("Remove link") } },
        dismissButton = { TextButton(onClick = { removing = null }) { Text("Keep device") } }) }
}

@Composable private fun ConnectedLibraryCode(code: String) {
    val context = LocalContext.current
    Text(code, style = MaterialTheme.typography.bodySmall)
    TextButton(onClick = {
        val clip = ClipData.newPlainText("Bluefin device code", code)
        clip.description.extras = PersistableBundle().apply { putBoolean("android.content.extra.IS_SENSITIVE", true) }
        (context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager)?.setPrimaryClip(clip)
    }) { Text("Copy code") }
}

@Composable private fun ConnectedLibraryQr(core: CoreClient, owner: ConnectedLibraryOwner, code: String, television: Boolean) {
    val dark = isSystemInDarkTheme()
    var bitmap by remember(code, dark) { mutableStateOf<Bitmap?>(null) }
    var error by remember(code, dark) { mutableStateOf("") }
    LaunchedEffect(core, owner, code, dark) {
        try {
            val rendered = withContext(Dispatchers.IO) {
                val bytes = NativeDeviceLinkPort(core::deviceLinkRequest).qr(code, dark)
                try {
                    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
                    check(meshQrBoundsAllowed(bytes.size, bounds.outMimeType, bounds.outWidth, bounds.outHeight))
                    checkNotNull(BitmapFactory.decodeByteArray(bytes, 0, bytes.size))
                } finally { bytes.fill(0) }
            }
            if (owner.isCurrent) bitmap = rendered else rendered.recycle()
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Exception) { if (owner.isCurrent) error = "QR image unavailable. Copy the manual connection code." }
    }
    PasskeyQrImage(bitmap, error, dark, television, title = "Connect the library device", description = "One-use device code issued by the connected library")
}
