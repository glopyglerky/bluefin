package org.bluefin.android

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive

internal data class FreeLibraryPoint(val index: Int, val cursor: String?, val start: Int)
/** Four resident pages, with bounded cursor markers for scrolling back through complete catalogs. */
internal class FreeLibraryWindow(val sourceId: String, initialCursor: String? = null) {
    val known = mutableListOf(FreeLibraryPoint(0, initialCursor, 0))
    private val counts = mutableMapOf<Int, Int>()
    private val pages = sortedMapOf<Int, FreeLibraryPage>()
    val items get() = pages.values.flatMap { it.items }.distinctBy { it.key }
    val residentIndices get() = pages.keys.toList()
    val earlier get() = pages.firstKeyOrNull()?.let { known.getOrNull(it - 1) }
    val next get() = pages.lastKeyOrNull()?.let { known.getOrNull(it + 1) }
    private fun <V> java.util.SortedMap<Int, V>.firstKeyOrNull() = if (isEmpty()) null else firstKey()
    private fun <V> java.util.SortedMap<Int, V>.lastKeyOrNull() = if (isEmpty()) null else lastKey()
    fun accept(point: FreeLibraryPoint, page: FreeLibraryPage) {
        require(known.getOrNull(point.index) == point && page.sourceId == sourceId)
        val count = counts[point.index]
        if (count != null) {
            check(count == page.items.size) { "This catalog page changed size. Refresh to preserve its order." }
        } else {
            check(point.index == known.lastIndex)
            page.nextCursor?.let { cursor ->
                check(known.size < 2048 && known.none { it.cursor == cursor }) { "This catalog repeated a page or exceeded the navigation limit. Refresh the source." }
                known += FreeLibraryPoint(point.index + 1, cursor, point.start + page.items.size)
            }
            counts[point.index] = page.items.size
        }
        pages[point.index] = page.copy(nextCursor = known.getOrNull(point.index + 1)?.cursor)
        var left = point.index; var right = point.index
        while (pages.containsKey(left - 1)) left--
        while (pages.containsKey(right + 1)) right++
        pages.keys.toList().filter { it < left || it > right }.forEach { pages.remove(it) }
        while (pages.size > 4) {
            if (pages.firstKey() == point.index) pages.remove(pages.lastKey()) else pages.remove(pages.firstKey())
        }
    }
}
internal suspend fun loadFreeLibraryPages(window: FreeLibraryWindow, initial: FreeLibraryPoint,
    current: () -> Boolean, fetch: suspend (String?) -> FreeLibraryPage, publish: () -> Unit,
    retryPoint: (FreeLibraryPoint) -> Unit = {}) {
    var point = initial
    repeat(5) {
        currentCoroutineContext().ensureActive()
        if (!current()) throw CancellationException("The source view changed.")
        // A failed backfill must retry this actual cursor, even after empty pages.
        retryPoint(point)
        val page = fetch(point.cursor)
        currentCoroutineContext().ensureActive()
        if (!current()) throw CancellationException("The source view changed.")
        window.accept(point, page); publish()
        val next = window.known.getOrNull(point.index + 1)
        if (page.items.isNotEmpty() || next == null) return
        point = next
    }
    currentCoroutineContext().ensureActive()
    if (!current()) throw CancellationException("The source view changed.")
    // The user may explicitly continue after the bounded empty-page traversal.
    retryPoint(point)
    error("This source returned five empty pages. Retry the next page or refresh the source.")
}
