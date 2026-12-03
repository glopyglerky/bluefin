package org.bluefin.android

import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.util.ArrayDeque

class DeviceLinkCoordinatorTest {
    private val seed = "01".repeat(32)
    private val peer = DeviceLinkPeer("02".repeat(32), "03".repeat(32))
    private val other = DeviceLinkPeer("04".repeat(32), "05".repeat(32))
    private val invite = DeviceLinkInvite("MC1-LOCAL-SHAPE-FIXTURE", "bluefin://connect/MC1-LOCAL-SHAPE-FIXTURE",
        "06".repeat(32), 181_000)
    private class Store : MeshStore {
        var value = MeshRecord()
        var writes = 0
        var rejectAt: Int? = null
        override fun load() = value
        override fun compareAndSet(expectedRevision: Long, journal: String?, session: String?): MeshRecord {
            writes++
            check(writes != rejectAt && value.revision == expectedRevision) { "Synthetic durability failure" }
            return MeshRecord(expectedRevision + 1, journal, session).also { value = it }
        }
        fun profile() = value.journal?.let { DeviceLinkProfile.parse(JSONObject(it)) }
    }
    private inner class Port : DeviceLinkPort {
        var identityCalls = 0
        var issueCalls = 0
        val issuedLifetimes = mutableListOf<DeviceLinkCodeLifetime>()
        var loseIssue = false
        var inspectionService = "bluefin/device-link/2"
        var statusReply = DeviceLinkReply("issued", invitation = invite)
        val retireReplies = ArrayDeque<DeviceLinkReply>()
        val retired = mutableListOf<DeviceLinkPeer?>()
        val claims = mutableListOf<Pair<String, DeviceLinkIncoming>>()
        val claimReplies = mutableMapOf<String, DeviceLinkReply>()
        var loseAck = false
        var beforeClaim: ((String, DeviceLinkIncoming) -> Unit)? = null
        var beforeRetire: ((DeviceLinkPeer?) -> Unit)? = null
        val appearances = mutableListOf<Boolean>()
        override fun identity(): String { identityCalls++; return seed }
        override fun inspect(code: String) = DeviceLinkInspection(invite.code, inspectionService, invite.expiresAtUnixMs)
        override fun issue(seed: String, requestId: String, lifetime: DeviceLinkCodeLifetime): DeviceLinkReply {
            assertEquals(this@DeviceLinkCoordinatorTest.seed, seed); assertTrue(deviceLinkRequestId(requestId))
            issueCalls++
            issuedLifetimes += lifetime
            if (loseIssue) error("Synthetic lost Issue reply")
            return statusReply
        }
        override fun status(seed: String, requestId: String) = statusReply
        override fun retire(seed: String, requestId: String, savedPeer: DeviceLinkPeer?): DeviceLinkReply {
            retired += savedPeer; beforeRetire?.invoke(savedPeer)
            return if (retireReplies.isEmpty()) DeviceLinkReply("retired", replaceable = true) else retireReplies.removeFirst()
        }
        override fun claim(seed: String, pending: DeviceLinkIncoming, operation: String): DeviceLinkReply {
            claims += operation to pending
            beforeClaim?.invoke(operation, pending)
            if (operation == "meshDeviceLinkClaimAcknowledge" && loseAck) error("Synthetic lost acknowledgement")
            return claimReplies[operation] ?: when (operation) {
                "meshDeviceLinkClaimPrepare" -> DeviceLinkReply("prepared", peer)
                else -> DeviceLinkReply("confirmed", peer)
            }
        }
        override fun qr(code: String, dark: Boolean): ByteArray {
            assertEquals(invite.code, code); appearances += dark
            return byteArrayOf(1, 2, 3)
        }
    }
    private fun coordinator(store: Store, port: Port): DeviceLinkCoordinator {
        var counter = 1
        return DeviceLinkCoordinator(DeviceLinkLedger(store), port, clock = { 1_000 },
            requestId = { ("%032x").format(counter++) }, automaticObservation = false)
    }

    @Test fun selectingALifetimeDoesNotReplaceAnExistingCode() = runBlocking {
        val store = Store()
        val port = Port()
        val state = coordinator(store, port)

        val issued = state.showCode(DeviceLinkCodeLifetime.TwoHours)
        val same = state.showCode(DeviceLinkCodeLifetime.FifteenMinutes)

        assertEquals(listOf(DeviceLinkCodeLifetime.TwoHours), port.issuedLifetimes)
        assertEquals(invite, issued.invitation)
        assertEquals(issued.invitation, same.invitation)
    }

    @Test fun lostIssueReplyRecoversTheSamePendingRequestWithoutAnotherIssue() = runBlocking {
        val store = Store(); val port = Port(); val one = coordinator(store, port)
        port.loseIssue = true
        assertTrue(runCatching { one.showCode() }.isFailure)
        val request = store.profile()!!.outgoing!!.requestId
        val two = coordinator(store, port)
        val recovered = two.resume()
        assertEquals(invite, recovered.invitation)
        assertEquals(request, store.profile()!!.outgoing!!.requestId)
        assertEquals(1, port.issueCalls)
        two.qr(invite, false); two.qr(invite, true); two.refresh()
        assertEquals(listOf(false, true), port.appearances)
        assertEquals(1, port.issueCalls)
        assertEquals(1, port.identityCalls)
    }

    @Test fun failedPendingWriteCannotIssueOrChangeIdentity() = runBlocking {
        val store = Store().apply { rejectAt = 2 }; val port = Port()
        assertTrue(runCatching { coordinator(store, port).showCode() }.isFailure)
        assertEquals(seed, store.profile()!!.seed)
        assertNull(store.profile()!!.outgoing)
        assertEquals(0, port.issueCalls)
    }

    @Test fun aClaimWinningDuringCloseIsPersistedBeforeListenerRetirement() = runBlocking {
        val store = Store(); val port = Port(); val state = coordinator(store, port)
        state.showCode()
        port.retireReplies.add(DeviceLinkReply("used", peer))
        port.retireReplies.add(DeviceLinkReply("used", peer))
        port.beforeRetire = { saved -> if (saved != null) {
            assertTrue(store.profile()!!.peers.contains(saved))
            assertEquals(saved, store.profile()!!.outgoing!!.peer)
        } }
        val closed = state.closeCode()
        assertNull(closed.invitation); assertTrue(closed.pending); assertEquals(listOf(peer), closed.peers)
        assertEquals(listOf(null, peer), port.retired)
        port.statusReply = DeviceLinkReply("used", peer)
        port.retireReplies.add(DeviceLinkReply("used", peer, replaceable = true))
        port.retireReplies.add(DeviceLinkReply("used", peer, replaceable = true))
        val settled = state.refresh()
        assertFalse(settled.pending); assertEquals(listOf(peer), settled.peers)
        assertEquals(1, port.issueCalls)
    }

    @Test fun failedPeerSaveNeverAcknowledgesRetirementAndRecoveryKeepsTheWinningPeer() = runBlocking {
        val store = Store(); val port = Port(); val state = coordinator(store, port)
        state.showCode()
        store.rejectAt = store.writes + 2 // closing marker succeeds; saving sealed peer fails.
        port.retireReplies.add(DeviceLinkReply("used", peer))
        assertTrue(runCatching { state.closeCode() }.isFailure)
        assertEquals(listOf<DeviceLinkPeer?>(null), port.retired)
        assertTrue(store.profile()!!.outgoing!!.closing)
        assertTrue(store.profile()!!.peers.isEmpty())
        store.rejectAt = null
        port.statusReply = DeviceLinkReply("used", peer)
        port.retireReplies.add(DeviceLinkReply("used", peer))
        port.retireReplies.add(DeviceLinkReply("used", peer, replaceable = true))
        val recovered = coordinator(store, port).resume()
        assertEquals(listOf(peer), recovered.peers); assertFalse(recovered.pending)
    }

    @Test fun claimPhasesCommitExactIdentityBeforeConfirmAndBeforeAcknowledge() = runBlocking {
        val store = Store(); val port = Port()
        port.beforeClaim = { op, pending ->
            assertEquals(pending, store.profile()!!.incoming)
            assertEquals(seed, store.profile()!!.seed)
            when (op) {
                "meshDeviceLinkClaimPrepare" -> assertEquals("preparing", pending.phase)
                "meshDeviceLinkClaimConfirm" -> {
                    assertEquals("confirming", pending.phase)
                    assertEquals(peer, pending.peer)
                    assertTrue(store.profile()!!.peers.isEmpty())
                }
                "meshDeviceLinkClaimAcknowledge" -> {
                    assertEquals("acknowledging", pending.phase)
                    assertEquals(listOf(peer), store.profile()!!.peers)
                }
            }
        }
        val result = coordinator(store, port).receive(invite.code)
        assertEquals(listOf(peer), result.peers); assertFalse(result.pending)
        assertEquals(listOf("meshDeviceLinkClaimPrepare", "meshDeviceLinkClaimConfirm", "meshDeviceLinkClaimAcknowledge"),
            port.claims.map { it.first })
        assertEquals(1, port.claims.map { it.second.requestId }.distinct().size)
        assertTrue(port.claims.all { it.second.code == invite.code })
    }

    @Test fun failedProvisionalPeerWriteCannotConfirm() = runBlocking {
        val store = Store().apply { rejectAt = 3 }; val port = Port()
        assertTrue(runCatching { coordinator(store, port).receive(invite.code) }.isFailure)
        assertEquals(listOf("meshDeviceLinkClaimPrepare"), port.claims.map { it.first })
        assertEquals("preparing", store.profile()!!.incoming!!.phase)
        assertTrue(store.profile()!!.peers.isEmpty())
        val request = store.profile()!!.incoming!!.requestId
        store.rejectAt = null
        val resumed = coordinator(store, port).resume()
        assertFalse(resumed.pending); assertEquals(listOf(peer), resumed.peers)
        assertTrue(port.claims.all { it.second.requestId == request })
    }

    @Test fun failedPromotionCannotAcknowledgeAndRetryUsesTheConfirmedPeer() = runBlocking {
        val store = Store().apply { rejectAt = 4 }; val port = Port()
        assertTrue(runCatching { coordinator(store, port).receive(invite.code) }.isFailure)
        assertFalse(port.claims.any { it.first == "meshDeviceLinkClaimAcknowledge" })
        assertEquals("confirming", store.profile()!!.incoming!!.phase)
        assertTrue(store.profile()!!.peers.isEmpty())
        store.rejectAt = null
        val resumed = coordinator(store, port).resume()
        assertFalse(resumed.pending); assertEquals(listOf(peer), resumed.peers)
        assertEquals(1, port.claims.count { it.first == "meshDeviceLinkClaimPrepare" })
    }

    @Test fun lostFinalAckRetainsPromotedPeerAndExpiredAckCanFinishWithoutNewClaim() = runBlocking {
        val store = Store(); val port = Port().apply { loseAck = true }
        assertTrue(runCatching { coordinator(store, port).receive(invite.code) }.isFailure)
        assertEquals(listOf(peer), store.profile()!!.peers)
        assertEquals("acknowledging", store.profile()!!.incoming!!.phase)
        port.loseAck = false
        port.claimReplies["meshDeviceLinkClaimAcknowledge"] = DeviceLinkReply("expired")
        val result = coordinator(store, port).resume()
        assertEquals(listOf(peer), result.peers); assertFalse(result.pending)
        assertEquals(1, port.claims.count { it.first == "meshDeviceLinkClaimPrepare" })
        assertEquals(1, port.claims.count { it.first == "meshDeviceLinkClaimConfirm" })
    }

    @Test fun conflictingConfirmationCannotReplaceTheProtectedProvisionalPeer() = runBlocking {
        val store = Store(); val port = Port()
        port.claimReplies["meshDeviceLinkClaimConfirm"] = DeviceLinkReply("confirmed", other)
        assertTrue(runCatching { coordinator(store, port).receive(invite.code) }.isFailure)
        assertEquals(peer, store.profile()!!.incoming!!.peer)
        assertEquals("confirming", store.profile()!!.incoming!!.phase)
        assertTrue(store.profile()!!.peers.isEmpty())
        assertFalse(port.claims.any { it.first == "meshDeviceLinkClaimAcknowledge" })
    }

    @Test fun expiryRequiresExplicitClearAndPreservesIdentityWithoutInventingSuccess() = runBlocking {
        val store = Store(); val port = Port()
        port.claimReplies["meshDeviceLinkClaimPrepare"] = DeviceLinkReply("expired")
        val state = coordinator(store, port)
        val expired = state.receive(invite.code)
        assertTrue(expired.pending && expired.expiredClaim); assertTrue(expired.peers.isEmpty())
        val before = port.claims.size
        state.resume(); assertEquals(before, port.claims.size)
        val cleared = state.clearExpiredClaim()
        assertFalse(cleared.pending); assertEquals(seed, store.profile()!!.seed)
        assertTrue(cleared.peers.isEmpty())
    }

    @Test fun passiveRefreshAndTypedMissingHostNeverCreateAnInvitation() = runBlocking {
        val store = Store(); val port = Port(); val state = coordinator(store, port)
        assertFalse(state.refresh().pending); assertEquals(0, port.identityCalls); assertEquals(0, port.issueCalls)
        state.showCode(); port.statusReply = DeviceLinkReply("unavailable")
        val afterRestart = coordinator(store, port).refresh()
        assertFalse(afterRestart.pending); assertNull(afterRestart.invitation)
        assertEquals(1, port.issueCalls); assertEquals(seed, store.profile()!!.seed)
    }

    @Test fun accountInvitesAndPrivateFieldsNeverEnterTheStandalonePort() = runBlocking {
        val store = Store(); val port = Port().apply { inspectionService = "bluefin/connect/1" }
        assertTrue(runCatching { coordinator(store, port).receive(invite.code) }.isFailure)
        assertTrue(port.claims.isEmpty()); assertNull(store.profile()!!.incoming)
        val valid = JSONObject().put("deviceSeed", seed).put("requestId", "09".repeat(16))
        for (field in listOf("token", "server", "userId", "cacheRoot", "mesh", "relayAllowlist", "clientPlatform"))
            assertTrue(runCatching { deviceLinkRequestFields("meshDeviceLinkRetire", JSONObject(valid.toString()).put(field, "private")) }.isFailure)
        assertTrue(runCatching { deviceLinkRequestFields("meshDeviceLinkClaim", valid) }.isFailure)
        assertFalse(deviceLinkRequestId("0".repeat(32))); assertFalse(deviceLinkRequestId("09".repeat(32)))
    }

    @Test fun replyDecoderRejectsClaimsWithoutPeerAndIssuedResponsesWithoutInvitation() {
        for (state in listOf("prepared", "pending", "confirmed"))
            assertTrue(runCatching { DeviceLinkReply.parse(JSONObject().put("state", state), false) }.isFailure)
        assertTrue(runCatching { DeviceLinkReply.parse(JSONObject().put("state", "issued"), true) }.isFailure)
        assertTrue(runCatching { DeviceLinkReply.parse(JSONObject().put("state", "unavailable").put("peer", peer.json()), true) }.isFailure)
        assertTrue(runCatching { DeviceLinkReply.parse(JSONObject().put("state", "used").put("peer", peer.json()).put("replaceable", "true"), true) }.isFailure)
    }

    @Test fun exactConfirmedRoutesAreSavedWithThePeerBeforeAcknowledgement() = runBlocking {
        val store = Store(); val port = Port()
        val route = DevicePeerRoute(peer, directAddresses = listOf("192.168.1.5:43210"))
        port.claimReplies["meshDeviceLinkClaimConfirm"] = DeviceLinkReply("confirmed", peer, peerAddress = route)
        port.beforeClaim = { operation, _ ->
            if (operation == "meshDeviceLinkClaimAcknowledge") assertEquals(listOf(route), store.profile()!!.peerRoutes)
        }
        coordinator(store, port).receive(invite.code)
        assertEquals(listOf(route), store.profile()!!.peerRoutes)
        assertEquals(listOf(peer), store.profile()!!.peers)
    }
}
