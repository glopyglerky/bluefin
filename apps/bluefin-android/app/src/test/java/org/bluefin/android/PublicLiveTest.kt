package org.bluefin.android

import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class PublicLiveTest {
    private fun channel(id: String = "public-live-ebs") = JSONObject().put("id", id)
        .put("name", if (id.endsWith("plus")) "EBS+" else "EBS")
        .put("description", "Public broadcaster fixture")
        .put("streamUrl", "https://streams.prd.commavservices.eu/live/" + if (id.endsWith("plus")) "ebsplus/index.m3u8" else "ebs/index.m3u8")
        .put("sourceUrl", "https://audiovisual.ec.europa.eu/en/ebs/live/1")
        .put("licenseUrl", "https://audiovisual.ec.europa.eu/en/conditions-of-use")
        .put("credit", "Source: European Union audiovisual service. CC BY 4.0.")
    private class Store(owner: Account? = null) : CleanupStore {
        var state = CleanupState(owner = owner)
        override fun load() = state
        override fun begin() {}
        override fun write(state: CleanupState) { this.state = state }
        override fun end() {}
    }
    @Test fun publicChannelKeepsExactStreamAndAttribution() {
        val value = PublicLiveChannel.parse(channel())
        assertEquals("TvChannel", value.item.type)
        assertEquals("public-live-ebs", value.item.id)
        assertTrue(value.credit.contains("CC BY 4.0"))
        assertTrue(value.licenseUrl.endsWith("conditions-of-use"))
    }
    @Test fun callerCannotReplaceReleasedStreamOrSource() {
        for (replacement in listOf("https://example.invalid/live.m3u8", "http://streams.prd.commavservices.eu/live/ebs/index.m3u8",
            "https://streams.prd.commavservices.eu/live/ebs/index.m3u8?token=secret")) {
            assertThrows(IllegalArgumentException::class.java) { PublicLiveChannel.parse(channel().put("streamUrl", replacement)) }
        }
        for (replacement in listOf("https://audiovisual.ec.europa.eu.attacker.invalid/", "https://secret@audiovisual.ec.europa.eu/en/ebs/live/1")) {
            assertThrows(IllegalArgumentException::class.java) { PublicLiveChannel.parse(channel().put("sourceUrl", replacement)) }
        }
    }
    @Test fun unknownDuplicateAndUnboundedCatalogsAreRejected() {
        assertThrows(IllegalArgumentException::class.java) { PublicLiveChannel.parse(channel("public-live-unknown")) }
        assertThrows(IllegalArgumentException::class.java) { PublicLiveChannel.parseCatalog(JSONObject().put("Items", JSONArray())) }
        assertThrows(IllegalArgumentException::class.java) { PublicLiveChannel.parseCatalog(JSONObject().put("Items", JSONArray().put(channel()).put(channel()))) }
        assertThrows(IllegalArgumentException::class.java) { PublicLiveChannel.parse(channel().put("credit", "x".repeat(2049))) }
    }
    @Test fun connectedAccountNeverDecoratesPublicRequests() = runBlocking {
        val owner = Account("https://fixture.invalid", "viewer", "synthetic-private-token", "device")
        val core = legacyProtocolFixture(Store(owner)) { operation, fields, account ->
            assertNull(account)
            assertFalse(fields.has("token")); assertFalse(fields.has("server")); assertFalse(fields.has("cacheRoot"))
            when (operation) {
                "publicLiveChannels" -> { assertEquals(0, fields.length()); JSONObject().put("Items", JSONArray().put(channel())) }
                "publicLiveChannel" -> { assertEquals(setOf("channelId"), fields.keys().asSequence().toSet()); channel() }
                else -> error("Unexpected authenticated operation")
            }
        }
        assertEquals("public-live-ebs", core.publicLiveChannels().single().id)
        assertEquals("public-live-ebs", core.publicLiveChannel("public-live-ebs").id)
        assertEquals(owner, core.account)
    }
    @Test fun resolverCannotReturnAnotherReleasedChannel() = runBlocking {
        val core = legacyProtocolFixture(Store()) { _, _, _ -> channel("public-live-ebsplus") }
        try { core.publicLiveChannel("public-live-ebs"); fail("Mismatched identity must fail") }
        catch (_: IllegalArgumentException) {}
    }
    @Test fun invalidSelectionIsRejectedBeforeNativeDispatch() = runBlocking {
        var calls = 0
        val core = legacyProtocolFixture(Store()) { _, _, _ -> calls++; channel() }
        try { core.publicLiveChannel("https://example.invalid/live.m3u8"); fail("A URL is not a channel identity") }
        catch (_: IllegalArgumentException) {}
        assertEquals(0, calls)
    }
}
