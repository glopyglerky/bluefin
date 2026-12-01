package org.bluefin.android

import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

/** Shipped strict policy: deliberately never uses LegacyProtocolFixture. */
class NativeAccountPolicyTest {
    private val legacy = Account("https://fixture.invalid", "legacy-owner", "saved-token", "saved-device")
    private val resource = CleanupResource("owned-proxy", "owned-session", "Transcode", "owned-live",
        encodingReleased = true, liveClosed = false)

    private class Store(initial: CleanupState = CleanupState()) : CleanupStore {
        var state = initial
        var writes = 0
        var begins = 0
        var ends = 0
        override fun load() = state
        override fun begin() { begins++ }
        override fun write(state: CleanupState) { writes++; this.state = state }
        override fun end() { ends++ }
    }

    @Test fun restoredLegacyOwnerCannotAuthorizeApiPlaybackArtworkOrANewClaim() = runBlocking {
        val initial = CleanupState(legacy, resources = listOf(resource))
        val store = Store(initial)
        val requests = mutableListOf<String>()
        val core = CoreClient(store) { operation, _, _ -> requests += operation; JSONObject() }
        assertNull(core.account)
        assertTrue(core.legacyAccountRetained)
        assertFalse(core.meshAdmissionNeedsRetry)
        assertFalse("An inactive retained owner does not invent unfinished cleanup", core.cleanupPending)
        for (operation in listOf("items", "playback", "meshImage", "releasePlayback")) {
            assertTrue(runCatching { core.call(operation) }.isFailure)
            assertTrue(runCatching { core.callOwned(legacy, operation) }.isFailure)
            assertTrue(runCatching { core.callOwned(null, operation) }.isFailure)
        }
        assertTrue(runCatching { core.meshBegin("MC1.new-invitation", "") }.isFailure)
        assertTrue(runCatching { core.meshResume(null) }.isFailure)
        assertTrue(runCatching { core.pinPlaybackRoute(legacy, "peer", "127.0.0.1:7777") }.isFailure)
        assertTrue(requests.isEmpty())
        assertEquals(0, store.begins)
        assertEquals(0, store.writes)
        assertEquals(0, store.ends)
        assertEquals(initial, store.state)
        assertTrue(core.cleanupMessage.contains("secure migration"))
    }

    @Test fun freshInstallRejectsEveryLegacyAdoptionBeforeStorageOrExchange() = runBlocking {
        val store = Store()
        val requests = mutableListOf<String>()
        val core = CoreClient(store) { operation, _, _ ->
            requests += operation
            JSONObject().put("User", JSONObject().put("Id", "issued-user")).put("AccessToken", "issued-token")
        }
        assertTrue(runCatching { core.login(legacy.server, "user", "password") }.isFailure)
        for (operation in listOf("info", "accountOptions", "quickConnectInitiate", "passkeyInitiate", "createAccount")) {
            assertTrue(runCatching { core.accountRequest(legacy.server, operation) }.isFailure)
        }
        for (operation in listOf("passkeyExchange", "quickConnectAuthenticate")) {
            assertTrue(runCatching { core.exchangeSignIn(legacy.server, "device", operation, JSONObject()) }.isFailure)
        }
        assertNull(core.account)
        assertFalse(core.legacyAccountRetained)
        assertFalse(core.cleanupPending)
        assertTrue(requests.isEmpty())
        assertEquals(CleanupState(), store.state)
        assertEquals(0, store.begins)
        assertEquals(0, store.writes)
    }

    @Test fun legacySignOutRetainsExactDebtWithoutInventingRemoteAcknowledgement() = runBlocking {
        val previousReport = SignOutReport(true, false, false)
        val initial = CleanupState(legacy, pending = true, resources = listOf(resource),
            report = previousReport, uncertainPlayback = true)
        val store = Store(initial)
        var readersStopped = 0
        val requests = mutableListOf<String>()
        val core = CoreClient(store, stopReaders = { readersStopped++ }) { operation, _, _ ->
            requests += operation
            error("A retained legacy owner must not emit a release or revoke over HTTP")
        }
        val report = core.logout()
        assertEquals(1, readersStopped)
        assertFalse(report.complete)
        assertTrue(report.localCleanupComplete)
        assertFalse(report.serverRevoked)
        assertFalse(report.playbackReleaseComplete)
        assertFalse(report.protectedStateComplete)
        assertTrue(requests.isEmpty())
        assertEquals(initial, store.state)
        assertEquals(0, store.ends)
        assertTrue(store.writes > 0)
        assertNull(core.account)
        assertTrue(core.legacyAccountRetained)
        assertTrue(core.cleanupPending)
        val restarted = CoreClient(store) { _, _, _ -> error("No legacy restoration request") }
        assertNull(restarted.account)
        assertTrue(restarted.legacyAccountRetained)
        assertTrue(restarted.cleanupPending)
        assertFalse(restarted.meshAdmissionNeedsRetry)
        assertTrue(runCatching { restarted.meshResume(null) }.isFailure)
        assertEquals(initial, store.state)
    }

    @Test fun retainedLegacyAccountLeavesIndependentPublicServicesAvailableWithoutItsAuthority() = runBlocking {
        val initial = CleanupState(legacy, resources = listOf(resource))
        val store = Store(initial)
        val requests = mutableListOf<String>()
        val result = JSONObject().put("sources", org.json.JSONArray())
        val core = CoreClient(store) { operation, fields, owner ->
            requests += operation
            assertNull(owner)
            assertEquals(setOf("country"), fields.keys().asSequence().toSet())
            assertEquals("US", fields.getString("country"))
            result
        }
        assertSame(result, core.freeLibraryCall("freeLibrarySources", JSONObject().put("country", "US")))
        assertEquals(listOf("freeLibrarySources"), requests)
        assertNull(core.account)
        assertTrue(core.legacyAccountRetained)
        assertFalse(core.cleanupPending)
        assertEquals(initial, store.state)
        assertEquals(0, store.writes)
    }
}
