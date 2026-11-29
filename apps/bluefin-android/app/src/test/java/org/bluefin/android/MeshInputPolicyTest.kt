package org.bluefin.android

import java.io.InputStream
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

    @Test fun httpsRequiresAnAuthoritativeEmptyViewWithoutAnAttempt() {
        assertFalse(meshAllowsHttps(null))
        assertTrue(meshAllowsHttps(MeshView(1, null, "empty", "")))
        assertFalse(meshAllowsHttps(MeshView(2, "saved", "empty", "")))
        listOf("pairing", "passkey", "signup", "connected", "disconnecting").forEach { phase ->
            assertFalse(meshAllowsHttps(MeshView(3, "saved", phase, "")))
        }
    }
    private class UiPort : MeshUiPort {
        var current = MeshView(0, null, "empty", "")
        override var hasAccount = false
        var inspect: suspend () -> MeshView = { current }
        var create: suspend (String, String) -> MeshView = { _, _ ->
            MeshView(1, "attempt-owned-by-this-device", "pairing", "Continue").also { current = it }
        }
        var begun: Pair<String, String>? = null
        var decodeCount = 0
        val proceeded = mutableListOf<String>()
        val qrRequests = mutableListOf<Pair<String, Boolean>>()
        val qrBytes = byteArrayOf(0x89.toByte(), 0x50, 0x4e, 0x47)
        var qrAllowed = true
        override suspend fun meshView() = inspect()
        override suspend fun meshBegin(code: String, accountName: String): MeshView {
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
        override suspend fun decodeMeshImage(bytes: ByteArray): String {
            decodeCount++
            return "MC1.decoded-by-native"
        }
        override suspend fun meshPasskeyQr(attemptId: String, dark: Boolean): ByteArray {
            qrRequests += attemptId to dark
            check(qrAllowed) { "This passkey continuation has expired." }
            return qrBytes
        }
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
        assertTrue(meshAllowsHttps(state.view))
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
        assertEquals("MC1.decoded-by-native", memory.draft.code)
        assertNull(memory.image)
        assertNull("Decoding must not start Begin", core.begun)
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
            assertEquals("MC1.decoded-by-native", recreated.code)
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
        assertFalse(meshAllowsHttps(state.view))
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
