package org.bluefin.android

import java.io.ByteArrayInputStream
import java.util.Base64
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class ConnectedLibraryDeviceTest {
    private val peer = "01".repeat(32)
    private fun reply(): JSONObject = JSONObject().put("state", "linked")
        .put("peers", JSONArray().put(JSONObject().put("endpoint_id", JSONArray(List(32) { 1 })).put("certificate_sha256", JSONArray(List(32) { 2 }))))
        .put("issuing", false).put("pendingPhase", JSONObject.NULL).put("canCancelPending", false)
        .put("code", JSONObject.NULL).put("expiresAtUnixMs", JSONObject.NULL).put("error", JSONObject.NULL)
        .put("protocols", JSONObject().put("running", true).put("starting", false).put("paused", false)
            .put("receiving", false).put("received_bytes", 0).put("error", "").put("status", JSONObject.NULL)
            .put("groups", JSONArray()).put("imports", JSONArray()).put("shares", JSONArray()).put("received", JSONObject.NULL)
            .put("max_import_bytes", 32768).put("refresh_required", false).put("events", JSONArray()))

    @Test fun snapshotPinsEveryRosterAndGrantToSavedServerPeers() {
        val value = reply()
        value.getJSONObject("protocols").put("groups", JSONArray().put(JSONObject().put("topic", "a".repeat(64)).put("code", "BFG1-" + "a".repeat(64)).put("label", "House").put("peers", JSONArray().put(peer))))
        val parsed = ConnectedLibrarySnapshot.parse(value)
        assertEquals(listOf(peer), parsed.protocols.groups.single().peers)
        value.getJSONObject("protocols").getJSONArray("groups").getJSONObject(0).put("peers", JSONArray().put("b".repeat(64)))
        assertThrows(IllegalArgumentException::class.java) { ConnectedLibrarySnapshot.parse(value) }
    }
    @Test fun parserRejectsFalseCountsDuplicatePeersAndUnsafeCancellation() {
        for (change in listOf<(JSONObject) -> Unit>(
            { it.put("peers", JSONArray().put(it.getJSONArray("peers").get(0)).put(it.getJSONArray("peers").get(0))) },
            { it.getJSONArray("peers").getJSONObject(0).put("endpoint_id", JSONArray(List(32) { 1.0 })) },
            { it.put("canCancelPending", true).put("pendingPhase", "acknowledging").put("expiresAtUnixMs", 1000) },
            { it.getJSONObject("protocols").put("received_bytes", "0") },
            { it.getJSONObject("protocols").put("running", "true") }
        )) {
            val value = reply(); change(value)
            assertThrows(Exception::class.java) { ConnectedLibrarySnapshot.parse(value) }
        }
    }
    @Test fun verifiedEmptyAndFourMiBResultsUseCanonicalEncoding() {
        for (size in listOf(0, 4 * 1024 * 1024)) {
            val value = reply(); val bytes = ByteArray(size) { 7 }
            value.getJSONObject("protocols").put("received", JSONObject().put("hash", "d".repeat(64)).put("sender", peer)
                .put("bytes", size).put("data", Base64.getEncoder().encodeToString(bytes)))
            val parsed = ConnectedLibrarySnapshot.parse(value).protocols.received!!
            assertArrayEquals(bytes, parsed.bytes())
        }
        val value = reply(); value.getJSONObject("protocols").put("received", JSONObject().put("hash", "d".repeat(64)).put("sender", peer).put("bytes", 1).put("data", "AQ==\n"))
        assertThrows(Exception::class.java) { ConnectedLibrarySnapshot.parse(value) }
    }
    @Test fun accountReplacementAndRetirementFenceLateReceiptsAndNeverStopServer() = runBlocking {
        for (retire in listOf(true, false)) {
            var current = true; val started = CompletableDeferred<Unit>(); val release = CompletableDeferred<JSONObject>(); val requests = mutableListOf<String>()
            val owner = ConnectedLibraryOwner({ current }) { body -> requests += body.getString("action"); started.complete(Unit); release.await() }
            val pending = launch { owner.send("status") }; started.await()
            if (retire) owner.retire() else current = false
            release.complete(reply()); pending.join(); owner.send("issue")
            assertNull(owner.snapshot); assertEquals(listOf("status"), requests)
        }
    }
    @Test fun interruptedClaimRecoversStatusWithoutReplayingMutation() = runBlocking {
        val actions = mutableListOf<String>()
        val owner = ConnectedLibraryOwner({ true }) { body ->
            val action = body.getString("action"); actions += action
            if (action == "claim") error("Network interrupted")
            reply().put("state", "linking").put("pendingPhase", "confirming").put("expiresAtUnixMs", 1234)
        }
        owner.send("claim", JSONObject().put("code", "MC1-EXAMPLE"))
        assertEquals(listOf("claim", "status"), actions); assertEquals("confirming", owner.snapshot?.pendingPhase); assertEquals("Network interrupted", owner.problem)
    }
    @Test fun fileSelectionAndCommandsRetainExactRecipientWithoutLocalFallback() = runBlocking {
        val calls = mutableListOf<JSONObject>(); var current = true
        val owner = ConnectedLibraryOwner({ current }) { body -> calls += JSONObject(body.toString()); reply() }
        owner.importData(byteArrayOf(0, 1, -2, -1), "Owned file")
        assertEquals("AAH+/w==", calls.single().getJSONObject("command").getString("data"))
        owner.protocol("share", JSONObject().put("hash", "d".repeat(64)).put("peer", peer))
        assertEquals(setOf("action", "command"), calls.last().keys().asSequence().toSet()); assertEquals(peer, calls.last().getJSONObject("command").getString("peer"))
        owner.protocol("groupCreate", JSONObject().put("label", "Chosen group").put("peers", JSONArray().put(peer)))
        assertEquals(1, calls.last().getJSONObject("command").getJSONArray("peers").length())
        current = false; owner.importData(byteArrayOf(1), "Old file"); assertEquals(3, calls.size)
        val denied = mutableListOf<String>(); val noAccess = ConnectedLibraryOwner({ true }) { denied += it.getString("action"); error("Server returned HTTP 403") }
        noAccess.send("status"); assertEquals(listOf("status"), denied); assertNull(noAccess.snapshot)
    }
    @Test fun boundedFileReadNeverConsumesUnboundedInputAndAlwaysClosesIt() {
        var read = 0; var closed = false
        val large = object : ByteArrayInputStream(ByteArray(100_000)) {
            override fun read(buffer: ByteArray, offset: Int, length: Int): Int = super.read(buffer, offset, length).also { if (it > 0) read += it }
            override fun close() { closed = true; super.close() }
        }
        assertThrows(IllegalArgumentException::class.java) { readConnectedLibraryInput { large } }
        assertEquals(32769, read); assertTrue(closed)
        assertArrayEquals(byteArrayOf(1, 2, 3), readConnectedLibraryInput { ByteArrayInputStream(byteArrayOf(1, 2, 3)) })
        assertThrows(IllegalArgumentException::class.java) { readConnectedLibraryInput { ByteArrayInputStream(byteArrayOf()) } }
    }
}
