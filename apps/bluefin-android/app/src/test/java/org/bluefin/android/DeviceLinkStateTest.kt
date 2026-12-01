package org.bluefin.android

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import javax.crypto.spec.SecretKeySpec

class DeviceLinkStateTest {
    private val seed = "01".repeat(32)
    private val first = DeviceLinkPeer("02".repeat(32), "03".repeat(32))
    private val invite = DeviceLinkInvite("MC1-LOCAL-SHAPE-FIXTURE", "bluefin://connect/MC1-LOCAL-SHAPE-FIXTURE",
        "04".repeat(32), 1_800_000_000_000L)
    private class Store : MeshStore {
        var value = MeshRecord()
        var reject = false
        override fun load() = value
        override fun compareAndSet(expectedRevision: Long, journal: String?, session: String?): MeshRecord {
            check(!reject && value.revision == expectedRevision) { "Synthetic failed or stale commit" }
            return MeshRecord(value.revision + 1, journal, session).also { value = it }
        }
    }

    @Test fun pendingIssueAndClaimRoundTripWithoutLosingTheSameIdentityOrRequest() {
        val store = Store(); val ledger = DeviceLinkLedger(store)
        var state = ledger.save(ledger.load(), DeviceLinkProfile(seed))
        val profile = state.profile!!.copy(outgoing = DeviceLinkOutgoing("05".repeat(16), invite),
            incoming = DeviceLinkIncoming("06".repeat(16), invite.code))
        state = ledger.save(state, profile)
        val recovered = DeviceLinkLedger(store).load()
        assertEquals(state, recovered)
        assertEquals(seed, recovered.profile!!.seed)
        assertEquals("05".repeat(16), recovered.profile!!.outgoing!!.requestId)
        assertEquals(invite.code, recovered.profile!!.incoming!!.code)
        assertNull(store.value.session)
    }

    @Test fun aPeerReceiptCannotExistBeforeItsProtectedPeerRecord() {
        assertThrows(IllegalArgumentException::class.java) {
            DeviceLinkProfile(seed, outgoing = DeviceLinkOutgoing("05".repeat(16), invite, true, first))
        }
        assertThrows(IllegalArgumentException::class.java) {
            DeviceLinkProfile(seed, incoming = DeviceLinkIncoming("06".repeat(16), invite.code, "acknowledging", first))
        }
        val saved = DeviceLinkProfile(seed).remember(first)
        val awaitingAck = saved.copy(incoming = DeviceLinkIncoming("06".repeat(16), invite.code, "acknowledging", first))
        assertEquals(awaitingAck, DeviceLinkProfile.parse(awaitingAck.json()))
    }

    @Test fun staleOrFailedCommitsDoNotPublishReplacementState() {
        val store = Store(); val one = DeviceLinkLedger(store); val two = DeviceLinkLedger(store)
        val old = one.load()
        val committed = one.save(old, DeviceLinkProfile(seed))
        assertThrows(IllegalStateException::class.java) { two.save(old, DeviceLinkProfile("09".repeat(32))) }
        store.reject = true
        assertThrows(IllegalStateException::class.java) { one.save(committed, committed.profile!!.remember(first)) }
        assertEquals(committed, one.load())
    }

    @Test fun aChangedCertificateCannotReplaceAnAlreadyPairedEndpoint() {
        val profile = DeviceLinkProfile(seed).remember(first)
        assertEquals(profile, profile.remember(first))
        assertThrows(IllegalArgumentException::class.java) { profile.remember(first.copy(certificateSha256 = "07".repeat(32))) }
        assertThrows(IllegalArgumentException::class.java) { DeviceLinkProfile(seed, listOf(first, first)) }
    }

    @Test fun peerIdentityArraysRejectTruncationFractionsAndOutOfRangeBytes() {
        assertEquals(first, DeviceLinkPeer.parse(first.json()))
        for (bytes in listOf(JSONArray(List(31) { 2 }), JSONArray(List(32) { 256 }),
            JSONArray(List(32) { -1 }), JSONArray(List(32) { 2.5 }))) {
            assertThrows(IllegalArgumentException::class.java) {
                DeviceLinkPeer.parse(first.json().put("endpoint_id", bytes))
            }
        }
        assertThrows(IllegalArgumentException::class.java) { DeviceLinkPeer.parse(first.json().put("token", "private")) }
    }

    @Test fun standaloneLedgerRefusesAccountSessionsAndMalformedPendingRecords() {
        val store = Store()
        store.value = MeshRecord(1, DeviceLinkProfile(seed).json().toString(), JSONObject().put("token", "account").toString())
        assertThrows(IllegalArgumentException::class.java) { DeviceLinkLedger(store).load() }
        assertThrows(Exception::class.java) { DeviceLinkProfile.parse(DeviceLinkProfile(seed).json().put("outgoing", "invalid")) }
        assertThrows(Exception::class.java) { DeviceLinkProfile.parse(DeviceLinkProfile(seed).json().put("incoming", JSONArray())) }
    }

    @Test fun sameEncryptionKeyStillCannotCrossAccountAndDeviceLinkNamespaces() {
        val key = SecretKeySpec(ByteArray(32) { 11 }, "AES")
        val record = MeshRecord(7, DeviceLinkProfile(seed).json().toString(), null)
        val standalone = MeshVaultCodec.seal(record, key, "bluefin-device-links-v1")
        assertFalse(standalone.contains(seed)); assertFalse(standalone.contains("seed"))
        assertEquals(record, MeshVaultCodec.open(standalone, key, "bluefin-device-links-v1"))
        assertTrue(runCatching { MeshVaultCodec.open(standalone, key) }.isFailure)
        val old = MeshVaultCodec.seal(MeshRecord(8), key)
        assertEquals(MeshRecord(8), MeshVaultCodec.open(old, key))
        assertTrue(runCatching { MeshVaultCodec.open(old, key, "bluefin-device-links-v1") }.isFailure)
    }

    @Test fun inspectionSeparatesStandalonePeersFromLibraryAccountInvites() {
        fun inspected(service: String, accountLinked: Boolean) = JSONObject().put("code", invite.code)
            .put("link", invite.link).put("service", service).put("singleUse", true)
            .put("accountLinked", accountLinked).put("expiresAtUnixMs", invite.expiresAtUnixMs)
        assertTrue(DeviceLinkInspection.parse(inspected("bluefin/device-link/2", false)).isDeviceLink)
        assertFalse(DeviceLinkInspection.parse(inspected("bluefin/connect/1", true)).isDeviceLink)
        assertThrows(IllegalArgumentException::class.java) {
            DeviceLinkInspection.parse(inspected("bluefin/device-link/2", true))
        }
        assertThrows(IllegalArgumentException::class.java) {
            DeviceLinkInspection.parse(inspected("other/service", false))
        }
    }
}
