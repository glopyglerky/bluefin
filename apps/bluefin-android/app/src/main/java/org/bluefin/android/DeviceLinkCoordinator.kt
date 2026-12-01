package org.bluefin.android

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.util.Base64
import java.util.UUID

internal data class DeviceLinkReply(val state: String, val peer: DeviceLinkPeer? = null,
    val invitation: DeviceLinkInvite? = null, val replaceable: Boolean = false) {
    companion object {
        fun parse(value: JSONObject, host: Boolean): DeviceLinkReply {
            val state = value.getString("state")
            require(state in if (host) setOf("issued", "used", "expired", "retired", "unavailable", "busy")
                else setOf("prepared", "pending", "confirmed", "expired", "unavailable"))
            val peer = if (value.isNull("peer")) null else DeviceLinkPeer.parse(value.getJSONObject("peer"))
            val invite = if (value.isNull("invitation")) null else DeviceLinkInvite.parse(value.getJSONObject("invitation"))
            val replaceable = if (value.isNull("replaceable")) false else {
                require(value.get("replaceable") is Boolean); value.getBoolean("replaceable")
            }
            require((state in setOf("used", "prepared", "pending", "confirmed")) == (peer != null))
            require((state == "issued") == (invite != null))
            if (state in setOf("issued", "unavailable", "busy")) require(!replaceable)
            return DeviceLinkReply(state, peer, invite, replaceable)
        }
    }
}

internal fun deviceLinkUsesRelays(operation: String) = operation in setOf("meshDeviceLinkIssue",
    "meshDeviceLinkClaimPrepare", "meshDeviceLinkClaimConfirm", "meshDeviceLinkClaimAcknowledge")

internal fun deviceLinkRequestFields(operation: String, fields: JSONObject): JSONObject {
    val required = when (operation) {
        "meshIdentityCreate" -> emptySet()
        "meshInviteDecode" -> setOf("code")
        "meshInviteQr" -> setOf("code", "appearance")
        "meshDeviceLinkIssue", "meshDeviceLinkStatus", "meshDeviceLinkRetire" -> setOf("deviceSeed", "requestId")
        "meshDeviceLinkClaimPrepare", "meshDeviceLinkClaimConfirm", "meshDeviceLinkClaimAcknowledge" ->
            setOf("deviceSeed", "requestId", "code")
        else -> error("Unsupported device link operation.")
    }
    val optional = if (operation == "meshDeviceLinkRetire") setOf("savedPeer") else emptySet()
    val keys = fields.keys().asSequence().toSet()
    require(keys.containsAll(required) && keys.all { it in required || it in optional }) {
        "Device links cannot carry a library account or caller transport settings."
    }
    if ("deviceSeed" in required) require(deviceLinkHex(fields.getString("deviceSeed")))
    if ("requestId" in required) require(deviceLinkRequestId(fields.getString("requestId")))
    if ("code" in required) require(fields.getString("code").let { it.isNotBlank() && meshTextFits(it) && it.none(Char::isISOControl) })
    if ("appearance" in required) require(fields.getString("appearance") in setOf("light", "dark"))
    if ("savedPeer" in keys && !fields.isNull("savedPeer")) DeviceLinkPeer.parse(fields.getJSONObject("savedPeer"))
    return JSONObject(fields.toString())
}

/** Only this small adapter depends on the shared v2 operation spelling. */
internal interface DeviceLinkPort {
    fun identity(): String
    fun inspect(code: String): DeviceLinkInspection
    fun issue(seed: String, requestId: String): DeviceLinkReply
    fun status(seed: String, requestId: String): DeviceLinkReply
    fun retire(seed: String, requestId: String, savedPeer: DeviceLinkPeer?): DeviceLinkReply
    fun claim(seed: String, pending: DeviceLinkIncoming, operation: String): DeviceLinkReply
    fun qr(code: String, dark: Boolean): ByteArray
}

internal class NativeDeviceLinkPort(private val call: (String, JSONObject) -> JSONObject) : DeviceLinkPort {
    override fun identity() = call("meshIdentityCreate", JSONObject()).getString("deviceSeed").also { require(deviceLinkHex(it)) }
    override fun inspect(code: String) = DeviceLinkInspection.parse(call("meshInviteDecode", JSONObject().put("code", code)))
    private fun fields(seed: String, requestId: String) = JSONObject().put("deviceSeed", seed).put("requestId", requestId)
    override fun issue(seed: String, requestId: String) =
        DeviceLinkReply.parse(call("meshDeviceLinkIssue", fields(seed, requestId)), true)
    override fun status(seed: String, requestId: String) =
        DeviceLinkReply.parse(call("meshDeviceLinkStatus", fields(seed, requestId)), true)
    override fun retire(seed: String, requestId: String, savedPeer: DeviceLinkPeer?) =
        DeviceLinkReply.parse(call("meshDeviceLinkRetire", fields(seed, requestId)
            .put("savedPeer", savedPeer?.json() ?: JSONObject.NULL)), true)
    override fun claim(seed: String, pending: DeviceLinkIncoming, operation: String): DeviceLinkReply {
        require(operation in setOf("meshDeviceLinkClaimPrepare", "meshDeviceLinkClaimConfirm", "meshDeviceLinkClaimAcknowledge"))
        return DeviceLinkReply.parse(call(operation, fields(seed, pending.requestId).put("code", pending.code)), false)
    }
    override fun qr(code: String, dark: Boolean): ByteArray {
        val text = call("meshInviteQr", JSONObject().put("code", code)
            .put("appearance", if (dark) "dark" else "light")).getString("pngBase64")
        require(text.length in 1..1_398_104)
        return Base64.getDecoder().decode(text).also { require(it.size in 1..1024 * 1024) }
    }
}

/** Public presentation only. A provisional peer stays inside the encrypted journal. */
internal data class DeviceLinkView(val revision: Long, val invitation: DeviceLinkInvite?,
    val peers: List<DeviceLinkPeer>, val pending: Boolean, val expiredClaim: Boolean = false,
    val notice: String? = null, val music: DevicePeerMusicView = DevicePeerMusicView())

/**
 * The mutex covers native effects and their durable journal transitions. Cancellation
 * can prevent admission, but cannot abandon an acquired effect before its receipt is saved.
 * The v2 transport never grants media access; this is an independent device identity.
 */
internal class DeviceLinkCoordinator(private val ledger: DeviceLinkLedger, private val port: DeviceLinkPort,
    private val clock: () -> Long = System::currentTimeMillis,
    private val requestId: () -> String = { UUID.randomUUID().toString().replace("-", "").lowercase() },
    private val automaticObservation: Boolean = true,
    private val music: DevicePeerMusicResources? = null) {
    private val mutex = Mutex()
    private val observerScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var observation: Job? = null
    private var observationKey: String? = null
    private var record = DeviceLinkSnapshot(0, null)
    private var notice: String? = null

    private fun profile() = checkNotNull(record.profile) { "No device identity is saved." }
    private fun save(next: DeviceLinkProfile) { record = ledger.save(record, next) }
    private fun view(): DeviceLinkView {
        val current = record.profile
        val outgoing = current?.outgoing
        val visible = outgoing?.invite?.takeIf { !outgoing.closing && it.expiresAtUnixMs > clock() }
        return DeviceLinkView(record.revision, visible, current?.peers.orEmpty(),
            outgoing != null || current?.incoming != null, current?.incoming?.expired == true,
            notice ?: if (current?.incoming?.expired == true) "The saved request expired. Clear it before scanning a fresh code." else null,
            music?.view() ?: DevicePeerMusicView())
    }
    private suspend fun <T> owned(work: () -> T): T = mutex.withLock {
        currentCoroutineContext().ensureActive()
        withContext(NonCancellable + Dispatchers.IO) {
            record = ledger.load()
            notice = null
            val result = work()
            observeIfNeeded()
            result
        }
    }
    private fun identity(): DeviceLinkProfile {
        if (record.profile == null) save(DeviceLinkProfile(port.identity()))
        return profile()
    }
    private fun nextRequest(): String = requestId().also { require(deviceLinkRequestId(it)) }

    suspend fun inspect(code: String): DeviceLinkInspection = withContext(Dispatchers.IO) {
        require(meshTextFits(code) && code.isNotBlank())
        port.inspect(code)
    }

    suspend fun refresh(): DeviceLinkView = owned {
        record.profile?.outgoing?.let { updateIssue(port.status(profile().seed, it.requestId)) }
        record.profile?.incoming?.takeIf { !it.expired }?.let { advanceClaim() }
        view()
    }
    suspend fun resume(): DeviceLinkView = refresh()

    suspend fun showCode(): DeviceLinkView = owned {
        var current = identity()
        check(current.incoming == null) { "Finish the saved incoming connection before showing a new code." }
        current.outgoing?.let { outgoing ->
            updateIssue(port.status(current.seed, outgoing.requestId))
            current = profile()
        }
        if (current.outgoing == null) {
            check(current.peers.size < deviceLinkMaximumPeers) { "Remove an old linked device before adding another." }
            val outgoing = DeviceLinkOutgoing(nextRequest())
            save(current.copy(outgoing = outgoing)) // Before Issue, even if its reply is lost.
            updateIssue(port.issue(current.seed, outgoing.requestId))
        }
        view()
    }

    suspend fun closeCode(): DeviceLinkView = owned {
        profile().outgoing?.let { outgoing ->
            save(profile().copy(outgoing = outgoing.copy(closing = true)))
            settleIssue()
        }
        view()
    }

    private fun updateIssue(reply: DeviceLinkReply) {
        val outgoing = profile().outgoing ?: return
        when (reply.state) {
            "issued" -> {
                val invite = checkNotNull(reply.invitation)
                check(outgoing.invite == null || outgoing.invite == invite) { "The saved invitation changed. Keep the pending connection and retry." }
                if (outgoing.invite == null) save(profile().copy(outgoing = outgoing.copy(invite = invite)))
                if (profile().outgoing!!.closing || invite.expiresAtUnixMs <= clock()) settleIssue()
            }
            "used", "expired", "retired" -> {
                if (!outgoing.closing) save(profile().copy(outgoing = outgoing.copy(closing = true)))
                settleIssue()
            }
            "unavailable" -> {
                // This is the protocol's typed missing-host result, not a generic exception.
                save(profile().copy(outgoing = null))
                notice = "The previous code is no longer active. Tap the logo for a fresh code."
            }
            "busy" -> notice = "Another connection is still active. Resume after it finishes."
            else -> error("The device link returned an invalid state.")
        }
    }

    private fun settleIssue() {
        val current = profile()
        val outgoing = current.outgoing ?: return
        // Atomic sealing catches a confirmation that wins after our last status check.
        val sealed = port.retire(current.seed, outgoing.requestId, null)
        when (sealed.state) {
            "used" -> {
                val peer = checkNotNull(sealed.peer)
                check(outgoing.peer == null || outgoing.peer == peer) { "The linked device changed. Keep the saved identity." }
                val saved = profile().remember(peer)
                save(saved.copy(outgoing = outgoing.copy(closing = true, peer = peer)))
                // Only the durable exact peer authorizes final listener retirement.
                val acknowledged = port.retire(current.seed, outgoing.requestId, peer)
                check(acknowledged.state == "used" && acknowledged.peer == peer) { "The device link receipt changed. Resume to recover it." }
                if (acknowledged.replaceable) {
                    save(profile().copy(outgoing = null))
                    notice = "Device linked."
                } else notice = "Device saved. Waiting for the other device to save its receipt."
            }
            "expired", "retired" -> {
                check(sealed.replaceable && sealed.peer == null)
                save(profile().copy(outgoing = null))
                notice = if (sealed.state == "expired") "The code expired. Tap the logo for a fresh code." else "Code closed."
            }
            "unavailable" -> {
                save(profile().copy(outgoing = null))
                notice = "The code is no longer active. Saved device links are preserved."
            }
            else -> error("The device link could not be safely retired. Resume to try again.")
        }
    }

    suspend fun receive(code: String): DeviceLinkView = owned {
        var current = identity()
        check(current.outgoing == null) { "Close this device's current code before using another device's code." }
        val pending = current.incoming
        if (pending == null) {
            check(current.peers.size < deviceLinkMaximumPeers) { "Remove an old linked device before adding another." }
            val inspected = port.inspect(code)
            require(inspected.isDeviceLink) { "Use Library account settings for an account invitation." }
            require(inspected.expiresAtUnixMs > clock()) { "This code has expired. Ask for a fresh code." }
            val next = DeviceLinkIncoming(nextRequest(), inspected.code)
            save(current.copy(incoming = next)) // Before Prepare, retaining exact identity and request.
        } else {
            require(pending.code == code) { "Resume the saved connection before using another code." }
        }
        advanceClaim()
        view()
    }

    private fun advanceClaim() {
        var current = profile()
        var pending = current.incoming ?: return
        if (pending.expired) {
            notice = "The saved request expired. Clear it before scanning a fresh code."
            return
        }
        if (pending.phase == "preparing") {
            val reply = port.claim(current.seed, pending, "meshDeviceLinkClaimPrepare")
            if (reply.state != "prepared") { claimUnavailable(reply, pending); return }
            pending = pending.copy(phase = "confirming", peer = checkNotNull(reply.peer))
            save(profile().copy(incoming = pending)) // Provisional peer is durable before Confirm.
        }
        if (pending.phase == "confirming") {
            val reply = port.claim(current.seed, pending, "meshDeviceLinkClaimConfirm")
            if (reply.state == "pending") {
                check(reply.peer == pending.peer)
                notice = "The other device is saving the link."
                return
            }
            if (reply.state != "confirmed") { claimUnavailable(reply, pending); return }
            check(reply.peer == pending.peer) { "The device identity changed. Keep the saved request." }
            pending = pending.copy(phase = "acknowledging")
            current = profile().remember(checkNotNull(pending.peer))
            save(current.copy(incoming = pending)) // Peer promotion and pending acknowledgment are one CAS.
        }
        if (pending.phase == "acknowledging") {
            val reply = port.claim(profile().seed, pending, "meshDeviceLinkClaimAcknowledge")
            when (reply.state) {
                "confirmed" -> {
                    check(reply.peer == pending.peer)
                    save(profile().copy(incoming = null))
                    notice = "Device linked."
                }
                "expired" -> {
                    // Confirm already proved both durable peer records before this phase.
                    save(profile().copy(incoming = null))
                    notice = "Device linked. The final confirmation window has ended."
                }
                "pending", "unavailable" -> notice = "Device saved. Resume to finish its confirmation."
                else -> error("The final device receipt is invalid.")
            }
        }
    }

    private fun claimUnavailable(reply: DeviceLinkReply, pending: DeviceLinkIncoming) {
        when (reply.state) {
            "expired" -> {
                save(profile().copy(incoming = pending.copy(expired = true)))
                notice = "The saved request expired. Clear it before scanning a fresh code."
            }
            "unavailable" -> notice = "The other device is unavailable. Resume this same request to try again."
            else -> error("The device link returned an invalid claim state.")
        }
    }

    suspend fun clearExpiredClaim(): DeviceLinkView = owned {
        val current = profile()
        check(current.incoming?.expired == true) { "Keep this unfinished request and resume it." }
        save(current.copy(incoming = null))
        notice = "Expired request cleared. Your device identity and saved links are preserved."
        view()
    }

    suspend fun forget(peer: DeviceLinkPeer): DeviceLinkView = owned {
        val current = profile()
        check(current.outgoing == null && current.incoming == null) { "Finish the pending connection before removing a device." }
        music?.forget(peer) // Revoke/close the exact resource before removing its protected issuer/recipient.
        save(current.copy(peers = current.peers.filterNot { it == peer }))
        notice = "Saved device removed."
        view()
    }

    private fun songs() = checkNotNull(music) { "Local song sharing is unavailable in this build." }
    suspend fun importedAudio(): ImportedAudioCatalog = owned { songs().catalog() }
    suspend fun importAudio(path: String, title: String): ImportedAudioCatalog = owned { songs().importAudio(path, title) }
    suspend fun removeAudio(id: String): ImportedAudioCatalog = owned { songs().removeAudio(id) }
    suspend fun shareAudio(peer: DeviceLinkPeer, id: String): DeviceLinkView = owned {
        val current = profile()
        check(current.outgoing == null && current.incoming == null) { "Finish the pending connection before sharing." }
        require(peer in current.peers) { "Link this exact device before sharing a song." }
        songs().share(current.seed, peer, id)
        view()
    }
    suspend fun stopSharing(grantId: String): DeviceLinkView = owned {
        songs().stopSharing(grantId); view()
    }
    suspend fun openSong(offer: PeerMusicOffer): PeerMusicReader {
        var acquired: PeerMusicReader? = null
        try {
            return owned {
                val current = profile()
                check(current.outgoing == null && current.incoming == null) { "Finish the pending connection before playing a shared song." }
                require(offer.issuer in current.peers) { "Link the device that shared this song first." }
                songs().open(current.seed, offer.issuer, offer).also { acquired = it }
            }
        } catch (cancelled: CancellationException) {
            withContext(NonCancellable) { acquired?.let { closeSong(it.handle) } }
            throw cancelled
        }
    }
    suspend fun closeSong(handle: String): DeviceLinkView = owned { songs().close(handle); view() }

    suspend fun qr(invite: DeviceLinkInvite, dark: Boolean): ByteArray = owned {
        val outgoing = profile().outgoing
        check(outgoing != null && outgoing.invite == invite && !outgoing.closing && invite.expiresAtUnixMs > clock()) { "This code is no longer active." }
        port.qr(invite.code, dark)
    }

    private fun observeIfNeeded() {
        if (!automaticObservation) return
        val current = record.profile ?: return
        val key = current.outgoing?.requestId ?: current.incoming?.takeIf { !it.expired }?.requestId ?: return
        if (observationKey == key && observation?.isActive == true) return
        observation?.cancel()
        observationKey = key
        val job = observerScope.launch(start = CoroutineStart.LAZY) {
            val ownedJob = currentCoroutineContext()[Job]
            try {
                // A code lives for three minutes. This bounded observer survives screen dismissal.
                repeat(200) {
                    delay(1_000)
                    val result = refresh()
                    if (!result.pending || result.expiredClaim) return@launch
                }
            } catch (_: CancellationException) {
                // Acquired transitions finish in NonCancellable; protected state survives shutdown.
            } catch (_: Exception) {
                // Recovery remains protected. The next visible refresh can report the real failure.
            } finally {
                withContext(NonCancellable) {
                    mutex.withLock {
                        if (observation === ownedJob) { observation = null; observationKey = null }
                    }
                }
            }
        }
        observation = job
        job.start()
    }
}
