package org.bluefin.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CarMusicLibraryTest {
    private val first = Account("https://example.org", "first", "first-token", "device")
    private val second = first.copy(userId = "second", token = "second-token")
    private fun audio(id: String) = LibraryItem(id, "Track $id", "Audio")

    @Test fun browseIssuesOpaqueHandlesForDistinctAudioAndRetainsQueueOrder() {
        val library = CarMusicLibrary()
        val exposed = library.expose(first, listOf(audio("a"), LibraryItem("v", "Video", "Movie"), audio("b"), audio("a")))
        assertEquals(listOf("a", "b"), exposed.map { it.second.id })
        assertFalse(exposed.any { (handle, item) -> handle == item.id })
        val selection = library.select(first, exposed.last().first)
        assertEquals(listOf("a", "b"), selection?.tracks?.map { it.id })
        assertEquals(1, selection?.index)
        assertNull(library.select(first, "b"))
    }

    @Test fun switchingAccountsOrReplacingCredentialsInvalidatesPreviousHandles() {
        val library = CarMusicLibrary()
        val prior = library.expose(first, listOf(audio("shared-id"))).single().first
        assertNull(library.select(second, prior))
        val replacement = library.expose(first, listOf(audio("shared-id"))).single().first
        assertNotEquals(prior, replacement)
        assertNull(library.select(first.copy(token = "replacement"), replacement))
        val signedIn = library.expose(first, listOf(audio("shared-id"))).single().first
        assertNull(library.select(null, signedIn))
        assertNull(library.select(first, signedIn))
    }

    @Test fun repeatedPagesKeepHandlesStableAndOldPagesExpire() {
        val library = CarMusicLibrary()
        val tracks = (0 until 70).map { audio("starting-$it") }
        val page = library.expose(first, tracks)
        val initial = page.first().first
        assertEquals(CarMusicLibrary.pageSize, page.size)
        assertEquals(initial, library.expose(first, tracks).first().first)
        repeat(10) { offset ->
            library.expose(first, (0 until CarMusicLibrary.pageSize).map { audio("page-$offset-track-$it") })
        }
        assertNull(library.select(first, initial))
    }
}
