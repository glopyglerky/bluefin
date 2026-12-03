package org.bluefin.android

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class PublicLiveDirectoryTest {
    private val access=PublicLiveAccess(true,true,"US",7)
    private fun channel(number:Int=1)=JSONObject().put("id","public-live-iptv-"+"%024x".format(number))
        .put("name","Public channel $number").put("description","Programmes and access follow the broadcaster")
        .put("streamUrl","https://stream.broadcaster.example.org/live$number.m3u8?channel=news")
        .put("sourceUrl","https://broadcaster.example.org/").put("licenseUrl","https://github.com/iptv-org/iptv#legal")
        .put("credit","Directory data does not grant broadcast reuse rights").put("country","US").put("categories",JSONArray(listOf("news")))
    private fun page(start:Int,count:Int,next:String?=null)=JSONObject().put("schema",1).put("providerId","iptv-org")
        .put("items",JSONArray((start until start+count).map(::channel))).put("nextCursor",next?:JSONObject.NULL)
        .put("total",200).put("sourceUrl","https://iptv-org.github.io/").put("notice","Broadcaster rights and regional restrictions apply")
    private class Store(owner:Account?=null):CleanupStore {
        var state=CleanupState(owner=owner)
        override fun load()=state
        override fun begin(){}
        override fun write(state:CleanupState){this.state=state}
        override fun end(){}
    }
    @Test fun directoryMetadataUsesOpaqueIdentityPublicHlsAndExactRightsNotice() {
        val value=PublicLiveChannel.parseDirectory(channel())
        assertTrue(publicDirectoryIdentity(value.id));assertEquals("TvChannel",value.item.type)
        for (bad in listOf(channel().put("streamUrl","https://127.0.0.1/live.m3u8"),channel().put("streamUrl","https://broadcaster.example.org/live.m3u8?TOKEN=secret"),
            channel().put("id","https://broadcaster.example.org/live.m3u8"),channel().put("headers",JSONObject()),channel().put("licenseUrl","https://creativecommons.org/publicdomain/zero/1.0/")))
            assertThrows(IllegalArgumentException::class.java){PublicLiveChannel.parseDirectory(bad)}
    }
    @Test fun directoryPagesRetainFortyRowsAndScopedCursorBounds() {
        assertEquals(40,PublicLiveDirectoryPage.parse(page(1,40,"iptv:40:"+"a".repeat(16))).items.size)
        for (bad in listOf(page(1,41),page(1,1,"iptv:41:"+"a".repeat(16)),page(1,1,"https://provider.example.org/page")))
            assertThrows(IllegalArgumentException::class.java){PublicLiveDirectoryPage.parse(bad)}
    }
    @Test fun directoryBrowseAndFreshPlanNeverInheritTheConnectedAccount()=runBlocking {
        val owner=Account("https://private.example.org","viewer","private-token","device")
        val seen=mutableListOf<String>()
        val core=legacyProtocolFixture(Store(owner)){operation,fields,account->
            assertNull(account);assertFalse(fields.has("server"));assertFalse(fields.has("token"));assertFalse(fields.has("streamUrl"))
            seen+=operation
            when(operation){
                "publicLiveDirectoryBrowse"->{assertEquals("US",fields.getString("country"));assertEquals("news",fields.getString("query"));page(1,1)}
                "publicLiveDirectoryPlan"->{assertEquals("US",fields.getString("country"));assertEquals(channel().getString("id"),fields.getString("channelId"));channel().put("streamUrl","https://new.broadcaster.example.org/current.m3u8")}
                else->error("Unexpected private operation")
            }
        }
        val selected=core.publicLiveDirectory(access,"news",null){true}.items.single()
        val plan=core.publicLiveChannel(selected.id,access){true}
        assertEquals("https://new.broadcaster.example.org/current.m3u8",plan.streamUrl)
        assertEquals(listOf("publicLiveDirectoryBrowse","publicLiveDirectoryPlan"),seen);assertEquals(owner,core.account)
    }
    @Test fun sourceOffMissingSelectionAndLateRepliesCannotStartDirectoryPlayback()=runBlocking {
        var calls=0;var current=true
        val core=CoreClient(Store()){_,_,_->calls++;current=false;channel()}
        val id=channel().getString("id")
        for (blocked in listOf<PublicLiveAccess?>(null,access.copy(enabled=false),access.copy(directoryEnabled=false))) {
            try{core.publicLiveChannel(id,blocked){true};fail("Disabled source cannot plan")}catch(_:IllegalArgumentException){}
        }
        assertEquals(0,calls)
        try{core.publicLiveChannel(id,access){current};fail("Retired selection")}catch(_:CancellationException){}
        assertEquals(1,calls)
    }
    @Test fun exactDirectoryIdentityCannotChangeAndRepeatedSelectionGetsANewOccurrence()=runBlocking {
        val core=CoreClient(Store()){_,_,_->channel(2)}
        try{core.publicLiveChannel(channel(1).getString("id"),access){true};fail("Wrong channel")}catch(_:IllegalArgumentException){}
        val selected=PublicLiveChannel.parseDirectory(channel())
        assertNotEquals(PublicLivePlayback(selected,access).key,PublicLivePlayback(selected,access).key)
        assertFalse(access.copy(directoryEnabled=false).permits(selected.id))
        assertTrue(access.copy(directoryEnabled=false).permits("public-live-ebs"))
    }
    @Test fun directoryWindowRehydratesEarlierRangeWithoutGrowingResidentRows() {
        val window=PublicLiveDirectoryWindow()
        repeat(6){index->window.accept(window.known[index],PublicLiveDirectoryPage.parse(page(index*20+1,20,if(index<5)"iptv:"+((index+1)*40)+":"+"a".repeat(16) else null)))}
        assertEquals(80,window.items.size);val markers=window.known.toList()
        window.accept(window.known[1],PublicLiveDirectoryPage.parse(page(21,20,"iptv:80:"+"b".repeat(16))))
        assertEquals(markers,window.known);assertTrue(window.items.size<=160)
        assertEquals(0,window.earlier?.index);assertEquals(5,window.next?.index)
    }
    @Test fun freshDirectoryPlanRejectsAChangedBroadcasterCountry() = runBlocking {
        var calls = 0
        val core = CoreClient(Store()) { operation, fields, owner ->
            assertEquals("publicLiveDirectoryPlan", operation)
            assertNull(owner)
            assertEquals("US", fields.getString("country"))
            calls++
            channel().put("country", "CA")
        }
        try {
            core.publicLiveChannel(channel().getString("id"), access) { true }
            fail("A current-country selection cannot publish another country's channel")
        } catch (expected: IllegalArgumentException) {
            assertTrue(expected.message!!.contains("broadcaster country"))
        }
        assertEquals(1, calls)
    }
}
