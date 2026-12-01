package org.bluefin.android

import java.io.InputStream
import kotlin.coroutines.Continuation
import kotlin.coroutines.resume
import kotlin.coroutines.suspendCoroutine
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

/** UI intake policy on the JVM; invitation authority and QR decoding remain in Rust. */
class MeshInputPolicyTest {
    private class TrackedInput(private val content: ByteArray, private val zeroFirst: Boolean = false) : InputStream() {
        var position = 0
        var closed = false
        private var zeroReturned = false
        override fun read(): Int = if (position < content.size) content[position++].toInt() and 255 else -1
        override fun read(bytes: ByteArray, offset: Int, length: Int): Int {
            if (zeroFirst && !zeroReturned) { zeroReturned = true; return 0 }
            if (position == content.size) return -1
            val count = minOf(length, content.size - position)
            content.copyInto(bytes, offset, position, position + count)
            position += count
            return count
        }
        override fun close() { closed = true }
    }

    @Test fun imageLimitReadsOnlyOneOverflowSentinelAndAlwaysCloses() {
        val input = TrackedInput(ByteArray(meshImageLimit + 100) { 7 })
        assertTrue(runCatching { readMeshImage(input) }.isFailure)
        assertEquals(meshImageLimit + 1, input.position)
        assertTrue(input.closed)
    }

    @Test fun exactImageLimitIsAcceptedWithoutChangingBytes() {
        val expected = ByteArray(meshImageLimit) { (it % 251).toByte() }
        val input = TrackedInput(expected)
        assertArrayEquals(expected, readMeshImage(input))
        assertTrue(input.closed)
    }

    @Test fun emptyFailedAndZeroLengthReadsDoNotLeakAnOpenStream() {
        val empty = TrackedInput(byteArrayOf())
        assertTrue(runCatching { readMeshImage(empty) }.isFailure)
        assertTrue(empty.closed)
        val zero = TrackedInput(byteArrayOf(3, 2, 1), zeroFirst = true)
        assertArrayEquals(byteArrayOf(3, 2, 1), readMeshImage(zero))
        assertTrue(zero.closed)
        var closed = false
        val failed = object : InputStream() {
            override fun read(): Int = throw java.io.IOException("Synthetic input failure")
            override fun close() { closed = true }
        }
        assertTrue(runCatching { readMeshImage(failed) }.isFailure)
        assertTrue(closed)
    }

    @Test fun textLimitCountsUtf8BytesAndDoesNotSilentlyTruncate() {
        assertTrue(meshTextFits("a".repeat(meshTextLimit)))
        assertFalse(meshTextFits("a".repeat(meshTextLimit + 1)))
        assertTrue(meshTextFits("é".repeat(meshTextLimit / 2)))
        assertFalse(meshTextFits("é".repeat(meshTextLimit / 2 + 1)))
        assertFalse(meshTextFits("🌊".repeat(meshTextLimit / 4 + 1)))
    }

    @Test fun onlyAppRoutesEnterTheInboxAndRawDataStaysUnchangedForRust() {
        assertNull(meshLinkKind("https://example.invalid/#challenge"))
        assertNull(meshLinkKind("bluefin://connect.evil/MC1.synthetic"))
        assertNull(meshLinkKind("bluefin://mesh-passkey"))
        assertNull(meshLinkKind("bluefin://connect/" + "x".repeat(meshTextLimit)))
        val malformed = "bluefin://mesh-passkey/INVALID?unexpected=1"
        val inbox = MeshIntentInbox()
        assertTrue(inbox.offer(malformed))
        assertEquals(MeshLinkKind.CALLBACK, inbox.first?.kind)
        // Routing is deliberately not authorization; the core must reject this value.
        assertEquals(malformed, inbox.first?.raw)
        val invitation = "bluefin://connect/MC1.synthetic"
        inbox.consume(checkNotNull(inbox.first).sequence)
        assertTrue(inbox.offer(invitation))
        assertEquals(MeshLinkKind.INVITATION, inbox.first?.kind)
        assertEquals(invitation, inbox.first?.raw)
    }

    @Test fun boundedInboxDoesNotReplaceOrConsumeAnotherPendingLink() {
        val inbox = MeshIntentInbox()
        repeat(4) { assertTrue(inbox.offer("bluefin://connect/MC1.synthetic$it")) }
        val first = checkNotNull(inbox.first)
        assertTrue(inbox.offer(first.raw))
        assertFalse(inbox.offer("bluefin://connect/MC1.overflow"))
        assertEquals(first, inbox.first)
        inbox.consume(first.sequence + 100)
        assertEquals(first, inbox.first)
        inbox.consume(first.sequence)
        assertEquals("bluefin://connect/MC1.synthetic1", inbox.first?.raw)
        assertTrue(inbox.offer("bluefin://mesh-passkey/" + "a".repeat(64)))
    }

    @Test fun nativeValidationFeedbackIsUsefulBoundedAndFreeOfControls() {
        assertEquals("A signup invitation needs an account name.",
            meshErrorMessage("A signup invitation needs an account name."))
        assertEquals("expiredtry again", meshErrorMessage("expired\n\ttry again\u0000"))
        assertEquals(512, meshErrorMessage("x".repeat(600)).length)
        assertEquals(meshErrorMessage(null), meshErrorMessage("\n\t"))
    }

    @Test fun newConnectRequiresAnAuthoritativeEmptyViewWithoutAnAttempt() {
        assertFalse(meshCanBegin(null))
        assertTrue(meshCanBegin(MeshView(1, null, "empty", "")))
        assertFalse(meshCanBegin(MeshView(2, "saved", "empty", "")))
        listOf("pairing", "passkey", "signup", "connected", "disconnecting").forEach { phase ->
            assertFalse(meshCanBegin(MeshView(3, "saved", phase, "")))
        }
    }
    @Test fun continueOnAnExpiredPasswordFormShowsTheTerminalMessageWithoutOpeningPasskeys() = runBlocking {
        val port = UiPort()
        port.options = port.options.copy(kind = "account_verification")
        port.current = MeshView(1, "attempt-owned-by-this-device", "passkey", "Confirm your account", passkey = port.options)
        val expired = "This connection code expired. Ask for a new code."
        port.optionsResult = { MeshView(2, null, "empty", expired) }
        val state = MeshConnectionUi(port, MeshIntentInbox()) { error("No account was connected") }
        state.refresh()
        var prompts = 0
        state.verifyAccount("fixture-password") { prompts++; "unused" }
        assertEquals(0, prompts)
        assertEquals(listOf("fixture-password"), port.optionPasswords)
        assertTrue(port.credentials.isEmpty())
        assertEquals(expired, state.view?.message)
        assertEquals("empty", state.view?.phase)
        assertNull(state.view?.passkey)
        assertFalse(state.view?.pending ?: true)
        assertNull(state.error)
    }


    @Test fun aVerifiedCredentialResetAutomaticallyPromptsFromFreshOptionsOnce() = runBlocking {
        val port = UiPort()
        port.options = port.options.copy(kind = "registration")
        port.current = MeshView(1, "attempt-owned-by-this-device", "passkey", "Continue", passkey = port.options)
        var connected = 0
        port.credentialResult = { _, _ ->
            if (port.credentials.size == 1) {
                port.options = port.options.copy(kind = "assertion")
                port.current.copy(revision = 2, passkey = null, passkeyReset = true)
            } else {
                port.hasAccount = true
                MeshView(3, null, "connected", "Connected")
            }
        }
        val state = MeshConnectionUi(port, MeshIntentInbox()) { connected++ }
        state.refresh()
        val prompts = mutableListOf<String>()
        state.resume { prompts += it.kind; "native-credential" }
        assertEquals(listOf("registration", "assertion"), prompts)
        assertEquals(listOf(null, null), port.optionPasswords)
        assertEquals(2, port.credentials.size)
        assertEquals("connected", state.view?.phase)
        assertEquals(1, connected)
        assertNull(state.error)
    }

    @Test fun changedAccountVerificationNeverReusesThePreviouslySubmittedPassword() = runBlocking {
        val port = UiPort()
        port.options = port.options.copy(kind = "account_verification")
        port.current = MeshView(1, "attempt-owned-by-this-device", "passkey", "Confirm account", passkey = port.options)
        port.optionsResult = { password ->
            port.current.copy(passkey = port.options.copy(kind = if (password == null) "account_verification" else "registration"),
                passkeyReset = false)
        }
        port.credentialResult = { _, _ ->
            if (port.credentials.size == 1) port.current.copy(revision = 2, passkey = null, passkeyReset = true)
            else { port.hasAccount = true; MeshView(3, null, "connected", "Connected") }
        }
        val state = MeshConnectionUi(port, MeshIntentInbox()) {}
        state.refresh()
        var prompts = 0
        state.verifyAccount("previous-password") { prompts++; "native-credential" }
        assertEquals(1, prompts)
        assertEquals(listOf("previous-password", null), port.optionPasswords)
        assertEquals("account_verification", state.view?.passkey?.kind)
        state.verifyAccount("new-password") { prompts++; "new-native-credential" }
        assertEquals(2, prompts)
        assertEquals(listOf("previous-password", null, "new-password"), port.optionPasswords)
        assertEquals("connected", state.view?.phase)
    }

    @Test fun repeatedVerifiedRejectionRequiresExplicitResumeAfterOneAutomaticRetry() = runBlocking {
        val port = UiPort()
        port.current = MeshView(1, "attempt-owned-by-this-device", "passkey", "Continue", passkey = port.options)
        port.credentialResult = { _, _ ->
            port.current.copy(revision = port.current.revision + 1, passkey = null, passkeyReset = true)
        }
        val state = MeshConnectionUi(port, MeshIntentInbox()) {}
        state.refresh()
        var prompts = 0
        state.resume { prompts++; "native-credential" }
        assertEquals(2, prompts)
        assertEquals(2, port.credentials.size)
        assertTrue(state.error?.contains("changed again") == true)
        assertFalse(port.hasAccount)
    }

    @Test fun aDismissedResetCannotStartAnotherOptionsRequestOrNativePrompt() = runBlocking {
        val port = UiPort()
        port.current = MeshView(1, "attempt-owned-by-this-device", "passkey", "Continue", passkey = port.options)
        lateinit var state: MeshConnectionUi
        port.credentialResult = { _, _ ->
            state.detach()
            port.current.copy(revision = 2, passkey = null, passkeyReset = true)
        }
        state = MeshConnectionUi(port, MeshIntentInbox()) { error("Retired screen cannot navigate") }
        state.refresh()
        var prompts = 0
        state.resume { prompts++; "native-credential" }
        assertEquals(1, prompts)
        assertEquals(1, port.optionPasswords.size)
        assertNull(state.view)
    }

    @Test fun optionsReplayOfARejectedFinishLoadsFreshOptionsBeforeThePrompt() = runBlocking {
        val port = UiPort()
        port.current = MeshView(1, "attempt-owned-by-this-device", "passkey", "Retry saved Finish", needsFinishRetry = true)
        port.optionsResult = {
            if (port.optionPasswords.size == 1)
                port.current.copy(revision = 2, passkey = null, needsFinishRetry = false, passkeyReset = true)
            else port.current.copy(revision = 3, passkey = port.options, passkeyReset = false)
        }
        val state = MeshConnectionUi(port, MeshIntentInbox()) {}
        state.refresh()
        var prompts = 0
        state.resume { prompts++; "native-credential" }
        assertEquals(2, port.optionPasswords.size)
        assertEquals(1, prompts)
        assertEquals(1, port.credentials.size)
    }

    @Test fun correctedPasswordCanContinueAfterAnInlineVerificationError() = runBlocking {
        val port = UiPort()
        port.options = port.options.copy(kind = "account_verification")
        port.current = MeshView(1, "attempt-owned-by-this-device", "passkey", "Confirm account", passkey = port.options)
        port.optionsResult = { password ->
            check(password == "corrected-password") { "Check your account password." }
            port.current.copy(passkey = port.options.copy(kind = "registration"), passkeyReset = false)
        }
        val state = MeshConnectionUi(port, MeshIntentInbox()) {}
        state.refresh()
        var prompts = 0
        state.verifyAccount("old-password") { prompts++; "unused" }
        assertNotNull(state.error)
        assertEquals(0, prompts)
        state.verifyAccount("corrected-password") { prompts++; "native-credential" }
        assertNull(state.error)
        assertEquals(1, prompts)
        assertEquals(listOf("old-password", "corrected-password"), port.optionPasswords)
    }

    @Test fun resumedClaimExpiryShowsNewInvitationGuidanceWithoutOpeningPasskeys() = runBlocking {
        val port = UiPort()
        port.current = MeshView(1, "attempt-owned-by-this-device", "passkey", "Retry saved Finish", needsFinishRetry = true)
        val state = MeshConnectionUi(port, MeshIntentInbox()) { error("Expired claim cannot connect") }
        state.refresh()
        val expiry = "This connection code expired. Ask for a new code."
        port.current = MeshView(2, null, "empty", expiry)
        var prompts = 0
        state.resume { prompts++; "unused" }
        assertEquals(0, prompts)
        assertTrue(port.optionPasswords.isEmpty())
        assertTrue(port.credentials.isEmpty())
        assertEquals("empty", state.view?.phase)
        assertEquals(expiry, state.view?.message)
        assertFalse(state.view?.pending ?: true)
        assertFalse(state.view?.passkeyReset ?: true)
        assertNull(state.error)
    }

    private class UiPort : MeshUiPort {
        var current = MeshView(0, null, "empty", "")
        override var hasAccount = false
        override var account: Account? = null
        var inspect: suspend () -> MeshView = { current }
        var create: suspend (String, String) -> MeshView = { _, _ ->
            MeshView(1, "attempt-owned-by-this-device", "pairing", "Continue").also { current = it }
        }
        var begun: Pair<String, String>? = null
        var beginCount = 0
        var decode: suspend (ByteArray) -> String = { "MC1.decoded-by-native" }
        var decodeCount = 0
        val proceeded = mutableListOf<String>()
        var options = MeshPasskeyOptions("assertion", "accounts.example", "https://accounts.example", "{}")
        val optionPasswords = mutableListOf<String?>()
        val credentials = mutableListOf<Pair<String, String>>()
        val credentialRevisions = mutableListOf<Long>()
        var verifyPassword = false
        var optionsResult: ((String?) -> MeshView)? = null
        var credentialResult: ((String, String) -> MeshView)? = null
        val qrRequests = mutableListOf<Pair<String, Boolean>>()
        val qrBytes = byteArrayOf(0x89.toByte(), 0x50, 0x4e, 0x47)
        var qrAllowed = true
        override suspend fun meshView() = inspect()
        override suspend fun meshBegin(code: String, accountName: String): MeshView {
            beginCount++
            begun = code to accountName
            return create(code, accountName)
        }
        override suspend fun meshResume(attemptId: String?) = current
        override suspend fun meshProceed(attemptId: String): MeshView {
            proceeded += attemptId
            return current
        }
        override suspend fun meshDiscard(attemptId: String) = current
        override suspend fun meshCallback(callback: String) = current
        override suspend fun meshPasskeyOptions(attemptId: String, password: String?): MeshView {
            check(current.attemptId == attemptId)
            optionPasswords += password
            optionsResult?.let { return it(password).also { next -> current = next } }
            if (verifyPassword && password == "account-password") options = options.copy(kind = "registration")
            return current.copy(passkey = options, passkeyReset = false).also { current = it }
        }
        override suspend fun meshCredential(attemptId: String, revision: Long, credential: String): MeshView {
            credentialRevisions += revision
            credentials += attemptId to credential
            return credentialResult?.invoke(attemptId, credential)?.also { current = it } ?: current
        }
        override suspend fun decodeMeshImage(bytes: ByteArray): String {
            decodeCount++
            return decode(bytes)
        }
        override suspend fun meshPasskeyQr(attemptId: String, dark: Boolean): ByteArray {
            qrRequests += attemptId to dark
            check(qrAllowed) { "This passkey continuation has expired." }
            return qrBytes
        }
    }

    @Test fun connectOpensNativePasskeyOnceAndExplicitResumeReusesTheSameAttempt() = runBlocking {
        val memory = MeshIntentInbox()
        val core = UiPort()
        core.create = { _, _ ->
            MeshView(1, "same-device-attempt", "passkey", "Confirm account").also { core.current = it }
        }
        val state = MeshConnectionUi(core, memory) {}
        val opened = mutableListOf<String>()
        state.editCode("MC1.invitation")
        state.begin { opened += it.kind; throw MeshPasskeyCancelled() }
        assertEquals(listOf("assertion"), opened)
        assertEquals("MC1.invitation" to "", core.begun)
        assertEquals("same-device-attempt", state.view?.attemptId)
        // Native sheet cancellation and UI refresh retain custody without reopening.
        state.refresh()
        state.refresh()
        assertEquals(listOf("assertion"), opened)
        state.resume { opened += it.kind; throw MeshPasskeyCancelled() }
        assertEquals(listOf("assertion", "assertion"), opened)
        assertEquals("same-device-attempt", state.view?.attemptId)
        assertTrue(core.proceeded.isEmpty())
    }

    @Test fun detachedOrRefusedConnectNeverOpensAuthentication() = runBlocking {
        val memory = MeshIntentInbox()
        val core = UiPort()
        val state = MeshConnectionUi(core, memory) {}
        state.editCode("MC1.invitation")
        var opened = 0
        core.create = { _, _ -> error("Invitation expired") }
        state.begin { opened++; "{}" }
        assertEquals(0, opened)
        assertEquals("Invitation expired", state.error)
        val finished = CompletableDeferred<MeshView>()
        core.create = { _, _ -> finished.await().also { core.current = it } }
        val work = async(start = CoroutineStart.UNDISPATCHED) { state.begin { opened++; "{}" } }
        state.detach()
        finished.complete(MeshView(1, "saved-attempt", "passkey", "Confirm",
            "https://accounts.example/Bluefin/Accounts/Mesh/Passkey#saved"))
        work.await()
        assertEquals(0, opened)
        assertEquals("saved-attempt", core.current.attemptId)
    }

    @Test fun passwordVerificationAndNativeCredentialStayWithinTheSameConnectAttempt() = runBlocking {
        val core = UiPort().apply {
            options = options.copy(kind = "account_verification", username = "Current account")
            verifyPassword = true
            create = { _, _ -> MeshView(1, "same-attempt", "passkey", "Confirm").also { current = it } }
        }
        val state = MeshConnectionUi(core, MeshIntentInbox()) {}
        var prompts = 0
        val native: MeshPasskeyPrompt = { options ->
            prompts++
            assertEquals("registration", options.kind)
            """{"type":"public-key","id":"native-credential"}"""
        }
        state.editCode("MC1.native")
        state.begin(native)
        assertEquals(0, prompts)
        assertEquals("account_verification", state.view?.passkey?.kind)
        state.verifyAccount("account-password", native)
        assertEquals(1, prompts)
        assertEquals(listOf(null, "account-password"), core.optionPasswords)
        assertEquals("same-attempt", core.credentials.single().first)
        assertNull(state.view?.browserUrl)
    }

    @Test fun nativeCredentialFromADismissedScreenCannotFinishAnotherConnection() = runBlocking {
        val core = UiPort().apply {
            create = { _, _ -> MeshView(1, "same-attempt", "passkey", "Confirm").also { current = it } }
        }
        val state = MeshConnectionUi(core, MeshIntentInbox()) {}
        val credential = CompletableDeferred<String>()
        state.editCode("MC1.native")
        val work = async(start = CoroutineStart.UNDISPATCHED) { state.begin { credential.await() } }
        state.detach()
        credential.complete("""{"type":"public-key","id":"late"}""")
        work.await()
        assertTrue(core.credentials.isEmpty())
        assertEquals("same-attempt", core.current.attemptId)
    }

    @Test fun aCancelledPromptResultCannotStartCredentialSubmissionWhileTheScreenRemainsAttached() = runBlocking {
        val core = UiPort().apply {
            create = { _, _ -> MeshView(4, "same-attempt", "passkey", "Confirm").also { current = it } }
        }
        val state = MeshConnectionUi(core, MeshIntentInbox()) {}
        state.editCode("MC1.native")
        val prompt = CompletableDeferred<Continuation<String>>()
        val work = async(start = CoroutineStart.UNDISPATCHED) {
            state.begin { suspendCoroutine { prompt.complete(it) } }
        }
        val returnCredential = prompt.await()
        work.cancel()
        returnCredential.resume("""{"type":"public-key","id":"late"}""")
        work.join()
        assertTrue(core.credentials.isEmpty())
        assertFalse(state.busy)

        state.resume { """{"type":"public-key","id":"retried"}""" }
        assertEquals(listOf(4L), core.credentialRevisions)
    }

    @Test fun unsubmittedDraftSurvivesPresentationRecreationUntilExplicitClear() = runBlocking {
        val memory = MeshIntentInbox()
        val core = UiPort()
        val first = MeshConnectionUi(core, memory) {}
        first.editCode("bluefin://connect/MC1.original")
        first.editAccountName("New account")
        first.detach()
        val recreated = MeshConnectionUi(core, memory) {}
        recreated.refresh()
        assertEquals("bluefin://connect/MC1.original", recreated.code)
        assertEquals("New account", recreated.accountName)
        assertNull(core.begun)
        recreated.clearDraft()
        assertEquals("", memory.draft.code)
        assertEquals("", memory.draft.accountName)
    }

    @Test fun committedBeginClearsItsDraftWithoutErasingANewerRevision() = runBlocking {
        val memory = MeshIntentInbox()
        val core = UiPort()
        val first = MeshConnectionUi(core, memory) {}
        first.editCode("MC1.first")
        first.editAccountName("First name")
        first.begin()
        assertEquals("MC1.first" to "First name", core.begun)
        assertEquals("", memory.draft.code)
        assertEquals("", memory.draft.accountName)

        core.current = MeshView(2, null, "empty", "")
        first.editCode("MC1.second")
        first.editAccountName("Second name")
        val committed = CompletableDeferred<MeshView>()
        core.create = { _, _ -> committed.await().also { core.current = it } }
        val completing = async(start = CoroutineStart.UNDISPATCHED) { first.begin() }
        first.detach()
        val replacement = MeshConnectionUi(core, memory) {}
        replacement.editCode("MC1.newer-draft")
        replacement.editAccountName("Newer name")
        committed.complete(MeshView(3, "committed-second", "pairing", "Continue"))
        completing.await()
        assertEquals("MC1.newer-draft", replacement.code)
        assertEquals("Newer name", replacement.accountName)
    }

    @Test fun refusedBeginRetainsItsDraftAndUsefulValidationReason() = runBlocking {
        val memory = MeshIntentInbox()
        val core = UiPort()
        core.create = { _, _ -> error("A signup invitation needs an account name.") }
        val state = MeshConnectionUi(core, memory) {}
        state.editCode("MC1.signup")
        state.begin()
        assertEquals("MC1.signup", state.code)
        assertEquals("", state.accountName)
        assertEquals("A signup invitation needs an account name.", state.error)
        assertTrue(meshCanBegin(state.view))
    }

    @Test fun restoredCameraResultWaitsForAuthoritativeViewBeforeReadOrRetirement() = runBlocking {
        val memory = MeshIntentInbox()
        val core = UiPort()
        val ready = CompletableDeferred<MeshView>()
        core.inspect = { ready.await() }
        val selected = checkNotNull(memory.selectImage(captureName = "11111111-1111-4111-8111-111111111111.jpg"))
        val state = MeshConnectionUi(core, memory) {}
        var opened = 0
        var retired = 0
        val result = async(start = CoroutineStart.UNDISPATCHED) {
            state.importImage(selected, { opened++; TrackedInput(byteArrayOf(1, 2, 3)) }, { retired++ })
        }
        assertNull(state.view)
        assertSame(selected, memory.image)
        assertEquals(0, opened)
        assertEquals(0, retired)
        assertEquals(0, core.decodeCount)
        ready.complete(core.current)
        assertTrue(result.await())
        assertEquals(1, opened)
        assertEquals(1, retired)
        assertEquals(1, core.decodeCount)
        assertEquals("", memory.draft.code)
        assertNull(memory.image)
        assertEquals("MC1.decoded-by-native" to "", core.begun)
        assertEquals(1, core.beginCount)
        assertEquals("attempt-owned-by-this-device", state.view?.attemptId)
    }

    @Test fun unknownCustodyRetainsCameraAndDocumentResultsAcrossRecreationForRetry() = runBlocking {
        for (camera in listOf(true, false)) {
            val memory = MeshIntentInbox()
            val core = UiPort()
            core.inspect = { error("Protected connection storage is unavailable.") }
            val selected = checkNotNull(if (camera)
                memory.selectImage(captureName = "22222222-2222-4222-8222-222222222222.jpg")
            else memory.selectImage(documentUri = "content://synthetic-images/invitation"))
            val first = MeshConnectionUi(core, memory) {}
            var opened = 0
            var retired = 0
            assertFalse(first.importImage(selected, { opened++; TrackedInput(byteArrayOf(7)) }, { retired++ }))
            assertSame(selected, memory.image)
            assertNull(first.view)
            assertEquals(0, opened)
            assertEquals(0, retired)
            first.detach()
            val recreated = MeshConnectionUi(core, memory) {}
            core.inspect = { core.current }
            assertTrue(recreated.importImage(selected, { opened++; TrackedInput(byteArrayOf(7)) }, { retired++ }))
            assertEquals("", recreated.code)
            assertEquals("MC1.decoded-by-native" to "", core.begun)
            assertEquals(1, core.beginCount)
            assertEquals("attempt-owned-by-this-device", recreated.view?.attemptId)
            assertEquals(1, opened)
            assertEquals(1, retired)
            assertNull(memory.image)
        }
    }

    @Test fun knownPendingAttemptRejectsASelectedImageExplicitlyWithoutReadingIt() = runBlocking {
        val memory = MeshIntentInbox()
        val core = UiPort()
        core.current = MeshView(1, "existing-attempt", "pairing", "Resume")
        val selected = checkNotNull(memory.selectImage(documentUri = "content://synthetic-images/other-invitation"))
        val state = MeshConnectionUi(core, memory) {}
        var retired = 0
        assertTrue(state.importImage(selected, { error("Must not read another invitation") }, { retired++ }))
        assertEquals(0, core.decodeCount)
        assertEquals(1, retired)
        assertNull(memory.image)
        assertEquals("Finish the saved connection before importing another invitation.", state.error)
        assertFalse(meshCanBegin(state.view))
    }

    @Test fun primaryImageRecreationDrainsOnceAndRequiresExplicitContinuationOfItsRetainedDraft() = runBlocking {
        val memory = MeshIntentInbox()
        val owner = memory.attachImagePicker(MeshPickerRoute.DEVICE_LINK)
        val capture = "77777777-7777-4777-8777-777777777777.jpg"
        assertTrue(memory.prepareImagePicker(owner, null, capture))
        val selected = checkNotNull(memory.completeImagePicker(owner, null, captureName = capture))
        val first = DeviceLinkImageReader(memory) { null }
        val decoding = CompletableDeferred<Unit>()
        val decoded = CompletableDeferred<String>()
        var reads = 0
        var retired = 0
        val core = UiPort().apply {
            create = { _, _ -> MeshView(1, "explicit-after-recreation", "passkey", "Confirm").also { current = it } }
        }
        val accountScreen = MeshConnectionUi(core, memory) {}
        var prompts = 0
        suspend fun continueDraft(draft: MeshDraft?) {
            if (draft == null) return
            assertNull("The account destination must not import the same image again", memory.image)
            assertTrue(memory.requestConnect(draft.revision))
            accountScreen.beginRequested { prompts++; throw MeshPasskeyCancelled() }
        }
        val oldWork = async(start = CoroutineStart.UNDISPATCHED) {
            continueDraft(first.read(selected, { reads++; TrackedInput(byteArrayOf(1)) },
                { decoding.complete(Unit); decoded.await() }, { retired++ }))
        }
        decoding.await()
        first.detach(changingConfigurations = true)
        memory.releaseImagePicker(owner, changingConfigurations = true)
        oldWork.cancel()
        memory.attachImagePicker(MeshPickerRoute.DEVICE_LINK)
        val replacement = DeviceLinkImageReader(memory) { null }
        val newWork = async(start = CoroutineStart.UNDISPATCHED) {
            continueDraft(replacement.read(selected, { reads++; error("A transferred waiter must not open a retired capture") },
                { error("The selected input has already been decoded") }, { retired++ }))
        }
        assertEquals(1, reads)
        assertEquals(0, retired)
        decoded.complete("MC1.recreated-primary-image")
        assertTrue(runCatching { oldWork.await() }.isFailure)
        newWork.await()
        assertEquals(1, reads)
        assertEquals(1, retired)
        assertNull(memory.image)
        assertEquals("MC1.recreated-primary-image", memory.draft.code)
        assertTrue(checkNotNull(memory.notice).contains("Tap Connect device"))
        assertEquals(0, core.beginCount)
        assertEquals(0, prompts)
        // This models the explicit action named by the retained-draft notice.
        continueDraft(memory.draft)
        assertEquals(1, core.beginCount)
        assertEquals(1, prompts)
        assertEquals("explicit-after-recreation", accountScreen.view?.attemptId)
    }

    @Test fun primaryImageNavigationAccountOrDraftChangeCannotApplyAQueuedDecode() = runBlocking {
        val other = Account("https://accounts.example", "other", "", "mesh-" + "c".repeat(64), "d".repeat(64))
        for (change in listOf("navigation", "account", "draft", "navigation-after-recreation")) {
            val memory = MeshIntentInbox()
            var account: Account? = null
            val selected = checkNotNull(memory.selectImage(documentUri = "content://synthetic-images/held-primary"))
            val reader = DeviceLinkImageReader(memory) { account }
            val decoding = CompletableDeferred<Unit>()
            val decoded = CompletableDeferred<String>()
            var reads = 0
            var retired = 0
            val work = async(start = CoroutineStart.UNDISPATCHED) {
                reader.read(selected, { reads++; TrackedInput(byteArrayOf(1)) },
                    { decoding.complete(Unit); decoded.await() }, { retired++ })
            }
            decoding.await()
            when (change) {
                "navigation" -> reader.detach(changingConfigurations = false)
                "account" -> account = other
                "draft" -> memory.editCode("MC1.new-current-code")
                else -> {
                    reader.detach(changingConfigurations = true)
                    DeviceLinkImageReader(memory) { account }.detach(changingConfigurations = false)
                }
            }
            decoded.complete("MC1.old-primary-image")
            assertNull(work.await())
            assertEquals(1, reads)
            assertEquals(1, retired)
            assertNull(memory.image)
            assertNull(memory.notice)
            assertEquals(if (change == "draft") "MC1.new-current-code" else "", memory.draft.code)
            assertNull(memory.connectRequestRevision)
        }
    }

    @Test fun primaryImageAttachedCompletionRetiresBeforeItsOneNativeContinuation() = runBlocking {
        val memory = MeshIntentInbox()
        val selected = checkNotNull(memory.selectImage(documentUri = "content://synthetic-images/primary"))
        val reader = DeviceLinkImageReader(memory) { null }
        var reads = 0
        var retired = 0
        val draft = checkNotNull(reader.read(selected, { reads++; TrackedInput(byteArrayOf(1)) },
            { "MC1.primary-image" }, { retired++ }))
        val core = UiPort().apply {
            create = { _, _ ->
                assertNull(memory.image)
                assertEquals(1, retired)
                MeshView(1, "primary-native", "passkey", "Confirm").also { current = it }
            }
        }
        val screen = MeshConnectionUi(core, memory) {}
        assertTrue(memory.requestConnect(draft.revision))
        var prompts = 0
        screen.beginRequested { prompts++; throw MeshPasskeyCancelled() }
        assertEquals(1, reads)
        assertEquals(1, retired)
        assertEquals(1, core.beginCount)
        assertEquals(1, prompts)
        assertNull(memory.notice)
    }

    @Test fun retiredCameraCallbackCannotDeleteATransferredPickerOrSelectedCapture() = runBlocking {
        val memory = MeshIntentInbox()
        val oldOwner = memory.attachImagePicker(MeshPickerRoute.DEVICE_LINK)
        val capture = "88888888-8888-4888-8888-888888888888.jpg"
        assertTrue(memory.prepareImagePicker(oldOwner, null, capture))
        memory.releaseImagePicker(oldOwner, changingConfigurations = true)
        val owner = memory.attachImagePicker(MeshPickerRoute.DEVICE_LINK)
        var deleted = 0
        assertNull(memory.completeImagePicker(oldOwner, null, captureName = capture))
        memory.cancelImagePicker(oldOwner, capture)
        assertFalse(memory.retireUnownedCapture(capture) { deleted++ })
        val selected = checkNotNull(memory.completeImagePicker(owner, null, captureName = capture))
        assertFalse(memory.retireUnownedCapture(capture) { deleted++ })
        assertEquals(0, deleted)
        assertSame(selected, memory.image)
        memory.consumeImage(selected)
        assertTrue(memory.retireUnownedCapture(capture) { deleted++ })
        assertEquals(1, deleted)
    }

    @Test fun oversizedProviderResultIsARejectedAdmissionInsteadOfAUiException() {
        for (route in MeshPickerRoute.values()) {
            val memory = MeshIntentInbox()
            val owner = memory.attachImagePicker(route)
            assertTrue(memory.prepareImagePicker(owner, null))
            val result = runCatching { memory.completeImagePicker(owner, null,
                documentUri = "content://synthetic-images/" + "x".repeat(meshTextLimit)) }
            assertTrue(result.isSuccess)
            assertNull(result.getOrThrow())
            assertFalse(memory.imagePickerPending(owner))
            assertNull(memory.image)
            assertEquals("", memory.draft.code)
            assertNull(memory.connectRequestRevision)
        }
    }

    @Test fun pendingPickerCameraAndDocumentHandoffPrecedesOneAutomaticNativeConnect() = runBlocking {
        for (camera in listOf(true, false)) {
            val memory = MeshIntentInbox()
            memory.editAccountName("Retained draft")
            val oldOwner = memory.attachImagePicker(MeshPickerRoute.ACCOUNT)
            val capture = if (camera) "44444444-4444-4444-8444-444444444444.jpg" else null
            assertTrue(memory.prepareImagePicker(oldOwner, null, capture))
            assertFalse(memory.canLaunchImagePicker(oldOwner))
            assertFalse("Duplicate launch cannot replace the waiting result", memory.prepareImagePicker(oldOwner, null))
            assertNull("No activity result has been delivered yet", memory.image)
            memory.releaseImagePicker(oldOwner, changingConfigurations = true)
            val newOwner = memory.attachImagePicker(MeshPickerRoute.ACCOUNT)
            assertTrue(memory.imagePickerPending(newOwner))
            // A late old callback cannot consume the request handed to the new Activity.
            assertNull(if (camera) memory.completeImagePicker(oldOwner, null, captureName = capture)
                else memory.completeImagePicker(oldOwner, null, documentUri = "content://synthetic-images/old-owner"))
            assertTrue(memory.imagePickerPending(newOwner))
            val selected = checkNotNull(if (camera)
                memory.completeImagePicker(newOwner, null, captureName = capture)
            else memory.completeImagePicker(newOwner, null, documentUri = "content://synthetic-images/restored-picker"))
            assertFalse(memory.imagePickerPending(newOwner))
            assertSame(selected, memory.image)
            assertEquals(memory.draft.revision, selected.draftRevision)
            val core = UiPort().apply {
                create = { _, _ -> MeshView(1, "recreated-picker", "passkey", "Confirm").also { current = it } }
            }
            val screen = MeshConnectionUi(core, memory) {}
            var prompts = 0
            assertTrue(screen.importImage(selected, { TrackedInput(byteArrayOf(1)) }, {}) {
                prompts++
                throw MeshPasskeyCancelled()
            })
            assertEquals(1, core.beginCount)
            assertEquals(1, prompts)
            assertEquals("MC1.decoded-by-native" to "Retained draft", core.begun)
            assertEquals("recreated-picker", screen.view?.attemptId)
        }
    }

    @Test fun navigationRetiresPickerAuthorityAndOldOwnerCannotConsumeANewRequest() {
        val memory = MeshIntentInbox()
        val retired = mutableListOf<String?>()
        memory.cleanImagesWith { retired += it.captureName }
        val oldOwner = memory.attachImagePicker(MeshPickerRoute.ACCOUNT)
        val capture = "55555555-5555-4555-8555-555555555555.jpg"
        assertTrue(memory.prepareImagePicker(oldOwner, null, capture))
        memory.releaseImagePicker(oldOwner, changingConfigurations = false)
        val reopened = memory.attachImagePicker(MeshPickerRoute.ACCOUNT)
        assertFalse(memory.imagePickerPending(reopened))
        assertNull(memory.completeImagePicker(reopened, null, captureName = capture))
        assertNull(memory.image)
        assertEquals(listOf(capture), retired)
        assertTrue(memory.prepareImagePicker(reopened, null))
        assertNull(memory.completeImagePicker(oldOwner, null, documentUri = "content://synthetic-images/stale"))
        assertTrue(memory.imagePickerPending(reopened))
        assertNotNull(memory.completeImagePicker(reopened, null, documentUri = "content://synthetic-images/current"))
    }

    @Test fun pickerHandoffRejectsChangedDraftAccountAndRoute() {
        val changedAccount = Account("https://accounts.example", "other-account", "",
            "mesh-" + "a".repeat(64), "b".repeat(64))
        for (change in listOf("draft", "account", "route")) {
            val memory = MeshIntentInbox()
            memory.editCode("MC1.original")
            val owner = memory.attachImagePicker(MeshPickerRoute.ACCOUNT)
            assertTrue(memory.prepareImagePicker(owner, null))
            if (change == "draft") memory.editCode("MC1.new-draft")
            memory.releaseImagePicker(owner, changingConfigurations = true)
            val next = memory.attachImagePicker(if (change == "route") MeshPickerRoute.DEVICE_LINK else MeshPickerRoute.ACCOUNT)
            assertNull(memory.completeImagePicker(next, if (change == "account") changedAccount else null,
                documentUri = "content://synthetic-images/old-claim"))
            assertNull(memory.image)
            assertFalse(memory.imagePickerPending(next))
            assertEquals(if (change == "draft") "MC1.new-draft" else "MC1.original", memory.draft.code)
        }
    }

    @Test fun standaloneConnectPickerUsesTheSameExactConfigurationHandoff() {
        val memory = MeshIntentInbox()
        val owner = memory.attachImagePicker(MeshPickerRoute.DEVICE_LINK)
        assertTrue(memory.prepareImagePicker(owner, null))
        memory.releaseImagePicker(owner, changingConfigurations = true)
        val recreated = memory.attachImagePicker(MeshPickerRoute.DEVICE_LINK)
        assertTrue(memory.imagePickerPending(recreated))
        val selected = checkNotNull(memory.completeImagePicker(recreated, null,
            documentUri = "content://synthetic-images/device-connect"))
        assertEquals("content://synthetic-images/device-connect", selected.documentUri)
        assertSame(selected, memory.image)
        assertFalse(memory.imagePickerPending(recreated))
    }

    @Test fun savedCaptureFilenameAloneCannotRecreatePickerAuthorityAfterProcessDeath() {
        val beforeDeath = MeshIntentInbox()
        val oldOwner = beforeDeath.attachImagePicker(MeshPickerRoute.ACCOUNT)
        val capture = "66666666-6666-4666-8666-666666666666.jpg"
        assertTrue(beforeDeath.prepareImagePicker(oldOwner, null, capture))
        val afterDeath = MeshIntentInbox()
        val newOwner = afterDeath.attachImagePicker(MeshPickerRoute.ACCOUNT)
        assertFalse(afterDeath.imagePickerPending(newOwner))
        assertNull(afterDeath.completeImagePicker(newOwner, null, captureName = capture))
        assertNull(afterDeath.image)
        assertEquals("", afterDeath.draft.code)
    }

    @Test fun importedCameraAndDocumentUseOneNativeBeginAndPasskeyContinuation() = runBlocking {
        for (camera in listOf(true, false)) {
            val core = UiPort().apply {
                create = { _, _ -> MeshView(1, "import-attempt", "passkey", "Confirm").also { current = it } }
            }
            val memory = MeshIntentInbox()
            memory.editAccountName("Imported account")
            val selected = checkNotNull(if (camera)
                memory.selectImage(captureName = "33333333-3333-4333-8333-333333333333.jpg")
            else memory.selectImage(documentUri = "content://synthetic-images/invitation"))
            val state = MeshConnectionUi(core, memory) {}
            var prompts = 0
            var retired = 0
            val input = TrackedInput(byteArrayOf(1, 2))
            assertTrue(state.importImage(selected, { input }, { retired++ }) {
                prompts++
                assertEquals("assertion", it.kind)
                """{"type":"public-key","id":"native-import"}"""
            })
            assertEquals("MC1.decoded-by-native" to "Imported account", core.begun)
            assertEquals(1, core.beginCount)
            assertEquals(1, prompts)
            assertEquals(listOf(null), core.optionPasswords)
            assertEquals(listOf("import-attempt" to """{"type":"public-key","id":"native-import"}"""), core.credentials)
            assertTrue(input.closed)
            assertEquals(1, retired)
            assertNull(memory.image)
            assertEquals("", memory.draft.code)
            assertNull(state.view?.browserUrl)
            state.refresh()
            state.refresh()
            assertEquals("Refreshing cannot consume another claim or reopen authentication", 1, core.beginCount)
            assertEquals(1, prompts)
        }
    }

    @Test fun importedExistingAccountPromptsForInlineVerificationThenNativeRegistration() = runBlocking {
        val core = UiPort().apply {
            options = options.copy(kind = "account_verification", username = "Existing account")
            verifyPassword = true
            create = { _, _ -> MeshView(1, "import-existing", "passkey", "Confirm").also { current = it } }
        }
        val memory = MeshIntentInbox()
        val selected = checkNotNull(memory.selectImage(documentUri = "content://synthetic-images/existing"))
        val state = MeshConnectionUi(core, memory) {}
        var prompts = 0
        val native: MeshPasskeyPrompt = { options ->
            prompts++
            assertEquals("registration", options.kind)
            """{"type":"public-key","id":"registered"}"""
        }
        state.importImage(selected, { TrackedInput(byteArrayOf(1)) }, {}, native)
        assertEquals(0, prompts)
        assertEquals("account_verification", state.view?.passkey?.kind)
        state.verifyAccount("account-password", native)
        assertEquals(1, prompts)
        assertEquals(1, core.beginCount)
        assertEquals(listOf(null, "account-password"), core.optionPasswords)
        assertEquals("import-existing", core.credentials.single().first)
        assertNull(state.view?.browserUrl)
    }

    @Test fun invalidOrEmptyImportedImageDoesNotBeginOrPrompt() = runBlocking {
        for (empty in listOf(true, false)) {
            val core = UiPort().apply { decode = { error("This image has no valid Bluefin invitation.") } }
            val memory = MeshIntentInbox()
            val selected = checkNotNull(memory.selectImage(documentUri = "content://synthetic-images/invalid"))
            val state = MeshConnectionUi(core, memory) {}
            var retired = 0
            var prompts = 0
            val input = TrackedInput(if (empty) byteArrayOf() else byteArrayOf(9))
            assertTrue(state.importImage(selected, { input }, { retired++ }) { prompts++; "{}" })
            assertEquals(0, core.beginCount)
            assertEquals(0, prompts)
            assertTrue(core.optionPasswords.isEmpty())
            assertTrue(core.credentials.isEmpty())
            assertTrue(input.closed)
            assertEquals(1, retired)
            assertNull(memory.image)
            assertNotNull(state.error)
            assertTrue(meshCanBegin(state.view))
        }
    }

    @Test fun retiredImportCanRetainItsDraftButCannotBeginOrPromptOnAReplacementScreen() = runBlocking {
        val decoding = CompletableDeferred<Unit>()
        val decoded = CompletableDeferred<String>()
        val core = UiPort().apply { decode = { decoding.complete(Unit); decoded.await() } }
        val memory = MeshIntentInbox()
        val selected = checkNotNull(memory.selectImage(documentUri = "content://synthetic-images/retired"))
        val state = MeshConnectionUi(core, memory) {}
        var prompts = 0
        var retired = 0
        val work = async(start = CoroutineStart.UNDISPATCHED) {
            state.importImage(selected, { TrackedInput(byteArrayOf(1)) }, { retired++ }) { prompts++; "{}" }
        }
        decoding.await()
        state.detach()
        val replacement = MeshConnectionUi(core, memory) {}
        decoded.complete("MC1.retired-image")
        assertTrue(work.await())
        replacement.refresh()
        assertEquals("MC1.retired-image", replacement.code)
        assertEquals(0, core.beginCount)
        assertEquals(0, prompts)
        assertEquals(1, retired)
        assertNull(memory.image)
        assertNull(state.view)
    }

    @Test fun changedDraftAndStalePickerResultCannotReplaceTheCurrentInvitation() = runBlocking {
        val decoding = CompletableDeferred<Unit>()
        val decoded = CompletableDeferred<String>()
        val core = UiPort().apply { decode = { decoding.complete(Unit); decoded.await() } }
        val memory = MeshIntentInbox()
        val requestedRevision = memory.draft.revision
        val selected = checkNotNull(memory.selectImage(documentUri = "content://synthetic-images/old",
            expectedDraftRevision = requestedRevision))
        val state = MeshConnectionUi(core, memory) {}
        var prompts = 0
        val work = async(start = CoroutineStart.UNDISPATCHED) {
            state.importImage(selected, { TrackedInput(byteArrayOf(1)) }, {}) { prompts++; "{}" }
        }
        decoding.await()
        state.editCode("MC1.current-typed-code")
        decoded.complete("MC1.old-image")
        assertTrue(work.await())
        assertEquals("MC1.current-typed-code", state.code)
        assertEquals(0, core.beginCount)
        assertEquals(0, prompts)
        assertNull(memory.selectImage(documentUri = "content://synthetic-images/late-picker",
            expectedDraftRevision = requestedRevision))
        assertNull(memory.image)
    }

    @Test fun concurrentImageDeliveryAndRetryHaveOneReadBeginAndPrompt() = runBlocking {
        val decoding = CompletableDeferred<Unit>()
        val decoded = CompletableDeferred<String>()
        val core = UiPort().apply {
            decode = { decoding.complete(Unit); decoded.await() }
            create = { _, _ -> MeshView(1, "one-import", "passkey", "Confirm").also { current = it } }
        }
        val memory = MeshIntentInbox()
        val selected = checkNotNull(memory.selectImage(documentUri = "content://synthetic-images/one"))
        val state = MeshConnectionUi(core, memory) {}
        var reads = 0
        var retired = 0
        var prompts = 0
        suspend fun deliver() = state.importImage(selected,
            { reads++; TrackedInput(byteArrayOf(1)) }, { retired++ }) { prompts++; throw MeshPasskeyCancelled() }
        val first = async(start = CoroutineStart.UNDISPATCHED) { deliver() }
        decoding.await()
        val duplicate = async(start = CoroutineStart.UNDISPATCHED) { deliver() }
        decoded.complete("MC1.one-image")
        assertTrue(first.await())
        assertFalse(duplicate.await())
        assertEquals(1, reads)
        assertEquals(1, retired)
        assertEquals(1, core.beginCount)
        assertEquals(1, prompts)
        assertEquals("one-import", state.view?.attemptId)
        assertTrue(core.credentials.isEmpty())
    }

    @Test fun uncertainImportedBeginRetainsTheExactClaimForExplicitResume() = runBlocking {
        val core = UiPort().apply {
            create = { _, _ ->
                current = MeshView(1, "uncertain-import", "passkey", "Resume")
                error("The connection result is not yet confirmed.")
            }
        }
        val memory = MeshIntentInbox()
        val state = MeshConnectionUi(core, memory) {}
        val selected = checkNotNull(memory.selectImage(documentUri = "content://synthetic-images/uncertain"))
        var prompts = 0
        val native: MeshPasskeyPrompt = { prompts++; throw MeshPasskeyCancelled() }
        assertTrue(state.importImage(selected, { TrackedInput(byteArrayOf(1)) }, {}, native))
        assertEquals("uncertain-import", state.view?.attemptId)
        assertEquals(1, core.beginCount)
        assertEquals(0, prompts)
        assertTrue(core.optionPasswords.isEmpty())
        val replacement = checkNotNull(memory.selectImage(documentUri = "content://synthetic-images/replacement"))
        assertTrue(state.importImage(replacement, { error("A held claim forbids reading another invitation") }, {}, native))
        assertEquals(1, core.beginCount)
        assertEquals(0, prompts)
        state.resume(native)
        assertEquals(1, prompts)
        assertEquals(1, core.beginCount)
        assertEquals("uncertain-import", state.view?.attemptId)
    }

    @Test fun routedConnectConsumesOnlyItsSubmittedRevisionAndPromptsOnce() = runBlocking {
        val core = UiPort().apply {
            create = { _, _ -> MeshView(1, "routed-attempt", "passkey", "Confirm").also { current = it } }
        }
        val memory = MeshIntentInbox()
        memory.editCode("MC1.from-primary-connect")
        assertTrue(memory.requestConnect(memory.draft.revision))
        val state = MeshConnectionUi(core, memory) {}
        var prompts = 0
        val native: MeshPasskeyPrompt = { prompts++; throw MeshPasskeyCancelled() }
        state.beginRequested(native)
        state.beginRequested(native)
        state.refresh()
        assertEquals("MC1.from-primary-connect" to "", core.begun)
        assertEquals(1, core.beginCount)
        assertEquals(1, prompts)
        assertNull(memory.connectRequestRevision)
        assertEquals("routed-attempt", state.view?.attemptId)
    }

    @Test fun editedOrRetiredRoutedActionNeverConsumesANewClaim() = runBlocking {
        for (retire in listOf(true, false)) {
            val core = UiPort()
            val memory = MeshIntentInbox()
            val state = MeshConnectionUi(core, memory) {}
            state.editCode("MC1.routed")
            assertTrue(memory.requestConnect(memory.draft.revision))
            if (retire) state.detach() else state.editCode("MC1.replacement")
            val owner = if (retire) MeshConnectionUi(core, memory) {} else state
            var prompts = 0
            owner.beginRequested { prompts++; "{}" }
            owner.refresh()
            assertEquals(0, core.beginCount)
            assertEquals(0, prompts)
            assertNull(memory.connectRequestRevision)
            assertEquals(if (retire) "MC1.routed" else "MC1.replacement", owner.code)
        }
    }

    @Test fun televisionQrUsesExactCoreContinuationAndLeavesFinishOnItsOwningDevice() = runBlocking {
        val memory = MeshIntentInbox()
        val core = UiPort()
        core.current = MeshView(7, "tv-attempt", "passkey", "Confirm",
            "https://synthetic.invalid/Bluefin/Accounts/Passkey#synthetic-browser-fragment")
        val state = MeshConnectionUi(core, memory) {}
        state.refresh()
        assertSame(core.qrBytes, state.passkeyQr("tv-attempt", false))
        assertSame(core.qrBytes, state.passkeyQr("tv-attempt", true))
        assertEquals(listOf("tv-attempt" to false, "tv-attempt" to true), core.qrRequests)
        assertTrue("Displaying the continuation must not Finish", core.proceeded.isEmpty())
        assertEquals("tv-attempt", state.view?.attemptId)
        state.proceed("tv-attempt")
        assertEquals(listOf("tv-attempt"), core.proceeded)
        core.qrAllowed = false
        assertTrue(runCatching { state.passkeyQr("tv-attempt", false) }.isFailure)
        assertEquals("tv-attempt", state.view?.attemptId)
    }

    @Test fun approvedQrBytesAreOnlyDecodedAfterPngAndAllocationBounds() {
        assertTrue(meshQrBoundsAllowed(1024 * 1024, "image/png", 2048, 2048))
        assertFalse(meshQrBoundsAllowed(1024 * 1024 + 1, "image/png", 2048, 2048))
        assertFalse(meshQrBoundsAllowed(100, "image/jpeg", 512, 512))
        assertFalse(meshQrBoundsAllowed(100, "image/png", 0, 512))
        assertFalse(meshQrBoundsAllowed(100, "image/png", 4097, 512))
        assertFalse(meshQrBoundsAllowed(100, "image/png", 4096, 4096))
    }

}
