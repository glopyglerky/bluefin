package org.bluefin.android

import org.json.JSONObject

/** Nonsecret presentation. Device keys and prepared requests never enter UI state. */
data class MeshView(val revision: Long, val attemptId: String?, val phase: String,
    val message: String, val browserUrl: String? = null) {
    val pending get() = attemptId != null
}

/** Immutable encoded records prevent an adapter from mutating an observed CAS value. */
internal data class MeshRecord(val revision: Long = 0, val journal: String? = null, val session: String? = null) {
    fun json() = JSONObject().put("version", 1).put("revision", revision)
        .put("journal", journal?.let(::JSONObject) ?: JSONObject.NULL)
        .put("session", session?.let(::JSONObject) ?: JSONObject.NULL)
    companion object {
        const val MAX_BYTES = 64 * 1024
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
    private val active: () -> Account?) {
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
            value.getString("phase"), value.optString("message"), value.optString("browserUrl").takeIf { it.isNotEmpty() && it != "null" })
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
        val created = request("meshNativeCreate", JSONObject().put("code", code).put("accountName", accountName))
        save(journal = created.getJSONObject("journal").toString())
        return advance("resume", null)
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
        repeat(6) {
            val fields = JSONObject().put("journal", JSONObject(record.journal ?: error("Missing saved attempt")))
                .put("action", nextAction)
            if (callback != null && operation == "meshNativeCallback") fields.put("callback", callback)
            val result = request(operation, fields)
            // Always save before another effect, including an uncertain Finish,
            // cancellation, approval completion and final revocation tombstone.
            val journal = result.optJSONObject("journal")?.toString()
            var retainedSession = record.session
            result.optJSONObject("retiredSession")?.let { retired ->
                check(journal == null) { "Invalid revocation completion." }
                val acknowledged = request("meshNativeSession", JSONObject().put("session", retired))
                retainedSession?.let { saved ->
                    val current = request("meshNativeSession", JSONObject().put("session", JSONObject(saved)))
                    check(current.toString() == acknowledged.toString()) { "A different protected credential still owns this device. Keep both recovery records." }
                    retainedSession = null
                }
            }
            save(journal = journal, session = retainedSession)
            val session = result.optJSONObject("session")
            if (session != null && !JSONObject(journal ?: error("Missing completed attempt")).getBoolean("discardRequested")) {
                request("meshNativeSession", JSONObject().put("session", session))
                save(session = session.toString())
                val owner = sessionAccount(session)
                activate(owner)
                save(journal = null)
                return MeshView(record.revision, null, "connected", "Connected securely to your library.")
            }
            if (!result.optBoolean("again")) return view(result)
            operation = "meshNativeStep"
            nextAction = "resume"
        }
        error("The connection needs another explicit retry.")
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
