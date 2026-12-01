package org.bluefin.android

import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class CatalogLibraryTest {
    @Test fun videoKeepsVerifiedIdentityUntilExplicitConflict() {
        val imdb = "tt0133093"
        val partial = PublicTitleSources.parse(JSONObject("""{"imdbIds": []}"""))
        val ambiguous = PublicTitleSources.parse(JSONObject("""{"imdbIds": [], "catalogIdentity": null}"""))
        val match = PublicTitleSources.parse(JSONObject("""{
          "catalogIdentity": {"kind":"series","ids":[{"source":"tmdb","id":"603"}]}
        }"""))
        assertEquals(listOf(CatalogIdentifier("imdb", imdb)),
            videoCatalogLibraryIdentity("series", null, imdb, partial)?.ids)
        assertEquals(setOf(CatalogIdentifier("tmdb", "603"), CatalogIdentifier("imdb", imdb)),
            videoCatalogLibraryIdentity("series", null, imdb, match)?.ids?.toSet())
        assertNull(videoCatalogLibraryIdentity("series", null, imdb, ambiguous))
        assertNull(videoCatalogLibraryIdentity("movie", null, imdb, match))
        val conflict = match.copy(imdbIds = setOf("tt5555555"))
        assertNull(videoCatalogLibraryIdentity("series", null, imdb, conflict))
    }

    @Test fun exactLookupUsesOwnedTransportAndServerCursorBeyondLoadedSearch() = runBlocking {
        val account = Account("https://catalog.invalid", "owner", "fixture", "device")
        val state = CleanupState(account)
        val store = object : CleanupStore {
            override fun load() = state
            override fun begin() = Unit
            override fun write(state: CleanupState) = Unit
            override fun end() = Unit
        }
        val title = CatalogIdentity("movie", listOf(CatalogIdentifier("tmdb", "603")))
        val starts = mutableListOf<Int>()
        val core = legacyProtocolFixture(store) { operation, fields, owner ->
            assertEquals("items", operation)
            assertEquals(account, owner)
            assertEquals(title, CatalogIdentity.parse(fields.getJSONObject("catalogIdentity")))
            assertEquals(catalogLibraryPageSize, fields.getInt("limit"))
            assertFalse(fields.has("searchTerm"))
            assertFalse(fields.has("parentId"))
            val start = fields.getInt("startIndex")
            starts += start
            if (start == 0) JSONObject("""{"Items":[],"NextStartIndex":60}""")
            else JSONObject("""{"Items":[{"Id":"owned","Name":"The Matrix","Type":"Movie"}],"NextStartIndex":null}""")
        }
        val first = core.catalogLibraryPage(account, title, 0)
        assertTrue(first.items.isEmpty())
        val later = core.catalogLibraryPage(account, title, checkNotNull(first.next))
        assertTrue(later.items.single().playable)
        assertEquals("owned", later.items.single().id)
        assertNull(later.next)
        assertTrue(runCatching { core.catalogLibraryPage(account.copy(token = "stale"), title, 0) }.isFailure)
        assertEquals(listOf(0, 60), starts)
    }

    @Test fun cursorRejectsUnfilteredAndNonAdvancingResponses() {
        assertTrue(runCatching { CatalogLibraryPage.parse(JSONObject("""{"Items":[]}"""), 0) }.isFailure)
        assertTrue(runCatching {
            CatalogLibraryPage.parse(JSONObject("""{"Items":[],"NextStartIndex":60}"""), 60)
        }.isFailure)
    }

    @Test fun selectedFilmRetainsEveryCanonicalConstraintThroughPartialEnrichment() {
        val selected = PublicFilmTitle.parse(JSONObject("""{"results":[{
          "id":"Q1","title":"Selected film","imdbId":"tt0133093",
          "catalogIdentity":{"kind":"movie","ids":[
            {"source":"TMDB","id":"603"},{"source":"IMDB","id":"TT0133093"}]}
        }]}""")).single()
        val expected = setOf(CatalogIdentifier("tmdb", "603"), CatalogIdentifier("imdb", "tt0133093"))
        for (remaining in expected) {
            val detail = PublicTitleSources.parse(JSONObject().put("catalogIdentity",
                CatalogIdentity("movie", listOf(remaining)).json()))
            assertEquals(expected,
                videoCatalogLibraryIdentity("movie", selected.details, null, detail)?.ids?.toSet())
        }
        val conflict = PublicTitleSources.parse(JSONObject().put("catalogIdentity",
            CatalogIdentity("movie", listOf(CatalogIdentifier("tmdb", "604"))).json()))
        assertNull(videoCatalogLibraryIdentity("movie", selected.details, null, conflict))
    }

    @Test fun refusedSelectedIdentityCannotBeReplacedByValidEnrichment() {
        val detail = PublicTitleSources.parse(JSONObject().put("catalogIdentity",
            CatalogIdentity("movie", listOf(CatalogIdentifier("imdb", "tt0133093"))).json()))
        val refused = listOf(
            "explicit null" to JSONObject.NULL,
            "ambiguous" to JSONObject("""{"kind":"movie","ids":[{"source":"tmdb","id":"603"},{"source":"tmdb","id":"604"}]}"""),
            "malformed" to JSONObject("""{"kind":"movie","ids":[{"source":"tmdb","id":"invalid"}]}"""),
            "wrong type" to JSONObject("""{"kind":"series","ids":[{"source":"tmdb","id":"603"}]}""")
        )
        for ((label, raw) in refused) {
            val row = JSONObject().put("id", "Q1").put("title", "Selected film").put("catalogIdentity", raw)
            val selected = PublicFilmTitle.parse(JSONObject().put("results", JSONArray().put(row))).single()
            assertNull(label, videoCatalogLibraryIdentity("movie", selected.details, null, detail))
        }
    }
}
