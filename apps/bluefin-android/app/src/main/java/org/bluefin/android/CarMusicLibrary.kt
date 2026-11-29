package org.bluefin.android

import java.util.UUID

/** Browse IDs are scoped to this service and account. No source locations enter the browse tree. */
internal class CarMusicLibrary {
    data class Selection(val owner: Account, val tracks: List<LibraryItem>, val index: Int)

    private var owner: Account? = null
    private val issued = LinkedHashMap<String, Selection>()
    private val handles = mutableMapOf<String, String>()

    private fun bind(account: Account?) {
        if (account != owner) {
            owner = account
            issued.clear()
            handles.clear()
        }
    }

    fun expose(account: Account, items: List<LibraryItem>): List<Pair<String, LibraryItem>> {
        bind(account)
        val tracks = items.asSequence().filter { it.audio && it.id.isNotBlank() }
            .distinctBy { it.id }.take(pageSize).toList()
        return tracks.mapIndexed { index, track ->
            val handle = handles.getOrPut(track.id) { UUID.randomUUID().toString() }
            issued.remove(handle)
            issued[handle] = Selection(account, tracks, index)
            if (issued.size > maxIssued) {
                val eldest = issued.entries.first()
                val previous = eldest.value
                handles.remove(previous.tracks[previous.index].id)
                issued.remove(eldest.key)
            }
            handle to track
        }
    }

    fun select(account: Account?, handle: String): Selection? {
        bind(account)
        return issued[handle]
    }

    companion object {
        const val pageSize = 50
        private const val maxIssued = 500
    }
}
