package org.bluefin.android

import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.graphics.BitmapFactory
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.border
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import java.io.InputStream
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

internal const val meshTextLimit = 4096
internal const val meshImageLimit = 8 * 1024 * 1024

/** A UI allocation bound, not an invitation or callback validator. Rust owns that policy. */
internal fun meshTextFits(value: String): Boolean =
    value.length <= meshTextLimit && value.toByteArray(Charsets.UTF_8).size <= meshTextLimit

internal enum class MeshLinkKind { INVITATION, CALLBACK }
internal class MeshIncomingLink(val sequence: Long, val kind: MeshLinkKind, val raw: String)

/** Only route bounded app links. The opaque value goes unchanged to the core. */
internal fun meshLinkKind(raw: String): MeshLinkKind? {
    if (!meshTextFits(raw)) return null
    return when {
        raw.startsWith("bluefin://connect/") -> MeshLinkKind.INVITATION
        raw.startsWith("bluefin://mesh-passkey/") -> MeshLinkKind.CALLBACK
        else -> null
    }
}

internal data class MeshDraft(val revision: Long = 0, val code: String = "", val accountName: String = "")

internal class MeshImageSelection(
    val sequence: Long,
    val draftRevision: Long,
    val captureName: String? = null,
    val documentUri: String? = null
)

/** Activity memory only: no SavedStateHandle, disk, journal, browser URL or seed. */
internal class MeshIntentInbox : ViewModel() {
    internal val operations = Mutex()
    private var links by mutableStateOf<List<MeshIncomingLink>>(emptyList())
    private var sequence = 0L
    private var presentation = 0L
    private var submittedDraftRevision: Long? = null
    private var imageCleaner: ((MeshImageSelection) -> Unit)? = null
    val first: MeshIncomingLink? get() = links.firstOrNull()
    var draft by mutableStateOf(MeshDraft())
        private set
    var image by mutableStateOf<MeshImageSelection?>(null)
        private set
    var openRequested by mutableStateOf(false)
        private set
    var notice by mutableStateOf<String?>(null)
        private set

    fun attachPresentation(): Long = ++presentation
    fun ownsPresentation(owner: Long): Boolean = owner == presentation

    fun editCode(value: String): Boolean {
        if (!meshTextFits(value)) return false
        draft = draft.copy(revision = draft.revision + 1, code = value)
        return true
    }
    fun editAccountName(value: String): Boolean {
        if (!meshTextFits(value)) return false
        draft = draft.copy(revision = draft.revision + 1, accountName = value)
        return true
    }
    fun clearDraft(expected: Long? = null): Boolean {
        if (expected != null && draft.revision != expected) return false
        draft = MeshDraft(revision = draft.revision + 1)
        return true
    }
    fun submitted(revision: Long) { submittedDraftRevision = revision }
    fun observe(view: MeshView) {
        val submitted = submittedDraftRevision ?: return
        if (view.pending || view.phase == "connected") {
            clearDraft(submitted)
            submittedDraftRevision = null
        } else if (meshAllowsHttps(view)) {
            // A known preflight refusal did not consume the unsubmitted draft.
            submittedDraftRevision = null
        }
    }

    fun offer(raw: String): Boolean {
        val kind = meshLinkKind(raw) ?: return false
        openRequested = true
        if (links.any { it.raw == raw }) return true
        if (links.size >= 4) {
            notice = "Finish the current connection screen, then open the new link again."
            return false
        }
        links = links + MeshIncomingLink(++sequence, kind, raw)
        return true
    }

    fun selectImage(captureName: String? = null, documentUri: String? = null): MeshImageSelection? {
        require((captureName == null) != (documentUri == null))
        require(documentUri == null || meshTextFits(documentUri))
        image?.let { previous ->
            return previous.takeIf { it.captureName == captureName && it.documentUri == documentUri }
        }
        return MeshImageSelection(++sequence, draft.revision, captureName, documentUri).also { image = it }
    }
    fun applyImage(selection: MeshImageSelection, code: String): Boolean {
        if (image !== selection || draft.revision != selection.draftRevision) return false
        return editCode(code)
    }
    fun consumeImage(selection: MeshImageSelection): Boolean {
        if (image !== selection) return false
        image = null
        return true
    }
    fun cleanImagesWith(cleaner: (MeshImageSelection) -> Unit) { imageCleaner = cleaner }
    fun opened() { openRequested = false }
    fun consume(id: Long) { links = links.filterNot { it.sequence == id } }
    fun clearNotice() { notice = null }
    override fun onCleared() {
        image?.let { selected -> runCatching { imageCleaner?.invoke(selected) } }
        image = null
        clearDraft()
        submittedDraftRevision = null
        links = emptyList()
        notice = null
        imageCleaner = null
    }
}

internal fun meshAllowsHttps(view: MeshView?): Boolean =
    view != null && view.phase == "empty" && !view.pending

/** Native validation errors are local constants; bound their presentation and omit controls. */
internal fun meshErrorMessage(message: String?): String =
    message?.take(512)?.filterNot(Char::isISOControl)?.takeIf(String::isNotBlank)
        ?: "The connection could not finish. Resume to recover any saved attempt."

/** Read at most the limit plus one sentinel byte, close on every exit, and reject overflow. */
internal fun readMeshImage(input: InputStream): ByteArray = input.use { stream ->
    val bytes = ByteArray(meshImageLimit + 1)
    try {
        var size = 0
        while (size < bytes.size) {
            val count = stream.read(bytes, size, bytes.size - size)
            if (count < 0) break
            if (count == 0) {
                val single = stream.read()
                if (single < 0) break
                bytes[size++] = single.toByte()
            } else size += count
        }
        require(size in 1..meshImageLimit) { "Choose a nonempty image no larger than 8 MiB." }
        bytes.copyOf(size)
    } finally {
        bytes.fill(0)
    }
}

/** The UI seam preserves the core's exact arguments; it grants no authority itself. */
internal interface MeshUiPort {
    val hasAccount: Boolean
    suspend fun meshView(): MeshView
    suspend fun meshBegin(code: String, accountName: String): MeshView
    suspend fun meshResume(attemptId: String?): MeshView
    suspend fun meshProceed(attemptId: String): MeshView
    suspend fun meshDiscard(attemptId: String): MeshView
    suspend fun meshCallback(callback: String): MeshView
    suspend fun decodeMeshImage(bytes: ByteArray): String
    suspend fun meshPasskeyQr(attemptId: String, dark: Boolean): ByteArray
}

private class CoreMeshUiPort(private val core: CoreClient) : MeshUiPort {
    override val hasAccount: Boolean get() = core.account != null
    override suspend fun meshView() = core.meshView()
    override suspend fun meshBegin(code: String, accountName: String) = core.meshBegin(code, accountName)
    override suspend fun meshResume(attemptId: String?) = core.meshResume(attemptId)
    override suspend fun meshProceed(attemptId: String) = core.meshProceed(attemptId)
    override suspend fun meshDiscard(attemptId: String) = core.meshDiscard(attemptId)
    override suspend fun meshCallback(callback: String) = core.meshCallback(callback)
    override suspend fun decodeMeshImage(bytes: ByteArray) = core.decodeMeshImage(bytes)
    override suspend fun meshPasskeyQr(attemptId: String, dark: Boolean) = core.meshPasskeyQr(attemptId, dark)
}

/** Bound PNG allocation without changing the approved renderer's image or geometry. */
internal fun meshQrBoundsAllowed(bytes: Int, mime: String?, width: Int, height: Int): Boolean =
    bytes in 1..1024 * 1024 && mime == "image/png" && width in 1..4096 && height in 1..4096 &&
        width.toLong() * height <= 8L * 1024 * 1024

/** Presentation state. The core owns every durable transition and all authorization. */
internal class MeshConnectionUi(
    private val core: MeshUiPort,
    val memory: MeshIntentInbox,
    private val connected: (Boolean) -> Unit
) {
    constructor(core: CoreClient, memory: MeshIntentInbox, connected: (Boolean) -> Unit) :
        this(CoreMeshUiPort(core), memory, connected)

    private val operations = memory.operations
    private val presentation = memory.attachPresentation()
    private var visible = true
    private val attached get() = visible && memory.ownsPresentation(presentation)
    private var alreadyConnected = core.hasAccount
    var view by mutableStateOf<MeshView?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    val code: String get() = memory.draft.code
    val accountName: String get() = memory.draft.accountName
    var showHttps by mutableStateOf(false)
        private set

    fun detach() { visible = false; view = null }
    fun message(value: String) { if (attached) error = value }
    fun editCode(value: String) {
        if (!attached) return
        if (memory.editCode(value)) error = null
        else message("The connection code is too long.")
    }
    fun editAccountName(value: String) {
        if (!attached) return
        if (memory.editAccountName(value)) error = null
        else message("The account name is too long.")
    }
    fun clearDraft() {
        if (attached && !busy) { memory.clearDraft(); error = null }
    }
    fun chooseHttps(value: Boolean) {
        if (!busy && meshAllowsHttps(view) && memory.image == null) showHttps = value
    }

    private fun accept(next: MeshView) {
        memory.observe(next)
        if (!attached || next.revision < (view?.revision ?: Long.MIN_VALUE)) return
        view = next
        if (!meshAllowsHttps(next)) showHttps = false
    }

    private fun publishCommittedAccount(next: MeshView) {
        memory.observe(next)
        if (next.phase == "connected" && core.hasAccount && !alreadyConnected) {
            alreadyConnected = true
            // Refresh the model even after dismissal, but never navigate from a retired screen.
            connected(attached)
        }
    }

    private suspend fun change(action: suspend () -> MeshView) = operations.withLock {
        if (!attached) return@withLock
        busy = true
        error = null
        try {
            val next = withContext(NonCancellable) {
                // Publish committed adoption before cancellation can hide the result.
                action().also(::publishCommittedAccount)
            }
            accept(next)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            if (attached) {
                view = null
                showHttps = false
                error = meshErrorMessage(failure.message)
                try {
                    val current = withContext(NonCancellable) { core.meshView().also(::publishCommittedAccount) }
                    accept(current)
                } catch (cancelled: CancellationException) { throw cancelled }
                catch (_: Exception) { /* Unknown state stays closed to new connections. */ }
            }
        } finally {
            if (attached) busy = false
        }
    }

    suspend fun refresh() = change { core.meshView() }
    suspend fun begin() {
        val draft = memory.draft
        if (!meshTextFits(draft.code) || !meshTextFits(draft.accountName) || draft.code.isBlank()) {
            message("Enter a connection code."); return
        }
        change {
            val current = core.meshView()
            check(meshAllowsHttps(current) && !core.hasAccount) { "Resume or disconnect the saved connection first." }
            memory.submitted(draft.revision)
            core.meshBegin(draft.code, draft.accountName)
        }
    }
    suspend fun resume() {
        val attempt = view?.attemptId
        change { core.meshResume(attempt) }
    }
    suspend fun proceed(attempt: String) = change { core.meshProceed(attempt) }
    suspend fun discard(attempt: String) = change { core.meshDiscard(attempt) }

    suspend fun receive(link: MeshIncomingLink) {
        when (link.kind) {
            MeshLinkKind.CALLBACK -> change { core.meshCallback(link.raw) }
            MeshLinkKind.INVITATION -> operations.withLock {
                if (!attached) return@withLock
                if (core.hasAccount || view?.pending == true) {
                    message("Finish the current connection or sign out before using a new invitation.")
                } else if (code.isNotBlank() && code != link.raw) {
                    message("A connection code is already entered. Clear it before opening another invitation.")
                } else {
                    memory.editCode(link.raw)
                    showHttps = false
                    error = null
                }
            }
        }
    }

    /** Unknown custody keeps the selected result and capture file available for a later retry. */
    suspend fun importImage(
        selection: MeshImageSelection,
        open: () -> InputStream,
        retire: suspend () -> Unit
    ): Boolean = operations.withLock {
        if (!attached || memory.image !== selection) return@withLock false
        busy = true
        error = null
        try {
            // Activity-result delivery can precede the screen's initial refresh.
            // Inspect under the same operation lock before reading or retiring its input.
            view = null
            showHttps = false
            val current = core.meshView()
            accept(current)
            if (!meshAllowsHttps(current) || core.hasAccount) {
                message("Finish the saved connection before importing another invitation.")
                withContext(NonCancellable) {
                    retire()
                    memory.consumeImage(selection)
                }
                return@withLock true
            }
            withContext(NonCancellable) {
                var bytes: ByteArray? = null
                try {
                    bytes = withContext(Dispatchers.IO) { readMeshImage(open()) }
                    val decoded = core.decodeMeshImage(checkNotNull(bytes))
                    check(meshTextFits(decoded))
                    if (memory.applyImage(selection, decoded)) {
                        if (attached) showHttps = false
                    } else {
                        message("Your entered code changed. The selected image was not applied.")
                    }
                } catch (failure: Exception) {
                    message(meshErrorMessage(failure.message))
                } finally {
                    bytes?.fill(0)
                }
                // The result has now been handled against known custody. A rotation
                // cannot retire it between decoding and retaining the code in memory.
                retire()
                memory.consumeImage(selection)
            }
            true
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            message(meshErrorMessage(failure.message))
            false
        } finally {
            if (attached) busy = false
        }
    }

    suspend fun dismissImage(selection: MeshImageSelection, retire: suspend () -> Unit) = operations.withLock {
        if (memory.image !== selection) return@withLock
        withContext(NonCancellable) {
            try { retire(); memory.consumeImage(selection) }
            catch (failure: Exception) { message(meshErrorMessage(failure.message)) }
        }
    }

    suspend fun passkeyQr(attempt: String, dark: Boolean): ByteArray = operations.withLock {
        check(attached) { "This connection screen has closed." }
        // Core rechecks current attempt, phase, expiry and exact browser continuation.
        core.meshPasskeyQr(attempt, dark)
    }
}

@Composable
internal fun rememberMeshConnection(
    core: CoreClient,
    inbox: MeshIntentInbox?,
    connected: (Boolean) -> Unit
): MeshConnectionUi {
    val latestConnected by rememberUpdatedState(connected)
    val memory = inbox ?: remember { MeshIntentInbox() }
    val state = remember(core, memory) { MeshConnectionUi(core, memory) { visible -> latestConnected(visible) } }
    DisposableEffect(state) { onDispose { state.detach() } }
    LaunchedEffect(state) { state.refresh() }
    LaunchedEffect(state, inbox) {
        if (inbox != null) snapshotFlow { inbox.first }.filterNotNull().collect { link ->
            state.receive(link)
            inbox.consume(link.sequence)
        }
    }
    return state
}

private class MeshTakePicture : ActivityResultContracts.TakePicture() {
    override fun createIntent(context: Context, input: Uri): Intent =
        super.createIntent(context, input).apply {
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
            clipData = ClipData.newRawUri("Connection photo", input)
        }
}

@Composable
internal fun MeshConnect(
    state: MeshConnectionUi,
    television: Boolean,
    https: @Composable () -> Unit
) {
    val context = LocalContext.current
    val host = context as? MainActivity
    val scope = rememberCoroutineScope()
    val memory = state.memory
    val files = remember(context) { MeshCaptureFiles(context.applicationContext) }
    // Only an opaque in-flight filename survives process recreation. Returned inputs
    // and all invitation/account drafts live in the memory ViewModel.
    var captureName by rememberSaveable { mutableStateOf<String?>(null) }
    val latestCapture by rememberUpdatedState(captureName)
    var confirmDiscard by remember { mutableStateOf<String?>(null) }
    val camera = remember { MeshTakePicture() }
    val documents = remember { ActivityResultContracts.OpenDocument() }
    val canCapture = remember(context) {
        Intent(android.provider.MediaStore.ACTION_IMAGE_CAPTURE).resolveActivity(context.packageManager) != null
    }
    val canImport = remember(context) {
        documents.createIntent(context, arrayOf("image/*")).resolveActivity(context.packageManager) != null
    }

    fun openSelection(selection: MeshImageSelection): InputStream {
        selection.captureName?.let { return files.open(it) }
        val uri = Uri.parse(checkNotNull(selection.documentUri))
        require(uri.scheme == "content") { "Choose an image from the system picker." }
        return checkNotNull(context.applicationContext.contentResolver.openInputStream(uri))
    }
    suspend fun retireSelection(selection: MeshImageSelection) {
        withContext(Dispatchers.IO) { selection.captureName?.let(files::remove) }
    }
    suspend fun readSelection(selection: MeshImageSelection) {
        state.importImage(selection, { openSelection(selection) }, { retireSelection(selection) })
    }
    fun retireUnselectedCapture(name: String) {
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            withContext(NonCancellable + Dispatchers.IO) { runCatching { files.remove(name) } }
        }
    }

    DisposableEffect(files, memory) {
        memory.cleanImagesWith { selection -> selection.captureName?.let(files::remove) }
        try { files.removeAbandoned(setOfNotNull(captureName, memory.image?.captureName)) }
        catch (_: Exception) { state.message("Temporary photo cleanup needs another try before taking a photo.") }
        onDispose {
            if (host?.isChangingConfigurations != true) {
                latestCapture?.takeIf { it != memory.image?.captureName }
                    ?.let { name -> runCatching { files.remove(name) } }
            }
        }
    }

    val import = rememberLauncherForActivityResult(documents) { uri ->
        if (uri != null) {
            val selected = runCatching {
                require(uri.scheme == "content") { "Choose an image from the system picker." }
                memory.selectImage(documentUri = uri.toString())
            }.getOrNull()
            if (selected == null) state.message("Another image is waiting, or this image could not be opened. Finish or discard the selected image, then try again.")
        }
    }
    val takePhoto = rememberLauncherForActivityResult(camera) { success ->
        val name = captureName
        if (name != null) {
            if (success) {
                if (memory.selectImage(captureName = name) == null) {
                    state.message("Another image is waiting. Finish or discard it, then take the photo again.")
                    retireUnselectedCapture(name)
                }
            } else {
                state.message("Photo canceled.")
                retireUnselectedCapture(name)
            }
            // A successful result now belongs to the retained selection, not this screen.
            captureName = null
        }
    }
    val selectedImage = memory.image
    LaunchedEffect(state, selectedImage?.sequence) {
        if (selectedImage != null) readSelection(selectedImage)
    }

    val view = state.view
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        if (state.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        state.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        selectedImage?.let { selected ->
            Text("A selected image is waiting for the connection check.")
            OutlinedButton(modifier = meshControlModifier(), onClick = { scope.launch { readSelection(selected) } },
                enabled = !state.busy) { Text("Retry selected image") }
            TextButton(modifier = meshControlModifier(), onClick = {
                scope.launch { state.dismissImage(selected) { retireSelection(selected) } }
            }, enabled = !state.busy) { Text("Discard selected image") }
        }
        when {
            view == null -> {
                Text("Checking for an unfinished connection…")
                OutlinedButton(modifier = meshControlModifier(), onClick = { scope.launch { state.refresh() } }, enabled = !state.busy) {
                    Text("Retry connection check")
                }
            }
            meshAllowsHttps(view) -> {
                if (state.showHttps) {
                    OutlinedButton(modifier = meshControlModifier(), onClick = { state.chooseHttps(false) }, enabled = !state.busy) {
                        Text("Use a QR code or connection code")
                    }
                    https()
                } else {
                    Text("Connect with a Bluefin invitation", style = MaterialTheme.typography.titleLarge)
                    Text("Take a photo of the server’s QR code, import a photo or screenshot, or enter its connection code.")
                    if (television) {
                        TextEntry(state.code, state::editCode, "Connection code or Bluefin link", true,
                            Modifier.fillMaxWidth(), keyboardType = KeyboardType.Uri)
                    } else {
                        OutlinedTextField(state.code, state::editCode,
                            label = { Text("Connection code or Bluefin link") },
                            modifier = Modifier.fillMaxWidth(), singleLine = true,
                            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii))
                    }
                    TextEntry(state.accountName, state::editAccountName, "Account name for signup invitations", television,
                        Modifier.fillMaxWidth())
                    Button(modifier = meshControlModifier(), onClick = { scope.launch { state.begin() } },
                        enabled = !state.busy && selectedImage == null && state.code.isNotBlank()) { Text("Connect") }
                    if (state.code.isNotEmpty() || state.accountName.isNotEmpty()) {
                        TextButton(modifier = meshControlModifier(), onClick = state::clearDraft,
                            enabled = !state.busy) { Text("Clear entered code and account name") }
                    }
                    OutlinedButton(modifier = meshControlModifier(), onClick = {
                        try {
                            files.removeAbandoned(emptySet())
                            val capture = files.create()
                            captureName = capture.first
                            takePhoto.launch(capture.second)
                        } catch (_: Exception) {
                            captureName?.let { name -> runCatching { files.remove(name) } }
                            captureName = null
                            state.message("A photo could not be started. Import an image or enter the code.")
                        }
                    }, enabled = !state.busy && captureName == null && selectedImage == null && canCapture) { Text("Take photo") }
                    if (!canCapture) Text("No camera app is available on this device.")
                    OutlinedButton(modifier = meshControlModifier(), onClick = {
                        try { import.launch(arrayOf("image/*")) }
                        catch (_: Exception) { state.message("No image picker is available. Enter the connection code.") }
                    }, enabled = !state.busy && captureName == null && selectedImage == null && canImport) { Text("Import photo or screenshot") }
                    if (!canImport) Text("No image picker is available on this device. Enter the connection code.")
                    Text("The invitation is checked before a connection starts. Opening a link or choosing a photo does not sign you in.")
                    TextButton(modifier = meshControlModifier(), onClick = { state.chooseHttps(true) }, enabled = !state.busy && captureName == null && selectedImage == null) {
                        Text("Use a server address")
                    }
                }
            }
            else -> {
                Text(if (view.phase == "disconnecting") "Finish disconnecting" else "Continue your connection",
                    style = MaterialTheme.typography.titleLarge)
                Text(view.message)
                if (view.phase == "passkey") {
                    Text("Complete the passkey step in your browser, then return here.")
                    view.browserUrl?.let { url ->
                        val browser = Intent(Intent.ACTION_VIEW, Uri.parse(url))
                        val available = browser.resolveActivity(context.packageManager) != null
                        Button(modifier = meshControlModifier(), onClick = {
                            // Only the validated URL returned by the core is ever opened.
                            try { context.startActivity(browser) }
                            catch (_: Exception) { state.message("No browser could open the passkey page.") }
                        }, enabled = !state.busy && available) { Text("Open passkey page") }
                        if (television || !available) {
                            Text(if (television)
                                "Scan this QR code with your phone and complete the passkey page. Then choose “I’ve completed passkey” on this TV."
                            else "Scan this QR code with another device and complete the passkey page. Then choose “I’ve completed passkey” here.")
                            view.attemptId?.let { attempt ->
                                MeshPasskeyQr(state, attempt, view.revision, television)
                            }
                        }
                    }
                    view.attemptId?.let { attempt ->
                        Button(modifier = meshControlModifier(), onClick = { scope.launch { state.proceed(attempt) } }, enabled = !state.busy) {
                            Text("I’ve completed passkey")
                        }
                    }
                }
                OutlinedButton(modifier = meshControlModifier(), onClick = { scope.launch { state.resume() } }, enabled = !state.busy) {
                    Text("Resume connection")
                }
                view.attemptId?.takeIf { view.phase != "connected" }?.let { attempt ->
                    TextButton(modifier = meshControlModifier(), onClick = { confirmDiscard = attempt }, enabled = !state.busy) {
                        Text("Cancel connection")
                    }
                }
                Text("You can close this screen and resume later. Your saved connection attempt stays on this device.")
            }
        }
    }
    confirmDiscard?.let { attempt ->
        AlertDialog(onDismissRequest = { confirmDiscard = null },
            title = { Text("Cancel this connection?") },
            text = { Text("If sign-in may already have completed, Bluefin will keep the attempt so you can resume it.") },
            confirmButton = {
                TextButton(modifier = meshControlModifier(), onClick = {
                    confirmDiscard = null
                    scope.launch { state.discard(attempt) }
                }, enabled = !state.busy) { Text("Cancel connection") }
            },
            dismissButton = { TextButton(modifier = meshControlModifier(), onClick = { confirmDiscard = null }) { Text("Keep connection") } })
    }
}

@Composable
private fun MeshPasskeyQr(state: MeshConnectionUi, attempt: String, revision: Long, television: Boolean) {
    val dark = isSystemInDarkTheme()
    var bitmap by remember(state, attempt, revision, dark) { mutableStateOf<android.graphics.Bitmap?>(null) }
    var error by remember(state, attempt, revision, dark) { mutableStateOf("") }
    LaunchedEffect(state, attempt, revision, dark) {
        var encoded: ByteArray? = null
        try {
            encoded = state.passkeyQr(attempt, dark)
            val image = checkNotNull(encoded)
            bitmap = withContext(Dispatchers.IO) {
                check(image.size in 1..1024 * 1024) { "The passkey QR image is too large." }
                val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                BitmapFactory.decodeByteArray(image, 0, image.size, bounds)
                check(meshQrBoundsAllowed(image.size, bounds.outMimeType, bounds.outWidth, bounds.outHeight)) {
                    "The passkey QR image has invalid dimensions."
                }
                checkNotNull(BitmapFactory.decodeByteArray(image, 0, image.size)) { "The passkey QR image could not be read." }
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            error = meshErrorMessage(failure.message)
        } finally {
            encoded?.fill(0)
        }
    }
    // The same image display/enlargement used by the existing approved fin QR.
    // No client QR encoder, crop, color substitution or geometry reconstruction.
    PasskeyQrImage(bitmap, error, dark, television)
}

@Composable
private fun meshControlModifier(): Modifier {
    var focused by remember { mutableStateOf(false) }
    return Modifier.onFocusChanged { focused = it.isFocused }
        .border(if (focused) 3.dp else 0.dp,
            if (focused) MaterialTheme.colorScheme.primary else Color.Transparent,
            RoundedCornerShape(24.dp))
}
