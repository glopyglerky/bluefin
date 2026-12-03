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
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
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
    val documentUri: String? = null,
    val account: Account? = null
) {
    // A selected result may retain its decoded draft across configuration only.
    // Actual navigation revokes this once; another presentation cannot re-enable it.
    internal var acceptsDecodedDraft = true
}

internal enum class MeshPickerRoute { ACCOUNT, DEVICE_LINK }
internal class MeshPickerOwner(val route: MeshPickerRoute)
private data class MeshPickerRequest(
    val owner: MeshPickerOwner,
    val draftRevision: Long,
    val account: Account?,
    val captureName: String?
)

/** Activity memory only: no SavedStateHandle, disk, journal, browser URL or seed. */
internal class MeshIntentInbox : ViewModel() {
    internal val operations = Mutex()
    private var links by mutableStateOf<List<MeshIncomingLink>>(emptyList())
    private var sequence = 0L
    private var presentation = 0L
    private var submittedDraftRevision: Long? = null
    var connectRequestRevision by mutableStateOf<Long?>(null)
        private set
    private var imageCleaner: ((MeshImageSelection) -> Unit)? = null
    private var pickerOwner: MeshPickerOwner? = null
    private var pickerRequest by mutableStateOf<MeshPickerRequest?>(null)
    // Only this exact in-memory request may survive a configuration handoff.
    private var pickerHandoff: MeshPickerRequest? = null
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
        connectRequestRevision = null
        draft = draft.copy(revision = draft.revision + 1, code = value)
        return true
    }
    fun editAccountName(value: String): Boolean {
        if (!meshTextFits(value)) return false
        connectRequestRevision = null
        draft = draft.copy(revision = draft.revision + 1, accountName = value)
        return true
    }
    fun clearDraft(expected: Long? = null): Boolean {
        if (expected != null && draft.revision != expected) return false
        connectRequestRevision = null
        draft = MeshDraft(revision = draft.revision + 1)
        return true
    }
    fun requestConnect(revision: Long): Boolean {
        if (draft.revision != revision || draft.code.isBlank()) return false
        connectRequestRevision = revision
        return true
    }
    fun consumeConnectRequest(revision: Long): MeshDraft? {
        if (connectRequestRevision != revision) return null
        connectRequestRevision = null
        return draft.takeIf { it.revision == revision && it.code.isNotBlank() }
    }
    fun cancelConnectRequest() { connectRequestRevision = null }
    fun submitted(revision: Long) {
        submittedDraftRevision = revision
        if (connectRequestRevision == revision) connectRequestRevision = null
    }
    fun observe(view: MeshView) {
        val submitted = submittedDraftRevision ?: return
        if (view.pending || view.phase == "connected") {
            clearDraft(submitted)
            submittedDraftRevision = null
        } else if (meshCanBegin(view)) {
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

    fun attachImagePicker(route: MeshPickerRoute): MeshPickerOwner {
        val next = MeshPickerOwner(route)
        val previous = pickerRequest
        val transferred = previous?.takeIf {
            it === pickerHandoff && it.owner.route == route && it.draftRevision == draft.revision
        }
        if (previous != null && transferred == null) retirePickerCapture(previous)
        pickerOwner = next
        pickerRequest = transferred?.copy(owner = next)
        pickerHandoff = null
        return next
    }
    fun releaseImagePicker(owner: MeshPickerOwner, changingConfigurations: Boolean) {
        if (pickerOwner !== owner) return
        val pending = pickerRequest?.takeIf { it.owner === owner }
        pickerHandoff = pending?.takeIf { changingConfigurations && it.draftRevision == draft.revision }
        if (pickerHandoff == null) {
            pending?.let(::retirePickerCapture)
            pickerRequest = null
        }
        pickerOwner = null
    }
    fun imagePickerPending(owner: MeshPickerOwner): Boolean =
        pickerOwner === owner && pickerRequest?.owner === owner
    fun pickerCaptureName(owner: MeshPickerOwner): String? =
        pickerRequest?.takeIf { pickerOwner === owner && it.owner === owner }?.captureName
    fun canLaunchImagePicker(owner: MeshPickerOwner): Boolean =
        pickerOwner === owner && pickerRequest == null && image == null
    fun prepareImagePicker(owner: MeshPickerOwner, account: Account?, captureName: String? = null): Boolean {
        if (!canLaunchImagePicker(owner)) return false
        pickerRequest = MeshPickerRequest(owner, draft.revision, account, captureName)
        return true
    }
    fun cancelImagePicker(owner: MeshPickerOwner, captureName: String? = null) {
        val pending = pickerRequest ?: return
        if (pickerOwner !== owner || pending.owner !== owner || pending.captureName != captureName) return
        pickerRequest = null
        pickerHandoff = null
    }
    fun completeImagePicker(owner: MeshPickerOwner, account: Account?,
        captureName: String? = null, documentUri: String? = null): MeshImageSelection? {
        require((captureName == null) != (documentUri == null))
        val pending = pickerRequest ?: return null
        if (pickerOwner !== owner || pending.owner !== owner || pending.captureName != captureName) return null
        pickerRequest = null
        pickerHandoff = null
        if (pending.account != account || pending.draftRevision != draft.revision ||
            documentUri?.let { !meshTextFits(it) } == true) return null
        return selectImage(captureName, documentUri, pending.draftRevision, pending.account)
    }
    private fun retirePickerCapture(request: MeshPickerRequest) {
        request.captureName?.let { name ->
            runCatching { imageCleaner?.invoke(MeshImageSelection(++sequence, request.draftRevision, captureName = name)) }
        }
    }

    fun selectImage(captureName: String? = null, documentUri: String? = null,
        expectedDraftRevision: Long = draft.revision, account: Account? = null): MeshImageSelection? {
        if (draft.revision != expectedDraftRevision) return null
        require((captureName == null) != (documentUri == null))
        require(documentUri == null || meshTextFits(documentUri))
        image?.let { previous ->
            return previous.takeIf { it.captureName == captureName && it.documentUri == documentUri }
        }
        return MeshImageSelection(++sequence, draft.revision, captureName, documentUri, account).also { image = it }
    }
    fun applyImage(selection: MeshImageSelection, code: String): Boolean {
        if (image !== selection || !selection.acceptsDecodedDraft || draft.revision != selection.draftRevision) return false
        return editCode(code)
    }
    fun consumeImage(selection: MeshImageSelection): Boolean {
        if (image !== selection) return false
        image = null
        return true
    }
    fun retainedImageDraft(revision: Long) {
        if (draft.revision == revision && draft.code.isNotBlank())
            notice = "The QR code was read. Tap Connect device to continue."
    }
    suspend fun retireUnownedCapture(name: String, retire: suspend () -> Unit): Boolean =
        withContext(NonCancellable) {
            operations.withLock {
                if (pickerRequest?.captureName == name || image?.captureName == name) false
                else { retire(); true }
            }
        }
    fun cleanImagesWith(cleaner: (MeshImageSelection) -> Unit) { imageCleaner = cleaner }
    fun opened() { openRequested = false }
    fun consume(id: Long) { links = links.filterNot { it.sequence == id } }
    fun clearNotice() { notice = null }
    override fun onCleared() {
        pickerRequest?.let(::retirePickerCapture)
        pickerRequest = null
        pickerHandoff = null
        pickerOwner = null
        image?.let { selected -> runCatching { imageCleaner?.invoke(selected) } }
        image = null
        clearDraft()
        submittedDraftRevision = null
        links = emptyList()
        notice = null
        imageCleaner = null
    }
}

internal fun meshCanBegin(view: MeshView?): Boolean =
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
    val account: Account?
    suspend fun meshView(): MeshView
    suspend fun meshBegin(code: String, accountName: String): MeshView
    suspend fun meshRequestAccess(): MeshView = error("This build does not support device requests.")
    suspend fun meshRequestQr(attemptId: String, dark: Boolean): ByteArray = error("This build does not support device request images.")
    suspend fun meshResume(attemptId: String?): MeshView
    suspend fun meshProceed(attemptId: String): MeshView
    suspend fun meshDiscard(attemptId: String): MeshView
    suspend fun meshCallback(callback: String): MeshView
    suspend fun meshPasskeyOptions(attemptId: String, password: String?): MeshView
    suspend fun meshCredential(attemptId: String, revision: Long, credential: String): MeshView
    suspend fun decodeMeshImage(bytes: ByteArray): String
    suspend fun meshPasskeyQr(attemptId: String, dark: Boolean): ByteArray
}

private class CoreMeshUiPort(private val core: CoreClient) : MeshUiPort {
    override val hasAccount: Boolean get() = core.account != null
    override val account: Account? get() = core.account
    override suspend fun meshView() = core.meshView()
    override suspend fun meshBegin(code: String, accountName: String) = core.meshBegin(code, accountName)
    override suspend fun meshRequestAccess() = core.meshRequestAccess()
    override suspend fun meshRequestQr(attemptId: String, dark: Boolean) = core.meshRequestQr(attemptId, dark)
    override suspend fun meshResume(attemptId: String?) = core.meshResume(attemptId)
    override suspend fun meshProceed(attemptId: String) = core.meshProceed(attemptId)
    override suspend fun meshDiscard(attemptId: String) = core.meshDiscard(attemptId)
    override suspend fun meshCallback(callback: String) = core.meshCallback(callback)
    override suspend fun meshPasskeyOptions(attemptId: String, password: String?) = core.meshPasskeyOptions(attemptId, password)
    override suspend fun meshCredential(attemptId: String, revision: Long, credential: String) = core.meshCredential(attemptId, revision, credential)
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
    val isAttached get() = attached
    val imageAccount: Account? get() = core.account
    val acceptsImageResult get() = attached && !core.hasAccount
    private var alreadyConnected = core.hasAccount
    var view by mutableStateOf<MeshView?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    val code: String get() = memory.draft.code
    val accountName: String get() = memory.draft.accountName

    fun detach() {
        if (memory.ownsPresentation(presentation)) memory.cancelConnectRequest()
        visible = false
        view = null
    }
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
    private fun accept(next: MeshView) {
        memory.observe(next)
        if (!attached || next.revision < (view?.revision ?: Long.MIN_VALUE)) return
        view = next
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
    suspend fun requestAccess() = change { core.meshRequestAccess() }

    /** Retry the same saved operation while this presentation still owns it. */
    suspend fun recoverEnrollment(attempt: String, wait: suspend (Long) -> Unit = { delay(it) },
        now: () -> Long = System::currentTimeMillis) {
        val owner = core.account
        val delays = longArrayOf(1_000, 2_000, 4_000, 8_000, 15_000, 30_000)
        var retry = 0
        while (attached && core.account == owner) {
            val current = view ?: return
            if (current.attemptId != attempt ||
                current.phase != "device_approval" && !current.deviceEnrollment) return
            // An already saved enrollment can outlive its return listener.
            if (!current.deviceEnrollment && current.deviceRequest?.expiresAt?.let { it <= now() } == true) return
            wait(delays[retry])
            currentCoroutineContext().ensureActive()
            if (!attached || core.account != owner || view?.attemptId != attempt) return
            if (busy) continue
            resume()
            retry = if (error == null) 0 else minOf(retry + 1, delays.lastIndex)
        }
    }
    suspend fun begin(prompt: MeshPasskeyPrompt? = null) {
        val draft = memory.draft
        if (!meshTextFits(draft.code) || !meshTextFits(draft.accountName) || draft.code.isBlank()) {
            message("Enter a connection code."); return
        }
        change { beginDraft(draft) }
        authenticatePending(prompt)
    }
    // Caller owns memory.operations. Code entry and image import share this exact
    // preflight and one durable Begin; an unknown outcome is recovered, never replaced.
    private suspend fun beginDraft(draft: MeshDraft): MeshView {
        val current = core.meshView()
        check(meshCanBegin(current) && !core.hasAccount) { "Resume or disconnect the saved connection first." }
        check(memory.draft.revision == draft.revision) { "The entered code changed. Use the current connection code." }
        memory.submitted(draft.revision)
        return core.meshBegin(draft.code, draft.accountName)
    }
    /** Consume only the deliberate routed action, never an ordinary view refresh. */
    suspend fun beginRequested(prompt: MeshPasskeyPrompt? = null) {
        val revision = memory.connectRequestRevision ?: return
        var requested = false
        change {
            val draft = memory.consumeConnectRequest(revision) ?: return@change core.meshView()
            requested = true
            beginDraft(draft)
        }
        if (requested) authenticatePending(prompt)
    }

    suspend fun resume(prompt: MeshPasskeyPrompt? = null) {
        val attempt = view?.attemptId
        change { core.meshResume(attempt) }
        authenticatePending(prompt)
    }

    suspend fun verifyAccount(password: String, prompt: MeshPasskeyPrompt) {
        if (!attached || busy || view?.passkey?.kind != "account_verification" || password.isEmpty() ||
            password.toByteArray(Charsets.UTF_8).size > 512) return
        error = null
        authenticatePending(prompt, password)
    }

    private suspend fun authenticatePending(prompt: MeshPasskeyPrompt?, password: String? = null,
        allowPasskeyRecovery: Boolean = true) {
        if (!attached || busy || error != null) return
        val attempt = view?.takeIf { it.phase == "passkey" }?.attemptId ?: return
        // The core requests options through the existing pinned PQ mesh channel.
        // Restoring/recomposing a screen never calls this user-action continuation.
        change { core.meshPasskeyOptions(attempt, password) }
        if (attached && error == null && view?.attemptId == attempt && view?.passkeyReset == true &&
            view?.phase == "passkey" && view?.passkey == null) {
            // Replaying an old Finish may have produced a proven reset. Its new
            // operation is already durable; never carry the old password forward.
            change { core.meshPasskeyOptions(attempt, null) }
        }
        if (prompt == null || !attached || error != null) return
        val prepared = view?.takeIf { it.phase == "passkey" && it.attemptId == attempt } ?: return
        val options = prepared.passkey ?: return
        if (options.kind == "account_verification") return
        var reset = false
        operations.withLock {
            if (!attached || busy || view?.revision != prepared.revision || core.hasAccount) return@withLock
            busy = true
            try {
                val credential = prompt(options)
                currentCoroutineContext().ensureActive()
                if (!attached || core.hasAccount || view != prepared) return@withLock
                val next = withContext(NonCancellable) {
                    core.meshCredential(attempt, prepared.revision, credential).also(::publishCommittedAccount)
                }
                accept(next)
                reset = next.passkeyReset
            } catch (_: MeshPasskeyCancelled) {
                // The same claim remains ready for an explicit Resume.
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                message(meshErrorMessage(failure.message))
                if (attached) {
                    try { accept(withContext(NonCancellable) { core.meshView().also(::publishCommittedAccount) }) }
                    catch (_: Exception) { /* Keep the exact attempt for recovery. */ }
                }
            } finally {
                if (attached) busy = false
            }
        }
        if (reset && attached && error == null) {
            if (allowPasskeyRecovery) authenticatePending(prompt, allowPasskeyRecovery = false)
            else message("Your account changed again while connecting. Resume the connection to confirm it.")
        }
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
                    error = null
                }
            }
        }
    }

    /** Unknown custody keeps the selected result and capture file available for a later retry. */
    suspend fun importImage(
        selection: MeshImageSelection,
        open: () -> InputStream,
        retire: suspend () -> Unit,
        prompt: MeshPasskeyPrompt? = null
    ): Boolean {
        var began = false
        val handled = operations.withLock {
            if (!attached || memory.image !== selection) return@withLock false
            busy = true
            error = null
            try {
                // Activity-result delivery can precede the screen's initial refresh.
                // Inspect under the same operation lock before reading or retiring its input.
                view = null
                val current = core.meshView()
                accept(current)
                if (!meshCanBegin(current) || core.hasAccount) {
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
                        check(decoded.isNotBlank() && meshTextFits(decoded)) { "Choose an image containing a Bluefin connection QR code." }
                        if (memory.applyImage(selection, decoded)) {
                            // A retired screen can retain the decoded draft but cannot
                            // consume a claim or display a native credential prompt.
                            if (attached) {
                                val next = beginDraft(memory.draft).also(::publishCommittedAccount)
                                accept(next)
                                began = true
                            }
                        } else {
                            message("Your entered code changed. The selected image was not applied.")
                        }
                    } catch (failure: Exception) {
                        if (attached) {
                            view = null
                            error = meshErrorMessage(failure.message)
                            try { accept(core.meshView().also(::publishCommittedAccount)) }
                            catch (_: Exception) { /* Keep unknown custody closed to another Begin. */ }
                        }
                    } finally {
                        bytes?.fill(0)
                    }
                    // Input retirement never acknowledges account/Finish completion.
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
        if (handled && began) authenticatePending(prompt)
        return handled
    }

    suspend fun dismissImage(selection: MeshImageSelection, retire: suspend () -> Unit) = operations.withLock {
        if (memory.image !== selection) return@withLock
        withContext(NonCancellable) {
            try { retire(); memory.consumeImage(selection) }
            catch (failure: Exception) { message(meshErrorMessage(failure.message)) }
        }
    }

    suspend fun requestQr(attempt: String, dark: Boolean): ByteArray = operations.withLock {
        check(attached) { "This connection screen has closed." }
        core.meshRequestQr(attempt, dark)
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
    television: Boolean
) {
    val context = LocalContext.current
    val host = context as? MainActivity
    val scope = rememberCoroutineScope()
    val memory = state.memory
    val pickerOwner = remember(memory) { memory.attachImagePicker(MeshPickerRoute.ACCOUNT) }
    val files = remember(context) { MeshCaptureFiles(context.applicationContext) }
    var automaticTVRequest by remember(state) { mutableStateOf(false) }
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
            memory.retireUnownedCapture(name) {
                withContext(Dispatchers.IO) { runCatching { files.remove(name) } }
            }
        }
    }

    DisposableEffect(memory, pickerOwner, host) {
        onDispose { memory.releaseImagePicker(pickerOwner, host?.isChangingConfigurations == true) }
    }

    DisposableEffect(files, memory) {
        memory.cleanImagesWith { selection -> selection.captureName?.let(files::remove) }
        try { files.removeAbandoned(setOfNotNull(captureName, memory.pickerCaptureName(pickerOwner), memory.image?.captureName)) }
        catch (_: Exception) { state.message("Temporary photo cleanup needs another try before taking a photo.") }
        onDispose {
            if (host?.isChangingConfigurations != true) {
                latestCapture?.takeIf { it != memory.image?.captureName }
                    ?.let { name -> runCatching { files.remove(name) } }
            }
        }
    }

    val import = rememberLauncherForActivityResult(documents) { uri ->
        if (uri == null) memory.cancelImagePicker(pickerOwner)
        else {
            val selected = runCatching {
                require(uri.scheme == "content" && state.acceptsImageResult)
                memory.completeImagePicker(pickerOwner, state.imageAccount, documentUri = uri.toString())
            }.getOrNull()
            if (selected == null) {
                memory.cancelImagePicker(pickerOwner)
                state.message("This image no longer belongs to the current connection. Choose it again when ready.")
            }
        }
    }
    val takePhoto = rememberLauncherForActivityResult(camera) { success ->
        val name = captureName ?: memory.pickerCaptureName(pickerOwner)
        if (name != null) {
            val selected = if (success && state.acceptsImageResult)
                memory.completeImagePicker(pickerOwner, state.imageAccount, captureName = name) else null
            if (selected == null) {
                memory.cancelImagePicker(pickerOwner, name)
                state.message(if (success) "This photo no longer belongs to the current connection. Take it again when ready." else "Photo canceled.")
                retireUnselectedCapture(name)
            }
            captureName = null
        }
    }
    // Consuming an input must not cancel the native continuation that owns it.
    LaunchedEffect(state, memory) {
        snapshotFlow { memory.connectRequestRevision }.filterNotNull().collect {
            state.beginRequested()
        }
    }
    val selectedImage = memory.image
    LaunchedEffect(state, memory) {
        snapshotFlow { memory.image }.filterNotNull().collect { selected ->
            readSelection(selected)
        }
    }

    val view = state.view
    LaunchedEffect(state, television, view?.phase) {
        if (television && !automaticTVRequest && view != null && meshCanBegin(view) &&
            state.code.isBlank() && !state.busy && selectedImage == null) {
            automaticTVRequest = true
            state.requestAccess()
        }
    }
    LaunchedEffect(state, view?.attemptId) {
        view?.attemptId?.let { state.recoverEnrollment(it) }
    }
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
            meshCanBegin(view) -> {
                if (view.message.isNotBlank()) Text(view.message, style = MaterialTheme.typography.bodySmall)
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
                Button(modifier = meshControlModifier(), onClick = { scope.launch { state.begin() } },
                    enabled = !state.busy && selectedImage == null && state.code.isNotBlank()) { Text("Connect") }
                if (state.code.isNotEmpty() || state.accountName.isNotEmpty()) {
                    TextButton(modifier = meshControlModifier(), onClick = state::clearDraft,
                        enabled = !state.busy) { Text("Clear entered code") }
                }
                OutlinedButton(modifier = meshControlModifier(), onClick = cameraClick@{
                    if (captureName != null || !memory.canLaunchImagePicker(pickerOwner)) return@cameraClick
                    try {
                        files.removeAbandoned(emptySet())
                        val capture = files.create()
                        captureName = capture.first
                        check(memory.prepareImagePicker(pickerOwner, state.imageAccount, capture.first))
                        takePhoto.launch(capture.second)
                    } catch (_: Exception) {
                        captureName?.let { name -> runCatching { files.remove(name) } }
                        captureName?.let { memory.cancelImagePicker(pickerOwner, it) }
                        captureName = null
                        state.message("A photo could not be started. Import an image or enter the code.")
                    }
                }, enabled = !state.busy && captureName == null && !memory.imagePickerPending(pickerOwner) && selectedImage == null && canCapture) { Text("Take photo") }
                if (!canCapture) Text("No camera app is available on this device.")
                OutlinedButton(modifier = meshControlModifier(), onClick = imageClick@{
                    if (!memory.prepareImagePicker(pickerOwner, state.imageAccount)) return@imageClick
                    try {
                        import.launch(arrayOf("image/*"))
                    } catch (_: Exception) {
                        memory.cancelImagePicker(pickerOwner)
                        state.message("No image picker is available. Enter the connection code.")
                    }
                }, enabled = !state.busy && captureName == null && !memory.imagePickerPending(pickerOwner) && selectedImage == null && canImport) { Text("Import photo or screenshot") }
                if (!canImport) Text("No image picker is available on this device. Enter the connection code.")
                OutlinedButton(modifier = meshControlModifier(), onClick = { scope.launch { state.requestAccess() } },
                    enabled = !state.busy && selectedImage == null && state.code.isBlank()) { Text("Show this device’s QR code") }
                Text("Bluefin creates and saves this device’s identity key automatically when you connect.")
            }
            else -> {
                Text(if (view.phase == "disconnecting") "Finish disconnecting" else "Continue your connection",
                    style = MaterialTheme.typography.titleLarge)
                Text(view.message)
                if (view.phase == "device_approval" && view.deviceRequest != null && view.attemptId != null) {
                    Text("Scan this request on a Bluefin app already connected to your library, or import it on your NAS.")
                    MeshRequestQr(state, view.attemptId, television)
                    Text("Approve this device there. Bluefin returns the approval here automatically.")
                }
                if (view.phase == "legacy" || view.phase == "passkey") {
                    Text("This older connection can recover an already-sent request. For a new connection, cancel it and use a fresh Bluefin Connect code.")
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
private fun MeshRequestQr(state: MeshConnectionUi, attempt: String, television: Boolean) {
    val dark = isSystemInDarkTheme()
    var bitmap by remember(state, attempt, dark) { mutableStateOf<android.graphics.Bitmap?>(null) }
    var error by remember(state, attempt, dark) { mutableStateOf("") }
    LaunchedEffect(state, attempt, dark) {
        var encoded: ByteArray? = null
        try {
            encoded = state.requestQr(attempt, dark)
            val bytes = checkNotNull(encoded)
            bitmap = withContext(Dispatchers.IO) {
                val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
                check(meshQrBoundsAllowed(bytes.size, bounds.outMimeType, bounds.outWidth, bounds.outHeight))
                checkNotNull(BitmapFactory.decodeByteArray(bytes, 0, bytes.size))
            }
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { error = meshErrorMessage(failure.message) }
        finally { encoded?.fill(0) }
    }
    PasskeyQrImage(bitmap, error, dark, television, title = "Connect this device",
        description = "Scan this Bluefin request to approve this device")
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
