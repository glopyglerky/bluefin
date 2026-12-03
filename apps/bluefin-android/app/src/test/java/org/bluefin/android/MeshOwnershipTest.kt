package org.bluefin.android

import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicBoolean
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import javax.crypto.KeyGenerator

private fun fixtureMeshCoordinator(store: MeshStore, request: (String, JSONObject) -> JSONObject,
    activate: (Account) -> Unit, active: () -> Account?) =
    MeshCoordinator(store, request, activate, active, installationSeed = { "1".repeat(64) })

/** Storage/effect seam tests; Rust owns the actual protocol transition validation. */
class MeshOwnershipTest {
    private val attempt = "a".repeat(64)
    private val sessionId = "b".repeat(64)
    private val revokeId = "c".repeat(64)
    private val ownerStamp = "9".repeat(64)
    private val owner = Account("https://accounts.example", "owner-a", "", "mesh-" + "d".repeat(64), sessionId)
    private fun session() = JSONObject().put("apiOrigin", owner.server).put("userId", owner.userId)
        .put("deviceId", owner.deviceId).put("sessionId", sessionId).put("deviceSeed", "e".repeat(64))
        .put("revokeRequestId", revokeId).put("serverAddress", JSONObject().put("pin", "fixture"))
    private fun journal(id: String = attempt) = JSONObject().put("attemptId", id).put("discardRequested", false)
    private fun ownerReply(fields: JSONObject, stamp: String = ownerStamp): JSONObject {
        assertEquals(sessionId, fields.getJSONObject("mesh").getString("sessionId"))
        assertEquals(2, fields.getJSONArray("relayAllowlist").length())
        assertFalse(fields.has("token")); assertFalse(fields.has("meshOwner"))
        return JSONObject().put("owner", stamp)
    }
    private class Store(initial: MeshRecord = MeshRecord()) : MeshStore {
        var record = initial
        var writes = 0
        var failWrite = 0
        override fun load() = MeshRecord.parse(record.json().toString())
        override fun compareAndSet(expectedRevision: Long, journal: String?, session: String?): MeshRecord {
            check(++writes != failWrite) { "Synthetic durable write failure" }
            check(record.revision == expectedRevision) { "Stale revision" }
            record = MeshRecord(Math.addExact(expectedRevision, 1), journal, session)
            return load()
        }
    }
    private inner class Native {
        val operations = mutableListOf<String>()
        val sent = mutableListOf<String>()
        var loseFinish = false
        var prepareHook: (() -> Unit)? = null
        fun response(journal: JSONObject?, again: Boolean = false): JSONObject {
            val result = JSONObject().put("journal", journal ?: JSONObject.NULL).put("again", again)
            val view = JSONObject().put("phase", if (journal == null) "empty" else "passkey").put("message", "fixture")
            journal?.let {
                view.put("attemptId", it.getString("attemptId"))
                if (it.optBoolean("completed")) result.put("session", session())
            }
            return result.put("view", view)
        }
        fun call(operation: String, fields: JSONObject): JSONObject {
            operations += operation
            return when (operation) {
                "meshNativeCreate" -> response(journal(), true)
                "meshNativeInspect" -> response(fields.optJSONObject("journal"))
                "meshNativeSession" -> fields.getJSONObject("session").let { supplied ->
                    JSONObject().put("mesh", JSONObject(supplied.toString())).put("requestId", supplied.getString("revokeRequestId"))
                }
                "meshSessionAdmit", "meshSessionOwner" -> ownerReply(fields)
                "meshNativePasskeyOptions" -> response(JSONObject(fields.getJSONObject("journal").toString()))
                "meshNativeCredential" -> {
                    prepareHook?.invoke()
                    response(JSONObject(fields.getJSONObject("journal").toString())
                        .put("finish", JSONObject().put("signature", "native-exact-signature")), true)
                }
                "meshNativeStep" -> {
                    val saved = JSONObject(fields.getJSONObject("journal").toString())
                    when {
                        fields.getString("action") == "discard" && !saved.getBoolean("discardRequested") -> response(saved.put("discardRequested", true), true)
                        saved.optBoolean("completed") && saved.getBoolean("discardRequested") -> response(null).put("retiredSession", session())
                        saved.optBoolean("completed") -> response(saved)
                        saved.has("finish") -> {
                            sent += saved.getJSONObject("finish").toString()
                            if (loseFinish) { loseFinish = false; error("Synthetic lost Finish reply") }
                            response(saved.put("completed", true), true)
                        }
                        fields.getString("action") == "proceed" -> {
                            prepareHook?.invoke()
                            response(saved.put("finish", JSONObject().put("signature", "exact-randomized-signature")), true)
                        }
                        fields.getString("action") == "discard" -> response(null)
                        else -> response(saved)
                    }
                }
                else -> error("Unexpected fixture operation: $operation")
            }
        }
    }

    @Test fun aFailedInitialWriteNeverStartsBegin() {
        val store = Store().apply { failWrite = 1 }; val native = Native()
        val coordinator = fixtureMeshCoordinator(store, native::call, { error("No activation") }, { null })
        assertTrue(runCatching { coordinator.begin("synthetic", "") }.isFailure)
        assertEquals(listOf("meshNativeCreate"), native.operations)
        assertNull(store.record.journal)
    }

    @Test fun aPreparedFinishMustBeDurableBeforeAnySubmission() {
        val store = Store(MeshRecord(1, journal().toString())).apply { failWrite = 1 }; val native = Native()
        val coordinator = fixtureMeshCoordinator(store, native::call, { error("No activation") }, { null })
        assertTrue(runCatching { coordinator.advance("proceed", attempt) }.isFailure)
        assertTrue(native.sent.isEmpty())
        assertFalse(JSONObject(store.record.journal!!).has("finish"))
    }

    @Test fun restartReplaysTheExactFinishAfterALostReply() {
        val store = Store(MeshRecord(1, journal().toString())); val native = Native().apply { loseFinish = true }
        var active: Account? = null
        val first = fixtureMeshCoordinator(store, native::call, { active = it }, { active })
        assertTrue(runCatching { first.advance("proceed", attempt) }.isFailure)
        assertNull(active)
        val exact = JSONObject(store.record.journal!!).getJSONObject("finish").toString()
        assertEquals(listOf(exact), native.sent)
        val restarted = fixtureMeshCoordinator(store, native::call, { active = it }, { active })
        assertEquals("connected", restarted.advance("resume", attempt).phase)
        assertEquals(listOf(exact, exact), native.sent)
        assertEquals(owner, active); assertNull(store.record.journal); assertNotNull(store.record.session)
    }

    @Test fun nativeCredentialMustCommitItsExactFinishBeforeSending() {
        val store = Store(MeshRecord(1, journal().toString())).apply { failWrite = 1 }
        val native = Native()
        val coordinator = fixtureMeshCoordinator(store, native::call, { error("No activation") }, { null })
        assertTrue(runCatching { coordinator.credential(attempt, 1, """{"type":"public-key","id":"native"}""") }.isFailure)
        assertTrue(native.sent.isEmpty())
        assertFalse(JSONObject(store.record.journal!!).has("finish"))
    }

    @Test fun nativeFinishReplyLossReplaysTheSavedSignatureWithoutAnotherPasskey() {
        val store = Store(MeshRecord(1, journal().toString()))
        val native = Native().apply { loseFinish = true }
        var active: Account? = null
        val first = fixtureMeshCoordinator(store, native::call, { active = it }, { active })
        assertTrue(runCatching { first.credential(attempt, 1, """{"type":"public-key","id":"native"}""") }.isFailure)
        val exact = JSONObject(store.record.journal!!).getJSONObject("finish").toString()
        val restarted = fixtureMeshCoordinator(store, native::call, { active = it }, { active })
        assertEquals("connected", restarted.advance("resume", attempt).phase)
        assertEquals(listOf(exact, exact), native.sent)
        assertEquals(1, native.operations.count { it == "meshNativeCredential" })
        assertEquals(owner, active)
    }

    @Test fun passwordIsNeverWrittenToTheNativeRecoveryJournal() {
        val store = Store(MeshRecord(1, journal().toString()))
        val coordinator = fixtureMeshCoordinator(store, Native()::call, { error("No activation") }, { null })
        coordinator.passkeyOptions(attempt, "fixture-password")
        assertFalse(store.record.json().toString().contains("fixture-password"))
    }

    @Test fun expiredPasswordSubmissionCommitsTheEmptyAttemptBeforePublishingItsMessage() {
        val original = journal().toString()
        val store = Store(MeshRecord(4, original))
        val native = Native()
        val message = "This connection code expired. Ask for a new code."
        val coordinator = fixtureMeshCoordinator(store, { operation, fields ->
            if (operation == "meshNativePasskeyOptions") {
                assertEquals("fixture-password", fields.getString("password"))
                native.response(null).apply { getJSONObject("view").put("message", message) }
            } else native.call(operation, fields)
        }, { error("Expired attempts cannot activate") }, { null })
        val result = coordinator.passkeyOptions(attempt, "fixture-password")
        assertNull(store.record.journal)
        assertEquals(5L, store.record.revision)
        assertEquals(store.record.revision, result.revision)
        assertEquals("empty", result.phase)
        assertFalse(result.pending)
        assertNull(result.passkey)
        assertEquals(message, result.message)
        assertFalse(store.record.json().toString().contains("fixture-password"))
        assertTrue(native.sent.isEmpty())
    }

    @Test fun expiredPasswordSubmissionRetainsTheSavedAttemptIfTheTerminalWriteFails() {
        val original = journal().toString()
        val store = Store(MeshRecord(4, original)).apply { failWrite = 1 }
        val native = Native()
        val coordinator = fixtureMeshCoordinator(store, { operation, fields ->
            if (operation == "meshNativePasskeyOptions") native.response(null)
            else native.call(operation, fields)
        }, { error("No activation") }, { null })
        val failure = runCatching { coordinator.passkeyOptions(attempt, "fixture-password") }.exceptionOrNull()
        assertNotNull(failure)
        assertTrue(failure?.message?.contains("could not be stored") == true)
        assertEquals(original, store.record.journal)
        assertEquals(4L, store.record.revision)
        assertTrue(coordinator.storageFailed)
        assertTrue(native.sent.isEmpty())
    }

    @Test fun anUnboundTerminalOptionsResultCannotEraseAPreparedOrIssuedFinish() {
        for (field in listOf("finish", "signupHandle", "completion")) {
            val original = journal().put(field, if (field == "signupHandle") "pending-approval" else JSONObject()).toString()
            val store = Store(MeshRecord(4, original))
            val native = Native()
            val coordinator = fixtureMeshCoordinator(store, { operation, fields ->
                if (operation == "meshNativePasskeyOptions") native.response(null)
                else native.call(operation, fields)
            }, { error("No activation") }, { null })
            assertTrue(runCatching { coordinator.passkeyOptions(attempt, "fixture-password") }.isFailure)
            assertEquals(original, store.record.journal)
            assertEquals(4L, store.record.revision)
        }
    }

    @Test fun malformedTerminalOptionsNeverEraseTheProtectedAttempt() {
        val mutations: List<(JSONObject) -> Unit> = listOf(
            { it.remove("journal") },
            { it.put("journal", "invalid") },
            { it.put("again", true) },
            { it.put("again", "false") },
            { it.getJSONObject("view").put("phase", "passkey") },
            { it.getJSONObject("view").put("attemptId", attempt) },
            { it.getJSONObject("view").put("needsFinishRetry", true) },
            { it.put("session", session()) },
            { it.put("retiredSession", session()) }
        )
        for (mutate in mutations) {
            val original = journal().toString()
            val store = Store(MeshRecord(4, original))
            val native = Native()
            val coordinator = fixtureMeshCoordinator(store, { operation, fields ->
                if (operation == "meshNativePasskeyOptions") native.response(null).also(mutate)
                else native.call(operation, fields)
            }, { error("No activation") }, { null })
            assertTrue(runCatching { coordinator.passkeyOptions(attempt, "fixture-password") }.isFailure)
            assertEquals(original, store.record.journal)
            assertEquals(4L, store.record.revision)
            assertTrue(native.sent.isEmpty())
        }
    }

    @Test fun aStaleCredentialForTheSameAttemptCannotReachNativePreparation() {
        val original = journal().put("nativePasskeyOptions", JSONObject().put("challenge", "original")).toString()
        val store = Store(MeshRecord(4, original))
        val native = Native()
        val coordinator = fixtureMeshCoordinator(store, native::call, { error("No activation") }, { null })
        val prepared = coordinator.view()
        val replaced = journal().put("nativePasskeyOptions", JSONObject().put("challenge", "replacement")).toString()
        store.compareAndSet(4, replaced, null)
        native.operations.clear()

        val stale = runCatching {
            coordinator.credential(attempt, prepared.revision, """{"type":"public-key","id":"stale"}""")
        }
        assertTrue(stale.isFailure)
        assertTrue(native.operations.isEmpty())
        assertEquals(MeshRecord(5, replaced), store.record)
    }

    @Test fun malformedNativeStepNeverCommitsAnEmptyOrInconsistentJournal() {
        val mutations: List<(JSONObject) -> Unit> = listOf(
            { it.remove("journal") },
            { it.put("journal", "invalid") },
            { it.put("again", true) },
            { it.put("again", "false") },
            { it.remove("view") },
            { it.getJSONObject("view").put("phase", "pairing") },
            { it.getJSONObject("view").put("attemptId", attempt) },
            { it.put("session", session()) },
            { it.put("retiredSession", "invalid") }
        )
        for (mutate in mutations) {
            val original = journal().toString()
            val store = Store(MeshRecord(4, original))
            val native = Native()
            val coordinator = fixtureMeshCoordinator(store, { operation, fields ->
                if (operation == "meshNativeStep") native.response(null).also(mutate)
                else native.call(operation, fields)
            }, { error("No activation") }, { null })
            assertTrue(runCatching { coordinator.advance("resume", attempt) }.isFailure)
            assertEquals(MeshRecord(4, original), store.record)
            assertEquals(0, store.writes)
        }
    }

    @Test fun aTerminalStepCannotDropACompletedConnectionWithoutRetirement() {
        val original = journal().put("completion", JSONObject()).toString()
        val store = Store(MeshRecord(4, original))
        val native = Native()
        val coordinator = fixtureMeshCoordinator(store, { operation, fields ->
            if (operation == "meshNativeStep") native.response(null)
            else native.call(operation, fields)
        }, { error("No activation") }, { null })
        assertTrue(runCatching { coordinator.advance("discard", attempt) }.isFailure)
        assertEquals(MeshRecord(4, original), store.record)
        assertEquals(0, store.writes)
    }

    @Test fun staleNativeCredentialCannotReplaceAnotherSavedAttempt() {
        val store = Store(MeshRecord(1, journal().toString()))
        val native = Native()
        val other = journal("f".repeat(64)).toString()
        native.prepareHook = { store.compareAndSet(1, other, null) }
        val coordinator = fixtureMeshCoordinator(store, native::call, { error("No activation") }, { null })
        assertTrue(runCatching { coordinator.credential(attempt, 1, """{"type":"public-key","id":"stale"}""") }.isFailure)
        assertTrue(native.sent.isEmpty())
        assertEquals(other, store.record.journal)
    }

    @Test fun aLostCompletionCommitCannotActivateAndKeepsRecoveryAuthority() {
        val store = Store(MeshRecord(1, journal().toString())).apply { failWrite = 2 }; val native = Native()
        var activations = 0
        val coordinator = fixtureMeshCoordinator(store, native::call, { activations++ }, { null })
        assertTrue(runCatching { coordinator.advance("proceed", attempt) }.isFailure)
        assertEquals(0, activations)
        assertTrue(JSONObject(store.record.journal!!).has("finish"))
        assertFalse(JSONObject(store.record.journal!!).optBoolean("completed"))
        assertEquals(1, native.sent.size)
    }

    @Test fun aStaleActivityCannotSendOrClearAfterAnotherOwnerWinsCas() {
        val store = Store(MeshRecord(1, journal().toString())); val native = Native()
        val replacement = journal("f".repeat(64)).toString()
        native.prepareHook = { store.compareAndSet(1, replacement, null) }
        val stale = fixtureMeshCoordinator(store, native::call, { error("No activation") }, { null })
        assertTrue(runCatching { stale.advance("proceed", attempt) }.isFailure)
        assertTrue(native.sent.isEmpty()); assertEquals(replacement, store.record.journal)
        assertTrue(runCatching { stale.advance("discard", attempt) }.isFailure)
        assertEquals(replacement, store.record.journal)
    }

    @Test fun restartAfterActivationVerifiesCustodyBeforeClearingItsCompletedJournal() {
        val saved = journal().put("finish", JSONObject().put("signature", "same")).put("completed", true)
        val store = Store(MeshRecord(8, saved.toString(), session().toString())); val native = Native()
        var verified = 0
        val coordinator = fixtureMeshCoordinator(store, native::call, { assertEquals(owner, it); verified++ }, { owner })
        assertEquals("connected", coordinator.advance("resume", attempt).phase)
        assertTrue(native.sent.isEmpty()); assertNull(store.record.journal)
        assertEquals(1, verified)
        assertEquals(sessionId, JSONObject(store.record.session!!).getString("sessionId"))
    }

    @Test fun encryptedTombstonesKeepTheirRevisionAndTamperingCannotBecomeEmpty() {
        val key = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
        val record = MeshRecord(42, journal().toString(), session().toString())
        val sealed = MeshVaultCodec.seal(record, key)
        assertFalse(sealed.contains("deviceSeed")); assertEquals(record, MeshVaultCodec.open(sealed, key))
        val value = JSONObject(sealed)
        val body = value.getString("body")
        value.put("body", (if (body.first() == 'A') "B" else "A") + body.drop(1))
        assertTrue(runCatching { MeshVaultCodec.open(value.toString(), key) }.isFailure)
        assertEquals(MeshRecord(43), MeshVaultCodec.open(MeshVaultCodec.seal(MeshRecord(43), key), key))
    }


    private fun rejectedFinishJournal() = journal()
        .put("deviceSeed", "e".repeat(64)).put("deviceId", owner.deviceId)
        .put("beginRequestId", attempt).put("finishRequestId", "d".repeat(64)).put("revokeRequestId", revokeId)
        .put("begin", JSONObject().put("challengeId", "f".repeat(64)))
        .put("nativePasskeyOptions", JSONObject().put("kind", "registration"))
        .put("finish", JSONObject().put("requestId", "d".repeat(64)).put("signature", "old-native-signature"))

    private inner class RejectionNative(private val store: Store) {
        private val baseline = Native()
        var reason = "credential_changed"
        var expire = false
        var loseReply = false
        var genericFailure = false
        var corrupt: ((JSONObject) -> Unit)? = null
        val sent = mutableListOf<String>()
        var validations = 0
        var resetContinuations = 0

        fun call(operation: String, fields: JSONObject): JSONObject {
            if (operation == "meshFinishRejectionValidate") {
                validations++
                val request = fields.getJSONObject("request")
                val rejected = fields.getJSONObject("result")
                // The native helper's canonical fingerprint is covered in Rust.
                // This seam must fail before the adapter can commit a mismatched result.
                check(request.getString("requestId") == rejected.getString("requestId") &&
                    rejected.getString("requestHash") == rejected.getString("requestId"))
                return rejected
            }
            if (operation != "meshNativeStep") return baseline.call(operation, fields)
            val previous = JSONObject(fields.getJSONObject("journal").toString())
            if (fields.getString("action") == "discard" && !previous.getBoolean("discardRequested"))
                return baseline.call(operation, fields)
            if (previous.isNull("finish")) {
                resetContinuations++
                check(JSONObject(checkNotNull(store.record.journal)).getString("finishRequestId") == "7".repeat(64)) {
                    "The new operation must be committed before continuing"
                }
                return baseline.response(previous)
            }
            if (previous.getString("finishRequestId") != "d".repeat(64)) return baseline.call(operation, fields)
            sent += previous.getJSONObject("finish").toString()
            if (genericFailure) error("Issued receipt currently denied")
            if (loseReply) { loseReply = false; error("Rejection acknowledgement lost") }
            val rejected = JSONObject().put("kind", "finish_rejected")
                .put("requestId", previous.getString("finishRequestId"))
                .put("requestHash", previous.getString("finishRequestId"))
                .put("challengeId", previous.getJSONObject("begin").getString("challengeId"))
                .put("reason", reason)
            val terminal = expire || reason == "account_unavailable" || reason == "claim_expired" ||
                previous.getBoolean("discardRequested")
            val next = if (terminal) null else previous.put("finish", JSONObject.NULL)
                .put("nativePasskeyOptions", JSONObject.NULL).put("finishRequestId", "7".repeat(64))
            return baseline.response(next, !terminal).put("finishRejected", rejected).also { result ->
                if (terminal) result.getJSONObject("view").put("message",
                    if (reason == "claim_expired") "This connection code expired. Ask for a new code."
                    else "This connection can no longer continue.")
                corrupt?.invoke(result)
            }
        }
    }

    @Test fun verifiedRejectionCommitsAFreshFinishBeforeContinuingTheNativeCeremony() {
        for (reason in listOf("account_changed", "credential_changed")) {
            val store = Store(MeshRecord(5, rejectedFinishJournal().toString()))
            val native = RejectionNative(store).apply { this.reason = reason }
            var active: Account? = null
            val coordinator = fixtureMeshCoordinator(store, native::call, { active = it }, { active })
            val result = coordinator.advance("resume", attempt)
            assertTrue(result.passkeyReset)
            assertFalse(result.needsFinishRetry)
            assertNull(result.passkey)
            assertEquals("passkey", result.phase)
            val refreshed = JSONObject(checkNotNull(store.record.journal))
            assertEquals("7".repeat(64), refreshed.getString("finishRequestId"))
            assertTrue(refreshed.isNull("finish"))
            assertTrue(refreshed.isNull("nativePasskeyOptions"))
            assertEquals(1, native.validations)
            assertEquals(1, native.resetContinuations)
            assertFalse("A presentation hint must not become durable authority", coordinator.view().passkeyReset)
            val completed = coordinator.credential(attempt, result.revision, """{"type":"public-key","id":"new-native"}""")
            assertEquals("connected", completed.phase)
            assertEquals(owner, active)
            assertNull(store.record.journal)
            assertNotNull(store.record.session)
        }
    }

    @Test fun rejectionReplyLossReplaysOldBytesBeforeCommittingTheNewOperation() {
        val original = rejectedFinishJournal().toString()
        val store = Store(MeshRecord(5, original))
        val native = RejectionNative(store).apply { loseReply = true }
        val coordinator = fixtureMeshCoordinator(store, native::call, { error("No activation yet") }, { null })
        assertTrue(runCatching { coordinator.advance("resume", attempt) }.isFailure)
        assertEquals(original, store.record.journal)
        assertEquals(0, native.validations)
        val result = coordinator.advance("resume", attempt)
        assertTrue(result.passkeyReset)
        assertEquals(2, native.sent.size)
        assertEquals(native.sent.first(), native.sent.last())
        assertEquals(1, native.validations)
        assertEquals("7".repeat(64), JSONObject(checkNotNull(store.record.journal)).getString("finishRequestId"))
    }

    @Test fun rejectionResetPersistenceFailureKeepsTheOriginalFinishAndStopsContinuation() {
        val original = rejectedFinishJournal().toString()
        val store = Store(MeshRecord(5, original)).apply { failWrite = 1 }
        val native = RejectionNative(store)
        val coordinator = fixtureMeshCoordinator(store, native::call, { error("No activation") }, { null })
        assertTrue(runCatching { coordinator.advance("resume", attempt) }.isFailure)
        assertEquals(original, store.record.journal)
        assertEquals(1, native.validations)
        assertEquals(0, native.resetContinuations)
        assertTrue(coordinator.storageFailed)
    }

    @Test fun wrongBindingOrMixedRejectionOutcomeCannotRetireTheSavedFinish() {
        val mutations: List<(JSONObject) -> Unit> = listOf(
            { it.getJSONObject("finishRejected").put("requestId", "8".repeat(64)) },
            { it.getJSONObject("finishRejected").put("requestHash", "8".repeat(64)) },
            { it.getJSONObject("finishRejected").put("challengeId", "8".repeat(64)) },
            { it.getJSONObject("finishRejected").put("reason", "unknown") },
            { it.put("session", session()) },
            { it.getJSONObject("journal").put("deviceSeed", "8".repeat(64)) },
            { it.getJSONObject("journal").put("finishRequestId", "d".repeat(64)) },
            { it.put("again", false) }
        )
        for (mutate in mutations) {
            val original = rejectedFinishJournal().toString()
            val store = Store(MeshRecord(5, original))
            val native = RejectionNative(store).apply { corrupt = mutate }
            val coordinator = fixtureMeshCoordinator(store, native::call, { error("No activation") }, { null })
            assertTrue(runCatching { coordinator.advance("resume", attempt) }.isFailure)
            assertEquals(original, store.record.journal)
            assertEquals(5L, store.record.revision)
            assertEquals(0, native.resetContinuations)
        }
    }

    @Test fun genericDenialOrUnboundEmptyResultCannotEraseAPossiblyIssuedFinish() {
        for (emptyResult in listOf(false, true)) {
            val original = rejectedFinishJournal().toString()
            val store = Store(MeshRecord(5, original))
            val native = RejectionNative(store).apply { genericFailure = !emptyResult }
            val coordinator = fixtureMeshCoordinator(store, { operation, fields ->
                if (operation == "meshNativeStep" && emptyResult) Native().response(null)
                else native.call(operation, fields)
            }, { error("No activation") }, { null })
            assertTrue(runCatching { coordinator.advance("resume", attempt) }.isFailure)
            assertEquals(original, store.record.journal)
            assertEquals(5L, store.record.revision)
            assertEquals(0, native.validations)
        }
    }

    @Test fun cancelUnavailableAndExpiredClaimsRetireOnlyAfterTheBoundRejection() {
        for (terminal in listOf("discard", "unavailable", "expired")) {
            val store = Store(MeshRecord(5, rejectedFinishJournal().toString()))
            val native = RejectionNative(store).apply {
                reason = if (terminal == "unavailable") "account_unavailable" else "account_changed"
                expire = terminal == "expired"
            }
            val coordinator = fixtureMeshCoordinator(store, native::call, { error("No activation") }, { null })
            val result = coordinator.advance(if (terminal == "discard") "discard" else "resume", attempt)
            assertEquals("empty", result.phase)
            assertFalse(result.pending)
            assertFalse(result.passkeyReset)
            assertNull(store.record.journal)
            assertNull(store.record.session)
            assertEquals(1, native.validations)
            assertEquals(0, native.resetContinuations)
        }
    }

    @Test fun claimExpiryAfterAnUnconfirmedFinishAllowsResumeAndCancelWithoutAnotherCeremony() {
        for (discard in listOf(false, true)) {
            val original = rejectedFinishJournal().toString()
            val store = Store(MeshRecord(5, original))
            val native = RejectionNative(store).apply { reason = "claim_expired"; loseReply = true }
            val coordinator = fixtureMeshCoordinator(store, native::call, { error("Expired claim cannot activate") }, { null })
            assertTrue(runCatching { coordinator.advance("resume", attempt) }.isFailure)
            assertEquals(original, store.record.journal)
            assertEquals(0, native.validations)
            val result = coordinator.advance(if (discard) "discard" else "resume", attempt)
            assertEquals("empty", result.phase)
            assertEquals("This connection code expired. Ask for a new code.", result.message)
            assertFalse(result.pending)
            assertFalse(result.passkeyReset)
            assertNull(result.passkey)
            assertNull(store.record.journal)
            assertNull(store.record.session)
            assertEquals(2, native.sent.size)
            assertEquals(native.sent.first(), native.sent.last())
            assertEquals(1, native.validations)
            assertEquals(0, native.resetContinuations)
        }
    }

    @Test fun lostClaimExpiryReplyAndFailedTerminalCommitKeepTheOriginalFinish() {
        val original = rejectedFinishJournal().toString()
        val store = Store(MeshRecord(5, original))
        val native = RejectionNative(store).apply { reason = "claim_expired"; loseReply = true }
        val coordinator = fixtureMeshCoordinator(store, native::call, { error("No activation") }, { null })
        assertTrue(runCatching { coordinator.advance("resume", attempt) }.isFailure)
        assertEquals(original, store.record.journal)
        store.failWrite = 1
        assertTrue(runCatching { coordinator.advance("resume", attempt) }.isFailure)
        assertEquals(original, store.record.journal)
        assertEquals(5L, store.record.revision)
        assertTrue(coordinator.storageFailed)
        assertEquals(1, native.validations)
        store.failWrite = 0
        val result = coordinator.advance("resume", attempt)
        assertEquals("empty", result.phase)
        assertFalse(result.passkeyReset)
        assertNull(store.record.journal)
        assertEquals(6L, store.record.revision)
        assertEquals(3, native.sent.size)
        assertTrue(native.sent.all { it == native.sent.first() })
        assertEquals(2, native.validations)
        assertEquals(0, native.resetContinuations)
    }

    @Test fun unboundOrNonterminalClaimExpiryCannotRetireTheSavedFinish() {
        for (field in listOf("request", "hash", "challenge", "nonterminal", "generic_used", "generic_expired")) {
            val original = rejectedFinishJournal().toString()
            val store = Store(MeshRecord(5, original))
            val native = RejectionNative(store).apply {
                reason = "claim_expired"
                corrupt = { result ->
                    when (field) {
                        "request" -> result.getJSONObject("finishRejected").put("requestId", "8".repeat(64))
                        "hash" -> result.getJSONObject("finishRejected").put("requestHash", "8".repeat(64))
                        "challenge" -> result.getJSONObject("finishRejected").put("challengeId", "8".repeat(64))
                        else -> {
                            result.put("journal", JSONObject(original).put("finish", JSONObject.NULL)
                                .put("nativePasskeyOptions", JSONObject.NULL).put("finishRequestId", "7".repeat(64)))
                            result.put("again", true).put("view", JSONObject().put("phase", "passkey")
                                .put("attemptId", attempt).put("message", "Invalid reset"))
                        }
                    }
                }
            }
            val coordinator = fixtureMeshCoordinator(store, { operation, fields ->
                if (operation == "meshNativeStep" && field == "generic_used") error("Used")
                if (operation == "meshNativeStep" && field == "generic_expired") error("Expired")
                native.call(operation, fields)
            }, { error("No activation") }, { null })
            assertTrue(field, runCatching { coordinator.advance("resume", attempt) }.isFailure)
            assertEquals(field, original, store.record.journal)
            assertEquals(field, 5L, store.record.revision)
            assertEquals(field, 0, native.resetContinuations)
        }
    }

    private class AccountStore(initial: CleanupState) : CleanupStore {
        var state = initial; var interrupted = false; var writes = 0
        override fun load() = if (interrupted) state.copy(pending = true) else state
        override fun begin() { interrupted = true }
        override fun write(state: CleanupState) { writes++; this.state = CleanupState.parse(state.json().toString()) }
        override fun end() { interrupted = false }
    }

    @Test fun protectedMeshInjectionDropsBearerAndLegacyRouteAndRejectsUiAuthority() = runBlocking {
        val store = Store(MeshRecord(3, session = session().toString()))
        val accountStore = AccountStore(CleanupState(owner))
        val operations = mutableListOf<String>()
        val core = CoreClient(accountStore, meshStore = store) { operation, fields, captured ->
            operations += operation
            when (operation) {
                "meshNativeSession" -> JSONObject().put("mesh", session()).put("requestId", revokeId)
                "meshSessionAdmit", "meshSessionOwner" -> ownerReply(fields)
                else -> {
                    assertEquals("items", operation); assertEquals(owner, captured)
                    assertFalse(fields.has("token")); assertFalse(fields.has("iroh"))
                    assertEquals(sessionId, fields.getJSONObject("mesh").getString("sessionId"))
                    assertEquals(2, fields.getJSONArray("relayAllowlist").length())
                    assertEquals(ownerStamp, fields.getString("meshOwner"))
                    JSONObject()
                }
            }
        }
        core.callOwned(owner, "items", JSONObject().put("iroh", JSONObject().put("peerId", "untrusted")))
        val admittedOperations = operations.toList()
        val admittedWrites = accountStore.writes
        for (field in listOf("mesh", "meshSessionId", "deviceSeed", "requestId", "relayAllowlist", "apiOrigin", "meshOwner")) {
            assertTrue(runCatching { core.callOwned(owner, "items", JSONObject().put(field, "replacement")) }.isFailure)
            assertTrue(runCatching { core.call("playback", JSONObject().put(field, "replacement")) }.isFailure)
        }
        for (operation in listOf("meshRevoke", "meshSessionAdmit", "meshSessionOwner", "meshNativeCredential", "meshNativePasskeyOptions")) {
            assertTrue(runCatching { core.callOwned(owner, operation) }.isFailure)
            assertTrue(runCatching { core.call(operation) }.isFailure)
        }
        assertEquals("Rejected UI input cannot perform owner lookup or dispatch", admittedOperations, operations)
        assertEquals("Rejected UI input cannot write playback intent", admittedWrites, accountStore.writes)
        assertEquals(0, store.writes)
        assertTrue(owner.token.isEmpty()); assertNotEquals(owner.scope, owner.copy(meshSessionId = "f".repeat(64)).scope)
    }

    @Test fun recoveryKeepsPhysicalAdmissionWhilePathChangesAndSignOutProceed() = runBlocking {
        val store = Store(MeshRecord(3, session = session().toString()))
        val entered = CompletableDeferred<Unit>()
        val release = CountDownLatch(1)
        val healthCalls = AtomicInteger()
        val pathCalls = AtomicInteger()
        val admits = AtomicInteger()
        val ownerLookups = AtomicInteger()
        val retired = AtomicBoolean()
        val transportCalls = AtomicInteger()
        val core = CoreClient(AccountStore(CleanupState(owner)), meshStore = store) { operation, fields, captured ->
            when (operation) {
                "meshNativeSession" -> JSONObject().put("mesh", session()).put("requestId", revokeId)
                "meshSessionAdmit" -> { admits.incrementAndGet(); check(!retired.get()); ownerReply(fields) }
                "meshSessionOwner" -> { ownerLookups.incrementAndGet(); check(!retired.get()); ownerReply(fields) }
                "meshWarmConnection" -> {
                    assertEquals(owner, captured)
                    assertFalse(fields.has("token"))
                    assertFalse(fields.has("iroh"))
                    assertEquals(sessionId, fields.getJSONObject("mesh").getString("sessionId"))
                    assertEquals(2, fields.getJSONArray("relayAllowlist").length())
                    assertEquals(ownerStamp, fields.getString("meshOwner"))
                    healthCalls.incrementAndGet()
                    entered.complete(Unit)
                    check(release.await(5, TimeUnit.SECONDS)) { "Synthetic health request did not complete" }
                    check(!retired.get()) { "The captured native owner was retired before transport admission" }
                    transportCalls.incrementAndGet()
                    JSONObject().put("connected", true).put("retryable", false).put("reason", "ready")
                }
                "meshNetworkChanged" -> {
                    assertNull(captured)
                    assertFalse(fields.has("mesh"))
                    assertFalse(fields.has("deviceSeed"))
                    pathCalls.incrementAndGet()
                    JSONObject().put("notified", 1)
                }
                "androidSignOut" -> {
                    assertFalse(fields.has("meshOwner"))
                    retired.set(true)
                    JSONObject().put("localCleanupComplete", true)
                        .put("playbackReleaseComplete", true).put("serverRevoked", true)
                        .put("cleanupResources", resourceJson(emptyList()))
                }
                else -> error("Unexpected operation $operation")
            }
        }
        assertEquals(owner, core.meshRecoveryOwner.value)
        val first = async { runCatching { core.meshWarmConnection(owner) } }
        withTimeout(5_000) { entered.await() }
        first.cancel()
        val waiting = async { runCatching { core.meshWarmConnection(owner) } }
        yield()
        try {
            withTimeout(5_000) {
                core.meshNetworkChanged()
                assertTrue(core.logout().complete)
                assertNull(core.meshRecoveryOwner.value)
            }
            assertEquals(1, pathCalls.get())
            assertEquals("Only one physical health request may occupy recovery admission", 1, healthCalls.get())
        } finally { release.countDown() }
        assertTrue(runCatching { first.await() }.isFailure)
        assertTrue(waiting.await().isFailure)
        assertEquals("Retired account must never start the queued health request", 1, healthCalls.get())
        assertNull(core.account)
        assertNull(store.record.session)
        assertEquals("Only protected active restore may admit", 1, admits.get())
        assertEquals("Queued recovery must retain its first captured owner", 1, ownerLookups.get())
        assertEquals("Retired native ownership cannot reach transport", 0, transportCalls.get())
    }

    @Test fun signOutRetainsTheSameProtectedRevokeUntilAcknowledged() = runBlocking {
        val store = Store(MeshRecord(3, session = session().toString()))
        val accountStore = AccountStore(CleanupState(owner)); var requests = 0
        val core = CoreClient(accountStore, meshStore = store) { operation, fields, captured ->
            if (operation == "meshNativeSession") JSONObject().put("mesh", session()).put("requestId", revokeId)
            else if (operation in setOf("meshSessionAdmit", "meshSessionOwner")) ownerReply(fields)
            else {
                assertEquals("androidSignOut", operation); assertEquals(owner, captured)
                assertEquals(revokeId, fields.getString("requestId"))
                assertFalse(fields.has("meshOwner"))
                JSONObject().put("localCleanupComplete", true).put("playbackReleaseComplete", true)
                    .put("serverRevoked", ++requests > 1).put("cleanupResources", resourceJson(emptyList()))
            }
        }
        assertFalse(core.logout().complete); assertNull(core.account); assertNotNull(store.record.session)
        assertTrue(core.logout().complete); assertNull(store.record.session); assertNull(accountStore.state.owner)
        assertEquals(2, requests)
    }

    @Test fun aMissingCredentialNeverBecomesAnEmptyOrHttpsEligibleAccount() = runBlocking {
        val accountStore = AccountStore(CleanupState(owner))
        val store = Store()
        var calls = 0
        var stopped = false
        val core = CoreClient(accountStore, meshStore = store, stopReaders = { stopped = true }) { _, _, _ ->
            calls++; error("No request may invent the missing credential")
        }
        assertNull(core.account); assertTrue(core.cleanupPending)
        assertTrue(runCatching { core.meshView() }.isFailure)
        assertTrue(runCatching { core.accountRequest("https://other.example", "info") }.isFailure)
        assertTrue(runCatching { core.login("https://other.example", "other", "synthetic") }.isFailure)
        assertEquals(0, calls)
        assertTrue(runCatching { core.logout() }.isFailure)
        assertTrue(stopped); assertEquals(owner, accountStore.state.owner)
        assertTrue(accountStore.state.pending); assertEquals(MeshRecord(), store.record)
    }

    @Test fun anotherStoredSessionCannotEraseTheCompletedRecoveryJournal() = runBlocking {
        val exact = journal().put("finish", JSONObject().put("signature", "same")).put("completed", true).toString()
        val other = session().put("sessionId", "f".repeat(64)).toString()
        val store = Store(MeshRecord(9, exact, other)); val native = Native()
        val core = CoreClient(AccountStore(CleanupState(owner)), meshStore = store) { operation, fields, _ -> native.call(operation, fields) }
        assertNull(core.account); assertTrue(core.cleanupPending)
        assertTrue(runCatching { core.meshView() }.isFailure)
        assertTrue(runCatching { core.meshResume(attempt) }.isFailure)
        assertTrue(runCatching { core.accountRequest("https://other.example", "info") }.isFailure)
        assertEquals(MeshRecord(9, exact, other), store.record)
        assertTrue(native.sent.isEmpty()); assertEquals(0, store.writes)
    }

    @Test fun restoredMatchingCredentialKeepsItsJournalUntilAuthenticatedVerification() = runBlocking {
        val exact = journal().put("finish", JSONObject().put("signature", "same")).put("completed", true).toString()
        val store = Store(MeshRecord(9, exact)); val native = Native()
        var reads = 0
        lateinit var core: CoreClient
        core = CoreClient(AccountStore(CleanupState(owner)), meshStore = store) { operation, fields, captured ->
            if (operation == "libraries") {
                assertEquals(owner, captured); assertNotNull(store.record.session); assertEquals(exact, store.record.journal)
                assertEquals(ownerStamp, fields.getString("meshOwner"))
                assertEquals(listOf("meshSessionAdmit", "meshSessionOwner"),
                    native.operations.filter { it in setOf("meshSessionAdmit", "meshSessionOwner") }.takeLast(2))
                assertNull("Verification must finish before account publication", core.account)
                if (++reads == 1) error("Synthetic authenticated read interruption")
                JSONObject().put("Items", org.json.JSONArray())
            } else native.call(operation, fields)
        }
        assertNull(core.account); assertTrue(core.cleanupPending)
        assertTrue(runCatching { core.meshResume(attempt) }.isFailure)
        assertEquals(exact, store.record.journal)
        assertNull(core.account); assertNull(core.meshRecoveryOwner.value)
        assertTrue(core.meshAdmissionNeedsRetry)
        assertEquals(sessionId, JSONObject(store.record.session!!).getString("sessionId"))
        assertEquals("connected", core.meshResume(attempt).phase)
        assertEquals(2, reads); assertNull(store.record.journal); assertEquals(owner, core.account)
        assertEquals(owner, core.meshRecoveryOwner.value)
    }

    @Test fun failedActiveRestoreStaysUnpublishedUntilAnExplicitCurrentOwnerRetry() = runBlocking {
        val record = MeshRecord(3, session = session().toString())
        val store = Store(record)
        val accountStore = AccountStore(CleanupState(owner))
        val native = Native()
        var admissions = 0
        var reads = 0
        val core = CoreClient(accountStore, meshStore = store) { operation, fields, captured ->
            when (operation) {
                "meshSessionAdmit" -> {
                    if (++admissions == 1) error("Synthetic local admission failure")
                    ownerReply(fields)
                }
                "items" -> {
                    assertEquals(owner, captured)
                    assertEquals(ownerStamp, fields.getString("meshOwner"))
                    reads++
                    JSONObject()
                }
                else -> native.call(operation, fields)
            }
        }
        assertNull(core.account); assertNull(core.meshRecoveryOwner.value)
        assertTrue(core.meshAdmissionNeedsRetry)
        assertTrue(core.cleanupPending)
        repeat(2) {
            core.meshView()
            assertNull(core.account)
            assertTrue(runCatching { core.call("items") }.isFailure)
            assertTrue(runCatching { core.callOwned(owner, "items") }.isFailure)
        }
        assertTrue(runCatching { core.meshBegin("MC1.replacement", "") }.isFailure)
        assertFalse(native.operations.contains("meshNativeCreate"))
        assertEquals("Presentation refresh cannot readmit a saved grant", 1, admissions)
        assertEquals(record, store.record); assertEquals(0, store.writes)
        assertEquals(CleanupState(owner), accountStore.state); assertEquals(0, accountStore.writes)
        assertEquals(0, reads)
        assertEquals("connected", core.meshResume(null).phase)
        assertEquals(2, admissions)
        assertEquals(owner, core.account); assertEquals(owner, core.meshRecoveryOwner.value)
        assertFalse(core.meshAdmissionNeedsRetry)
        core.callOwned(owner, "items")
        assertEquals(1, reads)
        assertFalse(store.record.json().toString().contains(ownerStamp))
        assertFalse(accountStore.state.json().toString().contains(ownerStamp))
        assertEquals(0, store.writes); assertEquals(0, accountStore.writes)
    }

    @Test fun malformedNativeOwnerResponsesCannotPublishOrRewriteProtectedCustody() = runBlocking {
        val replies = listOf(
            JSONObject().put("owner", "short"),
            JSONObject().put("owner", "A".repeat(64)),
            JSONObject().put("owner", ownerStamp).put("generation", 1),
            JSONObject().put("owner", JSONObject.NULL)
        )
        for (reply in replies) {
            val record = MeshRecord(3, session = session().toString())
            val store = Store(record)
            val accountStore = AccountStore(CleanupState(owner))
            val native = Native()
            var admissions = 0
            val core = CoreClient(accountStore, meshStore = store) { operation, fields, _ ->
                if (operation == "meshSessionAdmit") { admissions++; reply } else native.call(operation, fields)
            }
            assertNull(core.account); assertNull(core.meshRecoveryOwner.value)
            assertTrue(core.meshAdmissionNeedsRetry)
            assertTrue(runCatching { core.callOwned(owner, "items") }.isFailure)
            assertTrue(runCatching { core.meshResume(null) }.isFailure)
            assertEquals(2, admissions)
            assertNull(core.account); assertNull(core.meshRecoveryOwner.value)
            assertEquals(record, store.record); assertEquals(0, store.writes)
            assertEquals(CleanupState(owner), accountStore.state); assertEquals(0, accountStore.writes)
            assertFalse(native.operations.contains("meshSessionOwner"))
        }
    }

    @Test fun failedOwnerLookupRetiresPublicationBeforePlaybackIntentAndCannotSilentlyReadmit() = runBlocking {
        val store = Store(MeshRecord(3, session = session().toString()))
        val accountStore = AccountStore(CleanupState(owner))
        val native = Native()
        var retired = false
        var admissions = 0
        var lookups = 0
        var ordinary = 0
        val core = CoreClient(accountStore, meshStore = store) { operation, fields, _ ->
            when (operation) {
                "meshSessionAdmit" -> {
                    admissions++
                    check(!retired) { "A retired native grant cannot be readmitted" }
                    ownerReply(fields)
                }
                "meshSessionOwner" -> {
                    lookups++
                    check(!retired) { "The native connection owner was retired" }
                    ownerReply(fields)
                }
                "playback", "items" -> { ordinary++; error("A retired owner cannot reach ordinary dispatch") }
                else -> native.call(operation, fields)
            }
        }
        assertEquals(owner, core.account)
        retired = true
        assertTrue(runCatching { core.callOwned(owner, "playback", JSONObject().put("itemId", "movie")) }.isFailure)
        assertNull(core.account); assertNull(core.meshRecoveryOwner.value)
        assertTrue(core.meshAdmissionNeedsRetry)
        assertEquals(1, lookups); assertEquals(1, admissions)
        assertEquals("Owner lookup must precede durable playback intent", 0, accountStore.writes)
        assertEquals(CleanupState(owner), accountStore.state)
        assertTrue(runCatching { core.call("items") }.isFailure)
        assertTrue(runCatching { core.callOwned(owner, "items") }.isFailure)
        core.meshView()
        assertEquals(1, admissions); assertEquals(1, lookups); assertEquals(0, ordinary)
        assertTrue(runCatching { core.meshResume(null) }.isFailure)
        assertEquals("An explicit retry still obeys the native tombstone", 2, admissions)
        assertNull(core.account); assertNull(core.meshRecoveryOwner.value)
        assertEquals(0, ordinary); assertEquals(0, store.writes); assertEquals(0, accountStore.writes)
    }

    @Test fun issuedGrantKeepsItsExactFinishWhenAdmissionFailsBeforeVerification() = runBlocking {
        val exact = journal().put("finish", JSONObject().put("signature", "issued-exact-signature"))
            .put("completed", true).toString()
        val store = Store(MeshRecord(9, exact))
        val accountStore = AccountStore(CleanupState())
        val native = Native()
        val operations = mutableListOf<String>()
        var admissions = 0
        var verified = 0
        lateinit var core: CoreClient
        core = CoreClient(accountStore, meshStore = store) { operation, fields, captured ->
            operations += operation
            when (operation) {
                "meshSessionAdmit" -> {
                    if (++admissions == 1) error("Synthetic local admission failure")
                    ownerReply(fields)
                }
                "libraries" -> {
                    assertEquals(owner, captured)
                    assertEquals(ownerStamp, fields.getString("meshOwner"))
                    assertNull(core.account); assertNull(core.meshRecoveryOwner.value)
                    assertEquals(0, accountStore.writes)
                    assertEquals(listOf("meshSessionAdmit", "meshSessionOwner", "libraries"),
                        operations.filter { it in setOf("meshSessionAdmit", "meshSessionOwner", "libraries") }.takeLast(3))
                    verified++
                    JSONObject().put("Items", org.json.JSONArray())
                }
                else -> native.call(operation, fields)
            }
        }
        assertTrue(runCatching { core.meshResume(attempt) }.isFailure)
        assertEquals(exact, store.record.journal)
        assertEquals(session().toString(), store.record.session)
        assertNull(core.account); assertNull(core.meshRecoveryOwner.value)
        assertTrue(core.meshAdmissionNeedsRetry)
        assertEquals(1, admissions); assertEquals(0, verified)
        assertEquals(CleanupState(), accountStore.state); assertEquals(0, accountStore.writes)
        assertTrue(native.sent.isEmpty())
        assertEquals("connected", core.meshResume(attempt).phase)
        assertEquals(2, admissions); assertEquals(1, verified)
        assertNull(store.record.journal)
        assertEquals(owner, accountStore.state.owner)
        assertEquals(owner, core.account); assertEquals(owner, core.meshRecoveryOwner.value)
        assertFalse(core.meshAdmissionNeedsRetry)
        assertTrue(native.sent.isEmpty())
        assertFalse(native.operations.contains("meshNativeCredential"))
        assertFalse(store.record.json().toString().contains(ownerStamp))
        assertFalse(accountStore.state.json().toString().contains(ownerStamp))
    }

    @Test fun pendingNativeCleanupRestartsThroughItsReceiptWithoutAnyAccountAdmission() = runBlocking {
        val resource = CleanupResource("owned-proxy", "owned-playback", "Transcode", "owned-live",
            encodingReleased = true, liveClosed = false)
        val initial = CleanupState(owner, pending = true, resources = listOf(resource),
            report = SignOutReport(true, false, false))
        val accountStore = AccountStore(initial)
        val record = MeshRecord(3, session = session().toString())
        val store = Store(record)
        val native = Native()
        val operations = mutableListOf<String>()
        var stopped = 0
        val core = CoreClient(accountStore, meshStore = store, stopReaders = { stopped++ }) { operation, fields, captured ->
            operations += operation
            when (operation) {
                "androidSignOut" -> {
                    assertEquals(owner, captured)
                    assertFalse(fields.has("meshOwner"))
                    assertEquals(revokeId, fields.getString("requestId"))
                    assertEquals(sessionId, fields.getJSONObject("mesh").getString("sessionId"))
                    assertEquals(listOf(resource), readResources(fields.getJSONObject("cleanupResources")))
                    assertFalse(fields.getBoolean("cleanupServerRevoked"))
                    JSONObject().put("localCleanupComplete", true).put("playbackReleaseComplete", true)
                        .put("serverRevoked", true).put("cleanupResources", resourceJson(emptyList()))
                }
                "meshNativeSession" -> native.call(operation, fields)
                else -> error("Pending cleanup cannot admit or use ordinary account authority: $operation")
            }
        }
        assertNull(core.account); assertNull(core.meshRecoveryOwner.value)
        assertTrue(core.cleanupPending); assertFalse(core.meshAdmissionNeedsRetry)
        assertTrue(runCatching { core.meshResume(null) }.isFailure)
        assertTrue(runCatching { core.meshBegin("MC1.other", "") }.isFailure)
        assertTrue(runCatching { core.callOwned(null, "items") }.isFailure)
        assertTrue(operations.isEmpty())
        assertEquals(initial, accountStore.state); assertEquals(0, accountStore.writes)
        assertEquals(record, store.record); assertEquals(0, store.writes)
        assertTrue(core.logout().complete)
        assertEquals(1, stopped)
        assertEquals(1, operations.count { it == "androidSignOut" })
        assertFalse(operations.any { it in setOf("meshSessionAdmit", "meshSessionOwner") })
        assertNull(accountStore.state.owner); assertNull(store.record.session)
        assertFalse(core.cleanupPending); assertFalse(core.meshAdmissionNeedsRetry)
    }

    @Test fun failedDescriptorRetirementKeepsRawCustodyAndRetriesCleanupAfterRestartWithoutReadmission() = runBlocking {
        val store = Store(MeshRecord(3, session = session().toString())).apply { failWrite = 1 }
        val accountStore = AccountStore(CleanupState(owner))
        val native = Native()
        var admissions = 0
        var cleanupCalls = 0
        var retired = false
        val exchange: (String, JSONObject, Account?) -> JSONObject = { operation, fields, captured ->
            when (operation) {
                "meshSessionAdmit" -> {
                    admissions++
                    check(!retired) { "A retired account must never be admitted to finish cleanup" }
                    ownerReply(fields)
                }
                "androidSignOut" -> {
                    assertEquals(owner, captured)
                    assertFalse(fields.has("meshOwner"))
                    assertEquals(revokeId, fields.getString("requestId"))
                    assertEquals(sessionId, fields.getJSONObject("mesh").getString("sessionId"))
                    retired = true; cleanupCalls++
                    JSONObject().put("localCleanupComplete", true).put("playbackReleaseComplete", true)
                        .put("serverRevoked", true).put("cleanupResources", resourceJson(emptyList()))
                }
                "meshNativeSession" -> native.call(operation, fields)
                else -> error("Unexpected cleanup operation $operation")
            }
        }
        val first = CoreClient(accountStore, meshStore = store, exchange = exchange)
        val report = first.logout()
        assertFalse(report.complete); assertFalse(report.protectedStateComplete)
        assertTrue(report.serverRevoked)
        assertNull(accountStore.state.owner)
        assertEquals(session().toString(), store.record.session)
        assertNull(first.account)
        val restarted = CoreClient(accountStore, meshStore = store, exchange = exchange)
        assertNull(restarted.account); assertNull(restarted.meshRecoveryOwner.value)
        assertTrue(restarted.cleanupPending)
        assertFalse(restarted.meshAdmissionNeedsRetry)
        assertEquals(1, admissions); assertEquals(1, cleanupCalls)
        assertTrue(runCatching { restarted.meshBegin("MC1.other", "") }.isFailure)
        assertTrue(restarted.logout().complete)
        assertEquals(1, admissions); assertEquals(2, cleanupCalls)
        assertNull(accountStore.state.owner); assertNull(store.record.session)
        assertFalse(restarted.cleanupPending)
    }

    @Test fun cancelingAnUnactivatedGrantRetiresOnlyItsMatchingCredentialAtomically() {
        val exact = journal().put("finish", JSONObject().put("signature", "same")).put("completed", true)
            .put("completion", JSONObject().put("kind", "session").put("id", sessionId).put("userId", owner.userId)).toString()
        val store = Store(MeshRecord(9, exact, session().toString())); val native = Native()
        val coordinator = fixtureMeshCoordinator(store, native::call, { error("Canceled authority must never activate") }, { null })
        assertEquals("empty", coordinator.advance("discard", attempt).phase)
        assertNull(store.record.journal); assertNull(store.record.session)
        assertEquals(11L, store.record.revision)
        assertTrue(native.sent.isEmpty())

        val other = session().put("serverAddress", JSONObject().put("pin", "another-protected-server")).toString()
        val conflict = Store(MeshRecord(14, exact, other)); val anotherNative = Native()
        val refused = fixtureMeshCoordinator(conflict, anotherNative::call, { error("No activation") }, { null })
        assertTrue(runCatching { refused.advance("discard", attempt) }.isFailure)
        assertEquals(other, conflict.record.session)
        assertTrue(JSONObject(conflict.record.journal!!).getBoolean("discardRequested"))
        assertTrue(JSONObject(conflict.record.journal!!).getBoolean("completed"))
        assertEquals(15L, conflict.record.revision)
    }
}
