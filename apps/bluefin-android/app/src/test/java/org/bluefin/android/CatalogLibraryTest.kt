package org.bluefin.android

import kotlinx.coroutines.runBlocking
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
        val core = CoreClient(store) { operation, fields, owner ->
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
}
