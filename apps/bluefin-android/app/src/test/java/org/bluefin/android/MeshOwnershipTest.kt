package org.bluefin.android

import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import javax.crypto.KeyGenerator

/** Storage/effect seam tests; Rust owns the actual protocol transition validation. */
class MeshOwnershipTest {
    private val attempt = "a".repeat(64)
    private val sessionId = "b".repeat(64)
    private val revokeId = "c".repeat(64)
    private val owner = Account("https://accounts.example", "owner-a", "", "mesh-" + "d".repeat(64), sessionId)
    private fun session() = JSONObject().put("apiOrigin", owner.server).put("userId", owner.userId)
        .put("deviceId", owner.deviceId).put("sessionId", sessionId).put("deviceSeed", "e".repeat(64))
        .put("revokeRequestId", revokeId).put("serverAddress", JSONObject().put("pin", "fixture"))
    private fun journal(id: String = attempt) = JSONObject().put("attemptId", id).put("discardRequested", false)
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
        val coordinator = MeshCoordinator(store, native::call, { error("No activation") }, { null })
        assertTrue(runCatching { coordinator.begin("synthetic", "") }.isFailure)
        assertEquals(listOf("meshNativeCreate"), native.operations)
        assertNull(store.record.journal)
    }

    @Test fun aPreparedFinishMustBeDurableBeforeAnySubmission() {
        val store = Store(MeshRecord(1, journal().toString())).apply { failWrite = 1 }; val native = Native()
        val coordinator = MeshCoordinator(store, native::call, { error("No activation") }, { null })
        assertTrue(runCatching { coordinator.advance("proceed", attempt) }.isFailure)
        assertTrue(native.sent.isEmpty())
        assertFalse(JSONObject(store.record.journal!!).has("finish"))
    }

    @Test fun restartReplaysTheExactFinishAfterALostReply() {
        val store = Store(MeshRecord(1, journal().toString())); val native = Native().apply { loseFinish = true }
        var active: Account? = null
        val first = MeshCoordinator(store, native::call, { active = it }, { active })
        assertTrue(runCatching { first.advance("proceed", attempt) }.isFailure)
        assertNull(active)
        val exact = JSONObject(store.record.journal!!).getJSONObject("finish").toString()
        assertEquals(listOf(exact), native.sent)
        val restarted = MeshCoordinator(store, native::call, { active = it }, { active })
        assertEquals("connected", restarted.advance("resume", attempt).phase)
        assertEquals(listOf(exact, exact), native.sent)
        assertEquals(owner, active); assertNull(store.record.journal); assertNotNull(store.record.session)
    }

    @Test fun aLostCompletionCommitCannotActivateAndKeepsRecoveryAuthority() {
        val store = Store(MeshRecord(1, journal().toString())).apply { failWrite = 2 }; val native = Native()
        var activations = 0
        val coordinator = MeshCoordinator(store, native::call, { activations++ }, { null })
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
        val stale = MeshCoordinator(store, native::call, { error("No activation") }, { null })
        assertTrue(runCatching { stale.advance("proceed", attempt) }.isFailure)
        assertTrue(native.sent.isEmpty()); assertEquals(replacement, store.record.journal)
        assertTrue(runCatching { stale.advance("discard", attempt) }.isFailure)
        assertEquals(replacement, store.record.journal)
    }

    @Test fun restartAfterActivationVerifiesCustodyBeforeClearingItsCompletedJournal() {
        val saved = journal().put("finish", JSONObject().put("signature", "same")).put("completed", true)
        val store = Store(MeshRecord(8, saved.toString(), session().toString())); val native = Native()
        var verified = 0
        val coordinator = MeshCoordinator(store, native::call, { assertEquals(owner, it); verified++ }, { owner })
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

    private class AccountStore(initial: CleanupState) : CleanupStore {
        var state = initial; var interrupted = false
        override fun load() = if (interrupted) state.copy(pending = true) else state
        override fun begin() { interrupted = true }
        override fun write(state: CleanupState) { this.state = CleanupState.parse(state.json().toString()) }
        override fun end() { interrupted = false }
    }

    @Test fun protectedMeshInjectionDropsBearerAndLegacyRouteAndRejectsUiAuthority() = runBlocking {
        val store = Store(MeshRecord(3, session = session().toString()))
        val core = CoreClient(AccountStore(CleanupState(owner)), meshStore = store) { operation, fields, captured ->
            if (operation == "meshNativeSession") JSONObject().put("mesh", session()).put("requestId", revokeId)
            else {
                assertEquals("items", operation); assertEquals(owner, captured)
                assertFalse(fields.has("token")); assertFalse(fields.has("iroh"))
                assertEquals(sessionId, fields.getJSONObject("mesh").getString("sessionId"))
                assertEquals(2, fields.getJSONArray("relayAllowlist").length())
                JSONObject()
            }
        }
        core.callOwned(owner, "items", JSONObject().put("iroh", JSONObject().put("peerId", "untrusted")))
        for (field in listOf("mesh", "meshSessionId", "deviceSeed", "requestId", "relayAllowlist", "apiOrigin")) {
            assertTrue(runCatching { core.callOwned(owner, "items", JSONObject().put(field, "replacement")) }.isFailure)
        }
        assertTrue(runCatching { core.callOwned(owner, "meshRevoke") }.isFailure)
        assertTrue(owner.token.isEmpty()); assertNotEquals(owner.scope, owner.copy(meshSessionId = "f".repeat(64)).scope)
    }

    @Test fun signOutRetainsTheSameProtectedRevokeUntilAcknowledged() = runBlocking {
        val store = Store(MeshRecord(3, session = session().toString()))
        val accountStore = AccountStore(CleanupState(owner)); var requests = 0
        val core = CoreClient(accountStore, meshStore = store) { operation, fields, captured ->
            if (operation == "meshNativeSession") JSONObject().put("mesh", session()).put("requestId", revokeId)
            else {
                assertEquals("androidSignOut", operation); assertEquals(owner, captured)
                assertEquals(revokeId, fields.getString("requestId"))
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
        val core = CoreClient(AccountStore(CleanupState(owner)), meshStore = store) { operation, fields, captured ->
            if (operation == "libraries") {
                assertEquals(owner, captured); assertNotNull(store.record.session); assertEquals(exact, store.record.journal)
                if (++reads == 1) error("Synthetic authenticated read interruption")
                JSONObject().put("Items", org.json.JSONArray())
            } else native.call(operation, fields)
        }
        assertNull(core.account); assertTrue(core.cleanupPending)
        assertTrue(runCatching { core.meshResume(attempt) }.isFailure)
        assertEquals(exact, store.record.journal)
        assertEquals(sessionId, JSONObject(store.record.session!!).getString("sessionId"))
        assertEquals("connected", core.meshResume(attempt).phase)
        assertEquals(2, reads); assertNull(store.record.journal); assertEquals(owner, core.account)
    }

    @Test fun cancelingAnUnactivatedGrantRetiresOnlyItsMatchingCredentialAtomically() {
        val exact = journal().put("finish", JSONObject().put("signature", "same")).put("completed", true).toString()
        val store = Store(MeshRecord(9, exact, session().toString())); val native = Native()
        val coordinator = MeshCoordinator(store, native::call, { error("Canceled authority must never activate") }, { null })
        assertEquals("empty", coordinator.advance("discard", attempt).phase)
        assertNull(store.record.journal); assertNull(store.record.session)
        assertEquals(11L, store.record.revision)
        assertTrue(native.sent.isEmpty())

        val other = session().put("serverAddress", JSONObject().put("pin", "another-protected-server")).toString()
        val conflict = Store(MeshRecord(14, exact, other)); val anotherNative = Native()
        val refused = MeshCoordinator(conflict, anotherNative::call, { error("No activation") }, { null })
        assertTrue(runCatching { refused.advance("discard", attempt) }.isFailure)
        assertEquals(other, conflict.record.session)
        assertTrue(JSONObject(conflict.record.journal!!).getBoolean("discardRequested"))
        assertTrue(JSONObject(conflict.record.journal!!).getBoolean("completed"))
        assertEquals(15L, conflict.record.revision)
    }
}
