package org.bluefin.android

import org.json.JSONObject
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test
import javax.crypto.KeyGenerator

/** Storage and effect ordering for Bluefin's built-in installation identity. */
class NativeIdentityConnectTest {
    private class Store : MeshStore {
        var record = MeshRecord()
        var writes = 0
        var fail = false
        override fun load() = MeshRecord.parse(record.json().toString())
        override fun compareAndSet(expectedRevision: Long, journal: String?, session: String?): MeshRecord {
            check(!fail) { "Synthetic persistence failure" }
            check(expectedRevision == record.revision)
            writes++
            record = MeshRecord(expectedRevision + 1, journal, session)
            return load()
        }
    }
    private val seed = "1".repeat(64)
    private fun identity(store: Store, created: () -> Unit = {}) =
        MeshInstallationIdentity(store) { created(); JSONObject().put("deviceSeed", seed) }

    @Test fun reopeningTheAppReusesItsSavedIdentity() {
        val store = Store(); var created = 0
        assertEquals(seed, identity(store) { created++ }.seed())
        assertEquals(seed, identity(store) { created++ }.seed())
        assertEquals(1, created); assertEquals(1, store.writes)
    }

    @Test fun corruptSavedKeyNeverGeneratesAReplacement() {
        val store = Store().apply { record = MeshRecord(1, """{"version":1,"deviceSeed":"broken"}""") }
        var created = false
        assertTrue(runCatching { identity(store) { created = true }.seed() }.isFailure)
        assertFalse(created); assertEquals(0, store.writes)
    }

    @Test fun unrelatedAccountStateCannotBecomeAnInstallationKey() {
        val store = Store().apply { record = MeshRecord(1, null, """{"sessionId":"unrelated"}""") }
        var created = false
        assertTrue(runCatching { identity(store) { created = true }.seed() }.isFailure)
        assertFalse(created)
    }

    @Test fun aFailedKeyCommitCannotStartEnrollment() {
        val keys = Store().apply { fail = true }; val account = Store(); val calls = mutableListOf<String>()
        val coordinator = MeshCoordinator(account, { op, _ -> calls += op; error("No native effect allowed") },
            { error("No account may activate") }, { null }, installationSeed = { identity(keys).seed() })
        assertTrue(runCatching { coordinator.begin("MC1-FIXTURE", "") }.isFailure)
        assertTrue(calls.isEmpty()); assertEquals(0, account.writes)
    }

    @Test fun aFailedAccountCommitRetainsTheIndependentlyStoredKey() {
        val keys = Store(); val account = Store().apply { fail = true }; val calls = mutableListOf<String>()
        val coordinator = MeshCoordinator(account, { op, input ->
            calls += op; assertEquals("meshNativeCreate", op); assertEquals(seed, input.getString("deviceSeed"))
            JSONObject().put("journal", JSONObject().put("fixture", true))
        }, { error("No activation") }, { null }, installationSeed = { identity(keys).seed() })
        assertTrue(runCatching { coordinator.begin("MC1-FIXTURE", "") }.isFailure)
        assertEquals(listOf("meshNativeCreate"), calls); assertEquals(seed, identity(keys).seed())
        assertEquals(1, keys.writes)
    }

    private fun reply(journal: JSONObject?, request: Boolean = false): JSONObject {
        val view = JSONObject().put("phase", if (journal == null) "empty" else if (request) "device_approval" else "pairing")
            .put("message", "fixture").put("deviceEnrollment", journal?.optBoolean("deviceEnrollment") ?: false)
        journal?.let { view.put("attemptId", it.getString("beginRequestId")) }
        if (request) view.put("deviceRequest", JSONObject().put("code", "BR2-FIXTURE")
            .put("deviceLabel", "Bluefin Android").put("expiresAtUnixMs", System.currentTimeMillis() + 300_000)
            .put("automaticReturn", true).put("state", "waiting"))
        return JSONObject().put("journal", journal ?: JSONObject.NULL).put("view", view).put("again", false)
            .put("session", JSONObject.NULL).put("retiredSession", JSONObject.NULL)
    }

    private fun journal(enrollment: Boolean) = JSONObject().put("deviceEnrollment", enrollment)
        .put("deviceSeed", seed).put("beginRequestId", "2".repeat(64)).put("finishRequestId", "3".repeat(64))
        .put("code", "MC1-FIXTURE").put("deviceLabel", "Bluefin Android").put("discardRequested", false)
        .put("finish", JSONObject.NULL).put("completion", JSONObject.NULL).put("signupHandle", JSONObject.NULL)

    @Test fun directCodesUseTheStoredKeyAndNeverAskForOsCredentials() {
        val keys = Store(); val account = Store(); val calls = mutableListOf<String>()
        val coordinator = MeshCoordinator(account, { op, input ->
            calls += op
            when (op) {
                "meshNativeCreate" -> {
                    assertEquals(1, keys.writes); assertEquals(seed, input.getString("deviceSeed"))
                    reply(journal(true))
                }
                "meshNativeInspect" -> reply(input.getJSONObject("journal"))
                "meshNativeStep" -> {
                    assertTrue(account.writes > 0); reply(input.getJSONObject("journal"))
                }
                else -> error("Unexpected native call: $op")
            }
        }, { error("No synthetic activation") }, { null }, installationSeed = { identity(keys).seed() })
        val result = coordinator.begin("MC1-FIXTURE", "")
        assertTrue(result.deviceEnrollment); assertNull(result.passkey)
        assertEquals(listOf("meshNativeCreate", "meshNativeInspect", "meshNativeStep"), calls)
    }

    @Test fun aDeviceRequestIsSavedBeforeItsListenerCanAcknowledgeAnything() {
        val keys = Store(); val account = Store(); val calls = mutableListOf<String>()
        val coordinator = MeshCoordinator(account, { op, input ->
            calls += op
            when (op) {
                "meshNativeRequestAccess" -> {
                    assertEquals(1, keys.writes); assertEquals(seed, input.getString("deviceSeed"))
                    reply(journal(false), true)
                }
                "meshNativeInspect" -> reply(input.getJSONObject("journal"), true)
                "meshNativeStep" -> {
                    assertEquals(1, account.writes); reply(input.getJSONObject("journal"), true)
                }
                else -> error("Unexpected native call: $op")
            }
        }, { error("No synthetic activation") }, { null }, installationSeed = { identity(keys).seed() })
        val result = coordinator.requestAccess()
        assertEquals("device_approval", result.phase); assertEquals("BR2-FIXTURE", result.deviceRequest?.code)
        assertEquals(listOf("meshNativeRequestAccess", "meshNativeInspect", "meshNativeStep"), calls)
    }

    @Test fun anUnverifiedNoGrantReplyCannotEraseTheExactEnrollment() {
        val account = Store().apply { record = MeshRecord(1, journal(true).toString()) }
        val original = account.record
        val coordinator = MeshCoordinator(account, { op, input ->
            when (op) {
                "meshNativeInspect" -> reply(input.getJSONObject("journal"))
                "meshNativeStep" -> reply(null).put("enrollmentRejected", JSONObject()
                    .put("kind", "device_enroll_rejected").put("requestId", "3".repeat(64))
                    .put("requestHash", "4".repeat(64)).put("invitationId", "5".repeat(64)).put("deviceFingerprint", "6".repeat(64)))
                "meshDeviceEnrollRejectionValidate" -> {
                    assertEquals(seed, input.getString("deviceSeed"))
                    assertEquals("MC1-FIXTURE", input.getString("code"))
                    assertEquals("3".repeat(64), input.getString("requestId"))
                    JSONObject().put("valid", false)
                }
                else -> error("Unexpected native call")
            }
        }, { error("No activation") }, { null })
        assertTrue(runCatching { coordinator.advance("discard", "2".repeat(64)) }.isFailure)
        assertEquals(original, account.record)
    }

    @Test fun cancellingAnEnrollmentLeavesTheInstallationKeyAvailableForTheNextConnection() {
        val keys = Store(); val key = identity(keys); assertEquals(seed, key.seed())
        val account = Store().apply { record = MeshRecord(1, journal(true).toString()) }
        val coordinator = MeshCoordinator(account, { op, input ->
            when (op) {
                "meshNativeInspect" -> reply(input.getJSONObject("journal"))
                "meshNativeStep" -> reply(null).put("enrollmentRejected", JSONObject()
                    .put("kind", "device_enroll_rejected").put("requestId", "3".repeat(64))
                    .put("requestHash", "4".repeat(64)).put("invitationId", "5".repeat(64)).put("deviceFingerprint", "6".repeat(64)))
                "meshDeviceEnrollRejectionValidate" -> JSONObject(input.getJSONObject("rejection").toString())
                else -> error("Unexpected native call")
            }
        }, { error("No activation") }, { null }, installationSeed = key::seed)
        assertEquals("empty", coordinator.advance("discard", "2".repeat(64)).phase)
        assertNull(account.record.journal); assertEquals(seed, identity(keys).seed()); assertEquals(1, keys.writes)
    }

    @Test fun identityCiphertextsCannotBeOpenedAsAccountOrPeerState() {
        val key = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
        val record = MeshRecord(1, """{"version":1,"deviceSeed":"$seed"}""")
        val encrypted = MeshVaultCodec.seal(record, key, "bluefin-mesh-installation-v1")
        val opened = MeshVaultCodec.open(encrypted, key, "bluefin-mesh-installation-v1")
        assertEquals(record.revision, opened.revision)
        assertNull(opened.session)
        val journal = JSONObject(requireNotNull(opened.journal))
        assertEquals(setOf("version", "deviceSeed"), journal.keys().asSequence().toSet())
        assertEquals(1, journal.get("version"))
        assertEquals(seed, journal.get("deviceSeed"))
        for (domain in listOf("bluefin-mesh-v1", "bluefin-device-links-v1"))
            assertTrue(runCatching { MeshVaultCodec.open(encrypted, key, domain) }.isFailure)
    }
    private class RecoveryPort(var current: MeshView, var failures: Int) : MeshUiPort {
        override val hasAccount = false
        override val account: Account? = null
        val resumes = mutableListOf<String?>()
        override suspend fun meshView() = current
        override suspend fun meshResume(attemptId: String?): MeshView {
            resumes += attemptId
            if (failures-- > 0) error("Synthetic transport outage")
            current = MeshView(current.revision + 1, null, "empty", "Resolved without a grant")
            return current
        }
        override suspend fun meshBegin(code: String, accountName: String): MeshView = error("No new grant")
        override suspend fun meshProceed(attemptId: String): MeshView = error("No legacy continuation")
        override suspend fun meshDiscard(attemptId: String): MeshView = error("No implicit cancellation")
        override suspend fun meshCallback(callback: String): MeshView = error("No browser callback")
        override suspend fun meshPasskeyOptions(attemptId: String, password: String?): MeshView = error("No OS credentials")
        override suspend fun meshCredential(attemptId: String, revision: Long, credential: String): MeshView = error("No OS credentials")
        override suspend fun decodeMeshImage(bytes: ByteArray): String = error("No replacement code")
        override suspend fun meshPasskeyQr(attemptId: String, dark: Boolean): ByteArray = error("No OS credentials")
    }

    @Test fun transientFailureKeepsRetryingTheSameEnrollmentAfterItsReturnQrExpires() = runBlocking {
        val port = RecoveryPort(MeshView(1, "saved-operation", "pairing", "Saved",
            deviceRequest = MeshDeviceRequest("BR2-FIXTURE", "TV", 1, "persisted"), deviceEnrollment = true), 8)
        val ui = MeshConnectionUi(port, MeshIntentInbox()) { error("No synthetic activation") }
        ui.refresh()
        val waits = mutableListOf<Long>()
        ui.recoverEnrollment("saved-operation", wait = { waits += it }, now = { 100 })
        assertEquals(9, port.resumes.size); assertTrue(port.resumes.all { it == "saved-operation" })
        assertTrue(waits.all { it in 1_000..30_000 }); assertEquals(30_000L, waits.last())
        assertEquals("empty", ui.view?.phase)
    }

    @Test fun retiringThePresentationDuringBackoffPreventsAnotherRetry() = runBlocking {
        val port = RecoveryPort(MeshView(1, "saved-operation", "pairing", "Saved", deviceEnrollment = true), 1)
        val ui = MeshConnectionUi(port, MeshIntentInbox()) { error("No activation") }
        ui.refresh(); ui.recoverEnrollment("saved-operation", wait = { ui.detach() })
        assertTrue(port.resumes.isEmpty())
    }

    @Test fun anExpiredRequestWithoutEnrollmentDoesNotMintOrRetry() = runBlocking {
        val port = RecoveryPort(MeshView(1, "saved-operation", "device_approval", "Waiting",
            deviceRequest = MeshDeviceRequest("BR2-FIXTURE", "TV", 1, "waiting")), 0)
        val ui = MeshConnectionUi(port, MeshIntentInbox()) { error("No activation") }
        ui.refresh(); ui.recoverEnrollment("saved-operation", wait = { error("Expired request cannot wait") }, now = { 100 })
        assertTrue(port.resumes.isEmpty())
    }

    @Test fun anAllZeroIdentityIsRetainedAsAnErrorInsteadOfReplaced() {
        val store = Store().apply { record = MeshRecord(1, JSONObject().put("version", 1)
            .put("deviceSeed", "0".repeat(64)).toString()) }
        var created = false
        assertTrue(runCatching { identity(store) { created = true }.seed() }.isFailure)
        assertFalse(created); assertEquals(0, store.writes)
    }

}
