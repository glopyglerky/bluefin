package org.bluefin.android

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Pure mapping and actual CoreClient ownership seams. No device or live-account qualification. */
class MusicLibraryTest {
    private val account = Account("https://music.invalid/base", "listener", "fixture-private-token", "installation")
    private fun store() = object : CleanupStore {
        private var value = CleanupState(account)
        override fun load() = value
        override fun begin() = Unit
        override fun write(state: CleanupState) { value = state }
        override fun end() = Unit
    }
    private fun song(id: String = "one") = JSONObject().put("Id", id).put("Type", "Audio")
        .put("Name", "First Song").put("Artists", JSONArray().put("Artist")).put("Genres", JSONArray().put("Jazz"))
    private fun indexReply(total: Int) = JSONObject().put("revision", total.toString()).put("total", total)
        .put("counts", JSONObject().put("artists", 0).put("albums", 0).put("tracks", total).put("playlists", 0))
        .put("conflicts", JSONArray()).put("excludedProviders", JSONArray())
    private fun pageReply() = JSONObject().put("items", JSONArray()).put("total", 0).put("hasMore", false)

    @Test fun handoffKeepsServerBasePathAndNeverAdmitsCredentialsOrRedirects() {
        assertEquals("https://music.invalid/base/web/bluefin/?music-services=1", musicServicesAddress(account.server))
        assertEquals("https://music.invalid/web/bluefin/?music-services=1", musicServicesAddress("https://music.invalid/"))
        for (raw in listOf("http://music.invalid", "https://u:p@music.invalid", "https://music.invalid/?token=x",
            "https://music.invalid/#token", "https://music.invalid/base/../other", "https://music.invalid/%2e%2e/other",
            "https://music.invalid/base\\other")) assertNull(raw, musicServicesAddress(raw))
        assertFalse(checkNotNull(musicServicesAddress(account.server)).contains(account.token))
    }

    @Test fun envelopeAllowsOnlyLocalContractsWithLargeReplaceButOrdinarySmallQueries() {
        val observations = JSONArray().put(JSONObject().put("title", "x".repeat(70000)))
        val replace = localMusicEnvelope("musicLibraryReplace", JSONObject().put("context", "fixture").put("observations", observations))
        assertEquals("musicLibraryReplace", replace.getString("operation"))
        assertTrue(runCatching { localMusicEnvelope("musicLibrarySearch", JSONObject().put("context", "fixture").put("query", "x".repeat(70000))) }.isFailure)
        assertTrue(runCatching { localMusicEnvelope("items", JSONObject()) }.isFailure)
        for (field in listOf("token", "server", "cacheRoot", "userId", "operation", "clientPlatform")) {
            assertTrue(field, runCatching { localMusicEnvelope("musicLibraryPage", JSONObject().put("context", "fixture").put(field, "forbidden")) }.isFailure)
        }
    }

    @Test fun exactMusicIdsStayTypedAndUnsupportedProviderMetadataNeverEntersTheIndex() {
        val recording = "11111111-1111-4111-8111-111111111111"
        val row = checkNotNull(musicObservation(song().put("ProviderIds", JSONObject()
            .put("MusicBrainzRecording", recording).put("MusicBrainzArtist", recording).put("MusicBrainzTrack", "22222222-2222-4222-8222-222222222222")
            .put("Spotify", "not-permitted").put("AppleMusic", "12345")), account.scope))
        assertEquals("Audio:one", row.getJSONObject("source").getString("id"))
        val identities = row.getJSONArray("identities")
        assertEquals(2, identities.length())
        assertEquals("musicbrainzRecording", identities.getJSONObject(0).getString("namespace"))
        assertEquals("appleMusicCatalog", identities.getJSONObject(1).getString("namespace"))
        assertFalse(row.toString().contains("not-permitted"))
        assertFalse(row.toString().contains("22222222-2222-4222-8222-222222222222"))
        val artist = checkNotNull(musicObservation(JSONObject().put("Id", "artist").put("Name", "Artist").put("Type", "MusicArtist"), account.scope))
        assertEquals(0, artist.getJSONArray("identities").length())
    }

    @Test fun identityMetadataIsNeverShortenedToMakeDistinctTitlesOrArtistsMerge() {
        assertNull(musicObservation(song().put("Name", "x".repeat(1025)), account.scope))
        assertNull(musicObservation(song().put("Artists", JSONArray().put("x".repeat(513))), account.scope))
        assertNull(musicObservation(song().put("Artists", JSONArray((0..16).map { "Artist $it" })), account.scope))
        assertNull(musicObservation(song().put("Name", JSONObject.NULL), account.scope))
        assertNull(musicObservation(song().put("Album", 123), account.scope))
        assertNull(musicObservation(JSONObject().put("Id", "video").put("Name", "Video playlist").put("Type", "Playlist").put("MediaType", "Video"), account.scope))
        val title = "歌".repeat(300)
        assertEquals(title, checkNotNull(musicObservation(song().put("Name", title), account.scope)).getString("title"))
    }

    @Test fun localCallsCarryNoAccountOrEnvironmentAndRejectRetiredLease() = runBlocking {
        val calls = mutableListOf<Pair<String, JSONObject>>()
        val core = legacyProtocolFixture(store()) { operation, fields, owner ->
            assertNull(owner)
            assertFalse(fields.has("token")); assertFalse(fields.has("server")); assertFalse(fields.has("cacheRoot"))
            calls += operation to JSONObject(fields.toString()); pageReply()
        }
        val first = core.acquireLocalMusic(account)
        core.localMusicCall(first, "musicLibraryPage", JSONObject().put("context", first.context).put("revision", "1"))
        val second = core.acquireLocalMusic(account)
        assertTrue(second.generation > first.generation)
        assertEquals(first.context, second.context)
        assertTrue(runCatching { core.localMusicCall(first, "musicLibraryReplace", JSONObject().put("context", first.context).put("observations", JSONArray())) }.isFailure)
        val before = calls.size
        core.releaseLocalMusic(first)
        assertEquals("Old disposal must not clear the new owner", before, calls.size)
        core.releaseLocalMusic(second)
        assertEquals("musicLibraryClear", calls.last().first)
    }

    @Test fun viewEpochIsCheckedInsideTheLocalMutexBeforeAReplacementCanPublish() = runBlocking {
        var invoked = 0
        val core = legacyProtocolFixture(store()) { _, _, _ -> invoked++; pageReply() }
        val owner = core.acquireLocalMusic(account)
        assertTrue(runCatching { core.localMusicCall(owner, "musicLibraryReplace",
            JSONObject().put("context", owner.context).put("observations", JSONArray())) { false } }.isFailure)
        assertEquals(0, invoked)
        assertTrue(runCatching { core.acquireLocalMusic(account.copy(token = "new-session")) }.isFailure)
    }

    @Test fun retiredAccountCanClearItsOwnLeaseWithoutSigningInAgain() = runBlocking {
        val calls = mutableListOf<String>()
        val core = legacyProtocolFixture(store()) { operation, _, owner -> assertNull(owner); calls += operation; pageReply() }
        val lease = core.acquireLocalMusic(account)
        core.beginSignOut()
        assertNull(core.account)
        assertTrue(runCatching { core.localMusicCall(lease, "musicLibraryPage", JSONObject().put("context", lease.context).put("revision", "1")) }.isFailure)
        core.releaseLocalMusic(lease)
        assertEquals(listOf("musicLibraryClear"), calls)
    }

    @Test fun progressivePagesPublishLocallyAndCachedSearchDoesNotWaitForProviderHttp() = runBlocking {
        val secondPage = CountDownLatch(1)
        val release = CountDownLatch(1)
        val searched = CompletableDeferred<Unit>()
        val starts = mutableListOf<Int>()
        val core = legacyProtocolFixture(store()) { operation, fields, owner ->
            when (operation) {
                "items" -> {
                    assertEquals(account, owner)
                    assertTrue(fields.getBoolean("musicLibraryFields"))
                    assertEquals("Audio,MusicAlbum,MusicArtist,Playlist", fields.getString("includeItemTypes"))
                    assertFalse(fields.has("searchTerm"))
                    val start = fields.getInt("startIndex")
                    starts += start
                    if (start > 0) { secondPage.countDown(); assertTrue(release.await(5, TimeUnit.SECONDS)) }
                    JSONObject().put("Items", JSONArray((0 until if (start == 0) 100 else 1).map { song("song" + (start + it)) }))
                        .put("TotalRecordCount", 101)
                }
                "musicLibraryReplace" -> { assertNull(owner); indexReply(fields.getJSONArray("observations").length()) }
                "musicLibrarySearch" -> { assertNull(owner); assertEquals("First", fields.getString("query")); searched.complete(Unit); pageReply() }
                else -> pageReply()
            }
        }
        val library = AndroidMusicLibrary(core, account, this)
        try {
            library.resume()
            assertTrue(withContext(Dispatchers.IO) { secondPage.await(5, TimeUnit.SECONDS) })
            assertEquals(100, library.indexed); assertTrue(library.incomplete)
            library.search("First")
            withTimeout(2000) { searched.await() }
            release.countDown()
            withTimeout(5000) { while (library.busy) delay(10) }
            assertEquals(listOf(0, 100), starts); assertEquals(101, library.indexed); assertFalse(library.incomplete)
        } finally { release.countDown(); library.retire() }
    }

    @Test fun aFailedPageKeepsItsCachedIndexAndExplicitIncompleteState() = runBlocking {
        val core = legacyProtocolFixture(store()) { operation, fields, _ ->
            when (operation) {
                "items" -> {
                    if (fields.getInt("startIndex") > 0) error("Fixture unavailable page")
                    JSONObject().put("Items", JSONArray().put(song())).put("TotalRecordCount", 2)
                }
                "musicLibraryReplace" -> indexReply(1)
                else -> pageReply()
            }
        }
        val library = AndroidMusicLibrary(core, account, this)
        try {
            library.resume()
            withTimeout(5000) { while (library.busy) delay(10) }
            assertEquals(1, library.indexed); assertTrue(library.incomplete); assertNotNull(library.message); assertNotNull(library.revision)
        } finally { library.retire() }
    }

    @Test fun accountRetirementRejectsAnAlreadyRunningLocalReply() = runBlocking<Unit> {
        val started = CountDownLatch(1)
        val release = CountDownLatch(1)
        val core = legacyProtocolFixture(store()) { operation, _, _ ->
            if (operation == "musicLibraryPage") { started.countDown(); assertTrue(release.await(5, TimeUnit.SECONDS)) }
            pageReply()
        }
        val owner = core.acquireLocalMusic(account)
        val reply = async { runCatching { core.localMusicCall(owner, "musicLibraryPage",
            JSONObject().put("context", owner.context).put("revision", "1")) } }
        try {
            assertTrue(withContext(Dispatchers.IO) { started.await(5, TimeUnit.SECONDS) })
            core.beginSignOut()
            release.countDown()
            assertTrue(reply.await().isFailure)
            core.releaseLocalMusic(owner)
        } finally { release.countDown() }
    }

    @Test fun leavingMusicDropsALateSourcePageBeforeItCanReplaceTheIndex() = runBlocking {
        val started = CountDownLatch(1)
        val release = CountDownLatch(1)
        var replacements = 0
        val core = legacyProtocolFixture(store()) { operation, _, _ ->
            when (operation) {
                "items" -> {
                    started.countDown(); assertTrue(release.await(5, TimeUnit.SECONDS))
                    JSONObject().put("Items", JSONArray().put(song())).put("TotalRecordCount", 1)
                }
                "musicLibraryReplace" -> { replacements++; indexReply(1) }
                else -> pageReply()
            }
        }
        val library = AndroidMusicLibrary(core, account, this)
        try {
            library.resume()
            assertTrue(withContext(Dispatchers.IO) { started.await(5, TimeUnit.SECONDS) })
            library.pause(); release.countDown()
            delay(50)
            assertEquals(0, replacements); assertNull(library.revision)
        } finally { release.countDown(); library.retire() }
    }

    @Test fun progressiveRevisionsPreserveTheSelectedPageOrClampWhenMergedAway() = runBlocking {
        for (finalTotal in listOf(201, 50)) {
            val thirdPage = CountDownLatch(1)
            val release = CountDownLatch(1)
            var visible = 0
            val core = legacyProtocolFixture(store()) { operation, fields, _ ->
                when (operation) {
                    "items" -> {
                        val start = fields.getInt("startIndex")
                        if (start == 200) { thirdPage.countDown(); assertTrue(release.await(5, TimeUnit.SECONDS)) }
                        JSONObject().put("Items", JSONArray((0 until minOf(100, 201 - start)).map { song("song" + (start + it)) }))
                            .put("TotalRecordCount", 201)
                    }
                    "musicLibraryReplace" -> {
                        val size = fields.getJSONArray("observations").length()
                        visible = if (size == 201) finalTotal else size
                        indexReply(visible)
                    }
                    "musicLibraryPage" -> {
                        val start = fields.getInt("offset")
                        val rows = JSONArray((start until minOf(visible, start + 100)).map { id ->
                            JSONObject().put("id", "entity:$id").put("kind", "track").put("title", "Song $id")
                                .put("artists", JSONArray().put("Artist")).put("available", true)
                                .put("sources", JSONArray().put(JSONObject().put("provider", "personalLibrary")
                                    .put("account", account.scope).put("id", "Audio:song$id")))
                        })
                        JSONObject().put("items", rows).put("total", visible).put("hasMore", start + 100 < visible)
                    }
                    else -> pageReply()
                }
            }
            val library = AndroidMusicLibrary(core, account, this)
            try {
                library.resume()
                assertTrue(withContext(Dispatchers.IO) { thirdPage.await(5, TimeUnit.SECONDS) })
                library.next()
                withTimeout(2000) { while (library.rows.firstOrNull()?.sources?.firstOrNull() != "Audio:song100") delay(10) }
                assertEquals(100, library.offset)
                release.countDown()
                withTimeout(5000) { while (library.busy) delay(10) }
                assertEquals(if (finalTotal == 201) 100 else 0, library.offset)
                assertEquals(finalTotal, library.total)
                assertEquals(if (finalTotal == 201) "Audio:song100" else "Audio:song0", library.rows.first().sources.first())
            } finally { release.countDown(); library.retire() }
        }
    }

}
