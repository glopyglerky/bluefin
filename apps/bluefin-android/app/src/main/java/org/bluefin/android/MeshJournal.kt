package org.bluefin.android

import org.json.JSONObject

/** Nonsecret presentation. Device keys and prepared requests never enter UI state. */
data class MeshView(val revision: Long, val attemptId: String?, val phase: String,
    val message: String, val browserUrl: String? = null, val passkey: MeshPasskeyOptions? = null,
    val needsFinishRetry: Boolean = false, val passkeyReset: Boolean = false,
    val deviceRequest: MeshDeviceRequest? = null, val deviceEnrollment: Boolean = false) {
    val pending get() = attemptId != null
}

/** Public approval request; the seed and exact enrollment stay in protected storage. */
data class MeshDeviceRequest(val code: String, val label: String, val expiresAt: Long, val state: String) {
    companion object {
        fun parse(value: JSONObject): MeshDeviceRequest {
            val code = value.getString("code")
            require(code.startsWith("BR2-") && code.toByteArray(Charsets.UTF_8).size <= 2_048)
            require(value.getBoolean("automaticReturn"))
            val label = value.getString("deviceLabel")
            require(label.isNotBlank() && label.toByteArray(Charsets.UTF_8).size <= 128 && label.none { it.isISOControl() })
            val state = value.getString("state")
            require(state in setOf("waiting", "received", "persisted", "acknowledged", "expired", "cancelled"))
            return MeshDeviceRequest(code, label, value.getLong("expiresAtUnixMs").also { require(it > 0) }, state)
        }
    }
}

/** Immutable encoded records prevent an adapter from mutating an observed CAS value. */
internal data class MeshRecord(val revision: Long = 0, val journal: String? = null, val session: String? = null) {
    fun json() = JSONObject().put("version", 1).put("revision", revision)
        .put("journal", journal?.let(::JSONObject) ?: JSONObject.NULL)
        .put("session", session?.let(::JSONObject) ?: JSONObject.NULL)
    companion object {
        const val MAX_BYTES = 256 * 1024
        fun parse(encoded: String): MeshRecord {
            require(encoded.toByteArray(Charsets.UTF_8).size <= MAX_BYTES) { "Protected connection state is too large." }
            val value = JSONObject(encoded)
            require(value.keys().asSequence().toSet() == setOf("version", "revision", "journal", "session") && value.get("version") == 1)
            val revision = value.getLong("revision")
            require(revision >= 0 && (value.get("revision") is Int || value.get("revision") is Long))
            fun record(name: String): String? {
                if (value.isNull(name)) return null
                return value.getJSONObject(name).toString()
            }
            return MeshRecord(revision, record("journal"), record("session"))
        }
    }
}

internal interface MeshStore {
    fun load(): MeshRecord
    /** Persist the next revision, including empty tombstones; reject a stale writer. */
    fun compareAndSet(expectedRevision: Long, journal: String?, session: String?): MeshRecord
}

/** One CoreClient operation owns this adapter until native work and persistence finish. */
internal class MeshCoordinator(private val store: MeshStore,
    private val request: (String, JSONObject) -> JSONObject,
    private val activate: (Account) -> Unit,
    private val active: () -> Account?,
    private val installationSeed: () -> String = { error("Protected Bluefin identity storage is unavailable.") }) {
    @Volatile private var record = MeshRecord()
    @Volatile var storageFailed = false; private set
    init { try { record = store.load() } catch (_: Exception) { storageFailed = true } }

    val hasPending get() = record.journal != null
    val hasStoredSession get() = record.session != null
    val pendingOrUnavailable get() = storageFailed || hasPending || hasStoredSession
    val orphaned get() = record.session != null && record.journal == null && active()?.meshSessionId != sessionId()
    fun sessionId(): String? = record.session?.let { JSONObject(it).optString("sessionId").takeIf(String::isNotEmpty) }
    fun authenticationReady(owner: Account?): Boolean = !storageFailed && (owner?.meshSessionId == null ||
        runCatching { record.session?.let { sessionAccount(JSONObject(it)) } == owner }.getOrDefault(false))

    private fun reload() {
        try { record = store.load(); storageFailed = false }
        catch (failure: Exception) { storageFailed = true; throw IllegalStateException("Protected connection storage is unavailable. Keep this installation signed out and retry.", failure) }
    }

    private fun save(journal: String? = record.journal, session: String? = record.session) {
        try { record = store.compareAndSet(record.revision, journal, session); storageFailed = false }
        catch (failure: Exception) {
            // A failed or stale write never authorizes its following network effect.
            storageFailed = true
            throw IllegalStateException("The saved connection changed or could not be stored. Reload it before continuing.", failure)
        }
    }

    private fun inspected(): JSONObject = request("meshNativeInspect", JSONObject()
        .put("journal", record.journal?.let(::JSONObject) ?: JSONObject.NULL))

    private fun view(result: JSONObject): MeshView {
        val value = result.getJSONObject("view")
        return MeshView(record.revision, value.optString("attemptId").takeIf { it.isNotEmpty() && it != "null" },
            value.getString("phase"), value.optString("message"), value.optString("browserUrl").takeIf { it.isNotEmpty() && it != "null" },
            value.optJSONObject("passkey")?.let { MeshPasskeyOptions.parse(it) }, value.optBoolean("needsFinishRetry"),
            deviceRequest = value.optJSONObject("deviceRequest")?.let(MeshDeviceRequest::parse),
            deviceEnrollment = value.optBoolean("deviceEnrollment"))
    }

    fun view(): MeshView {
        reload()
        val owner = active()
        check(owner?.meshSessionId == null || authenticationReady(owner)) {
            "The active account has no matching protected device credential. Keep its recovery state and retry connection recovery or sign-out."
        }
        if (record.journal == null && active()?.meshSessionId == sessionId() && sessionId() != null) {
            return MeshView(record.revision, null, "connected", "Connected securely to your library.")
        }
        return view(inspected())
    }

    fun begin(code: String, accountName: String): MeshView {
        reload()
        check(!pendingOrUnavailable && active() == null) { "Resume or disconnect the saved connection first." }
        val created = request("meshNativeCreate", identityFields().put("code", code).put("accountName", accountName))
        save(journal = created.getJSONObject("journal").toString())
        return advance("resume", null)
    }

    private fun identityFields(): JSONObject = JSONObject().put("deviceSeed", installationSeed())
        .put("deviceLabel", "Bluefin Android")

    fun requestAccess(): MeshView {
        reload()
        check(!pendingOrUnavailable && active() == null) { "Resume or disconnect the saved connection first." }
        val created = request("meshNativeRequestAccess", identityFields())
        save(journal = created.getJSONObject("journal").toString())
        return advance("resume", null)
    }

    fun requestQr(attemptId: String, dark: Boolean): ByteArray {
        reload()
        val current = inspected().getJSONObject("view")
        check(current.optString("attemptId") == attemptId && current.optString("phase") == "device_approval") {
            "This device request is no longer current."
        }
        val preview = MeshDeviceRequest.parse(current.getJSONObject("deviceRequest"))
        check(preview.expiresAt > System.currentTimeMillis()) { "This device request expired." }
        val encoded = request("bluefinQr", JSONObject().put("text", "bluefin://connect/" + preview.code)
            .put("appearance", if (dark) "dark" else "light")).getString("pngBase64")
        require(encoded.length <= (1024 * 1024 + 2) / 3 * 4) { "The device request image is too large." }
        return java.util.Base64.getDecoder().decode(encoded).also { require(it.size <= 1024 * 1024) }
    }

    fun advance(action: String, attemptId: String?, callback: String? = null): MeshView {
        reload()
        if (record.journal == null) {
            check(callback == null && action == "resume") { "There is no saved connection to resume." }
            return view()
        }
        val initial = inspected()
        if (attemptId != null) check(initial.getJSONObject("view").getString("attemptId") == attemptId) { "This connection view is no longer current." }
        if (active() != null) {
            check(action == "resume" && callback == null) { "Use Sign out to disconnect the active account." }
            val settled = initial.optJSONObject("session") ?: error("Another account is active.")
            val owner = sessionAccount(settled)
            check(active() == owner) { "Another account is active." }
            // A matching session ID alone is not custody. Validate the complete
            // seed-derived identity and preserve conflicting stored credentials.
            restoreForOwner(owner)
            activate(owner)
            save(journal = null)
            return MeshView(record.revision, null, "connected", "Connected securely to your library.")
        }
        var operation = if (callback != null) "meshNativeCallback" else "meshNativeStep"
        var nextAction = action
        var passkeyReset = false
        repeat(6) {
            val fields = JSONObject().put("journal", JSONObject(record.journal ?: error("Missing saved attempt")))
                .put("action", nextAction)
            if (callback != null && operation == "meshNativeCallback") fields.put("callback", callback)
            val result = request(operation, fields)
            val previous = fields.getJSONObject("journal")
            val again = result.get("again") as? Boolean ?: error("Invalid connection transition.")
            val next = view(result)
            val journal = when (val value = result.get("journal")) {
                is JSONObject -> value
                JSONObject.NULL -> null
                else -> error("Invalid connection transition.")
            }
            val session = if (result.isNull("session")) null else result.getJSONObject("session")
            val retired = if (result.isNull("retiredSession")) null else result.getJSONObject("retiredSession")
            if (journal == null) {
                check(!again && next.phase == "empty" && !next.pending && next.passkey == null &&
                    !next.needsFinishRetry && session == null && (previous.isNull("completion") || retired != null)) {
                    "Invalid completed connection transition. Keep the saved attempt."
                }
            }
            val enrollmentRejected = verifiedEnrollmentRejection(result, previous)
            if (previous.optBoolean("deviceEnrollment") && previous.isNull("completion") && journal == null)
                check(enrollmentRejected) { "Keep the exact device enrollment until its outcome is verified." }
            val rejected = verifiedFinishRejection(result, previous)
            // Save each validated transition before another native effect.
            if (!previous.isNull("finish") && previous.isNull("completion") && previous.isNull("signupHandle") && !rejected) {
                check(journal?.optJSONObject("finish")?.toString() ==
                    previous.getJSONObject("finish").toString()) {
                    "The connection outcome is unconfirmed. Keep the exact saved request."
                }
            }
            var retainedSession = record.session
            if (retired != null) {
                check(journal == null) { "Invalid revocation completion." }
                val acknowledged = request("meshNativeSession", JSONObject().put("session", retired))
                retainedSession?.let { saved ->
                    val current = request("meshNativeSession", JSONObject().put("session", JSONObject(saved)))
                    check(current.toString() == acknowledged.toString()) { "A different protected credential still owns this device. Keep both recovery records." }
                    retainedSession = null
                }
            }
            save(journal = journal?.toString(), session = retainedSession)
            passkeyReset = passkeyReset || rejected && journal != null
            if (session != null && !checkNotNull(journal).getBoolean("discardRequested")) {
                request("meshNativeSession", JSONObject().put("session", session))
                save(session = session.toString())
                val owner = sessionAccount(session)
                activate(owner)
                save(journal = null)
                return MeshView(record.revision, null, "connected", "Connected securely to your library.")
            }
            if (!again) {
                return next.copy(revision = record.revision,
                    passkeyReset = passkeyReset && next.phase == "passkey" && !next.needsFinishRetry)
            }
            operation = "meshNativeStep"
            nextAction = "resume"
        }
        error("The connection needs another explicit retry.")
    }

    private fun verifiedEnrollmentRejection(result: JSONObject, previous: JSONObject): Boolean {
        if (result.isNull("enrollmentRejected")) return false
        val rejected = result.getJSONObject("enrollmentRejected")
        check(previous.optBoolean("deviceEnrollment") && previous.isNull("completion") && record.session == null &&
            result.isNull("journal") && result.isNull("session") && result.isNull("retiredSession") &&
            rejected.getString("kind") == "device_enroll_rejected" &&
            rejected.getString("requestId") == previous.getString("finishRequestId")) {
            "The device enrollment outcome is unconfirmed. Keep its exact saved request."
        }
        val checked = request("meshDeviceEnrollRejectionValidate", JSONObject()
            .put("deviceSeed", previous.getString("deviceSeed"))
            .put("code", previous.getString("code"))
            .put("requestId", previous.getString("finishRequestId"))
            .put("deviceLabel", previous.getString("deviceLabel"))
            .put("rejection", rejected))
        val fields = setOf("kind", "requestId", "requestHash", "invitationId", "deviceFingerprint")
        check(checked.keys().asSequence().toSet() == fields && rejected.keys().asSequence().toSet() == fields &&
            fields.all { checked.getString(it) == rejected.getString(it) }) {
            "The device enrollment rejection does not match its saved request."
        }
        return true
    }

    /** The shared core's no-grant outcome is checked again before its new journal is committed. */
    private fun verifiedFinishRejection(result: JSONObject, previous: JSONObject): Boolean {
        if (result.isNull("finishRejected")) return false
        val rejected = result.getJSONObject("finishRejected")
        val reason = rejected.getString("reason")
        val hash = rejected.getString("requestHash")
        check(rejected.getString("kind") == "finish_rejected" &&
            rejected.getString("requestId") == previous.getString("finishRequestId") &&
            rejected.getString("challengeId") == previous.getJSONObject("begin").getString("challengeId") &&
            hash.matches(Regex("[a-f0-9]{64}")) &&
            reason in setOf("account_changed", "credential_changed", "account_unavailable", "claim_expired") &&
            previous.isNull("completion") && previous.isNull("signupHandle") &&
            record.session == null && result.isNull("session") && result.isNull("retiredSession")) {
            "The connection outcome is unconfirmed. Keep the exact saved request."
        }
        request("meshFinishRejectionValidate", JSONObject()
            .put("request", previous.getJSONObject("finish")).put("result", rejected))
        val next = view(result)
        when (val journal = result.get("journal")) {
            JSONObject.NULL -> check(result.get("again") == false && next.phase == "empty" && !next.pending &&
                next.passkey == null && !next.needsFinishRetry) { "Invalid rejected connection transition." }
            is JSONObject -> check(result.get("again") == true &&
                reason != "account_unavailable" && reason != "claim_expired" &&
                !previous.getBoolean("discardRequested") &&
                next.phase == "passkey" && next.attemptId == previous.getString("beginRequestId") &&
                next.passkey == null && !next.needsFinishRetry &&
                journal.isNull("finish") && journal.isNull("nativePasskeyOptions") &&
                journal.isNull("signupHandle") && journal.isNull("completion") &&
                journal.getString("finishRequestId").matches(Regex("[a-f0-9]{64}")) &&
                journal.getString("finishRequestId") != previous.getString("finishRequestId") &&
                journal.getString("finishRequestId") != previous.getString("beginRequestId") &&
                journal.getString("finishRequestId") != previous.getString("revokeRequestId") &&
                listOf("deviceSeed", "deviceId", "beginRequestId", "revokeRequestId").all {
                    journal.getString(it) == previous.getString(it)
                } &&
                journal.getJSONObject("begin").toString() == previous.getJSONObject("begin").toString()) {
                "Invalid rejected connection transition."
            }
            else -> error("Invalid rejected connection transition.")
        }
        return true
    }

    /** The OS prompt runs outside this owner; every returned credential rechecks exact custody. */
    fun passkeyOptions(attemptId: String, password: String?): MeshView {
        require(password == null || password.toByteArray(Charsets.UTF_8).size <= 512) { "The account password is too long." }
        return passkeyTransition("meshNativePasskeyOptions", attemptId, JSONObject().apply {
            if (password != null) put("password", password)
        })
    }

    fun credential(attemptId: String, revision: Long, credential: String): MeshView {
        require(credential.toByteArray(Charsets.UTF_8).size <= 48 * 1024) { "The passkey response is too large." }
        return passkeyTransition("meshNativeCredential", attemptId, JSONObject().put("credential", JSONObject(credential)), revision)
    }

    private fun passkeyTransition(operation: String, attemptId: String, fields: JSONObject,
        expectedRevision: Long? = null): MeshView {
        reload()
        check(expectedRevision == null || record.revision == expectedRevision) {
            "This passkey request is no longer current. Resume the connection to continue."
        }
        check(active() == null && record.journal != null) { "This connection is no longer awaiting a passkey." }
        val current = inspected().getJSONObject("view")
        check(current.getString("attemptId") == attemptId && current.getString("phase") == "passkey") {
            "This passkey request belongs to an earlier connection."
        }
        fields.put("journal", JSONObject(checkNotNull(record.journal)))
        val result = request(operation, fields)
        val again = result.get("again") as? Boolean ?: error("Invalid connection transition.")
        val next = view(result)
        val journal = when (val value = result.get("journal")) {
            is JSONObject -> value.toString()
            JSONObject.NULL -> {
                // Expired, unsent Options can retire the attempt. A malformed
                // result cannot erase a protected Finish or imply an empty account.
                val previous = JSONObject(checkNotNull(record.journal))
                check(!again && next.phase == "empty" && !next.pending && next.passkey == null &&
                    !next.needsFinishRetry && record.session == null &&
                    previous.isNull("finish") && previous.isNull("signupHandle") && previous.isNull("completion") &&
                    result.isNull("session") && result.isNull("retiredSession")) {
                    "The connection outcome is unconfirmed. Keep the saved attempt and resume it."
                }
                null
            }
            else -> error("Invalid connection transition.")
        }
        // Commit terminal expiration as well as prepared Finish before publishing
        // the view or starting another effect. A failed write retains the old form.
        save(journal = journal)
        return if (again) advance("resume", attemptId) else next.copy(revision = record.revision)
    }

    fun decorate(owner: Account, input: JSONObject) {
        reload()
        val session = record.session?.let(::JSONObject) ?: error("The protected mesh credential is unavailable.")
        check(sessionAccount(session) == owner) { "The protected connection belongs to another account." }
        val checked = request("meshNativeSession", JSONObject().put("session", session))
        input.remove("token"); input.remove("iroh"); input.remove("meshSessionId")
        input.put("mesh", checked.getJSONObject("mesh")).put("requestId", checked.getString("requestId"))
    }

    /** Recover only from a validated, completed journal belonging to this exact account. */
    fun restoreForOwner(owner: Account) {
        reload()
        check(owner.meshSessionId != null)
        val saved = record.session?.let(::JSONObject)
        val completed = if (record.journal != null) inspected().optJSONObject("session") else null
        if (saved != null) {
            check(sessionAccount(saved) == owner) { "A different device connection owns protected storage. Keep both records for recovery." }
            val checked = request("meshNativeSession", JSONObject().put("session", saved))
            if (completed != null) {
                check(sessionAccount(completed) == owner) { "A different completed attempt is pending. Keep both records for recovery." }
                val expected = request("meshNativeSession", JSONObject().put("session", completed))
                check(checked.toString() == expected.toString()) { "The protected credential differs from its completed attempt. Keep both records for recovery." }
            }
            return
        }
        val recovered = completed ?: error("The protected device credential is missing. Keep the account and recovery journal; no new connection can replace them.")
        check(sessionAccount(recovered) == owner) { "The completed attempt belongs to another account. Keep its recovery key." }
        request("meshNativeSession", JSONObject().put("session", recovered))
        save(session = recovered.toString())
    }

    fun passkeyQr(attemptId: String, dark: Boolean): ByteArray {
        reload()
        val current = inspected().getJSONObject("view")
        check(current.optString("attemptId") == attemptId && current.optString("phase") == "passkey") { "This passkey view is no longer current." }
        val url = current.optString("browserUrl").takeIf { it.isNotEmpty() && it != "null" }
            ?: error("Resume the saved request before opening a passkey page.")
        val result = request("bluefinQr", JSONObject().put("text", url).put("appearance", if (dark) "dark" else "light"))
        val encoded = result.getString("pngBase64")
        require(encoded.length <= (1024 * 1024 + 2) / 3 * 4) { "The passkey image is too large." }
        return java.util.Base64.getDecoder().decode(encoded).also { require(it.size <= 1024 * 1024) }
    }

    fun storedAccount(): Account? { reload(); return record.session?.let { sessionAccount(JSONObject(it)) } }

    /** Called only after the account's durable cleanup report confirms completion. */
    fun retire(owner: Account) {
        reload()
        if (record.session == null) return
        check(sessionAccount(JSONObject(record.session!!)) == owner) { "A newer connection owns protected storage." }
        val pending = record.journal?.let { inspected().optJSONObject("session") }
        check(record.journal == null || pending?.optString("sessionId") == owner.meshSessionId) { "A newer connection attempt is pending." }
        save(journal = null, session = null)
    }

    private fun sessionAccount(session: JSONObject) = Account(session.getString("apiOrigin"), session.getString("userId"),
        "", session.getString("deviceId"), session.getString("sessionId")).validate()
}
