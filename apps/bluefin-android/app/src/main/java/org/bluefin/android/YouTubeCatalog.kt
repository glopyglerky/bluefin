package org.bluefin.android

import kotlinx.coroutines.CancellationException
import org.json.JSONObject
import java.net.URLEncoder

/** Only the pure shared Rust operation constructs this canonical source. */
internal data class YouTubeCatalogSource private constructor(val kind: String, val id: String, val watchUrl: String) {
    val label get() = if (kind == "playlist") "YouTube playlist" else "YouTube channel"
    companion object {
        fun parse(value: JSONObject): YouTubeCatalogSource {
            require(value.keys().asSequence().toSet() == setOf("schemaVersion","kind","id","watchUrl") &&
                value.get("schemaVersion") == 1) { "The YouTube source is invalid." }
            val kind = value.getString("kind");val id = value.getString("id")
            val url = when (kind) {
                "channel" -> {
                    require(id.matches(Regex("UC[A-Za-z0-9_-]{22}")))
                    "https://www.youtube.com/channel/" + id
                }
                "playlist" -> {
                    require(youtubeSelectionId("playlist",id))
                    "https://www.youtube.com/playlist?list=" + id
                }
                "handle" -> {
                    val points = id.codePoints().toArray()
                    require(points.size in 1..30 && points.none { it in 0xd800..0xdfff || Character.isISOControl(it) || Character.isWhitespace(it) })
                    fun alphanumeric(point: Int) = Character.isAlphabetic(point) || Character.isDigit(point) ||
                        Character.getType(point) in setOf(Character.LETTER_NUMBER.toInt(),Character.OTHER_NUMBER.toInt())
                    require(points.all { alphanumeric(it) || it in listOf('.'.code,'_'.code,'-'.code) })
                    require(alphanumeric(points.first()) && alphanumeric(points.last()))
                    "https://www.youtube.com/@" + URLEncoder.encode(id,"UTF-8")
                }
                else -> error("Unsupported YouTube source.")
            }
            require(value.getString("watchUrl") == url) { "The canonical YouTube source changed." }
            return YouTubeCatalogSource(kind,id,url)
        }
    }
}
internal fun youtubeCatalogCursor(value: String) = value.matches(Regex("[a-f0-9]{32}"))

internal data class YouTubeCatalogRow(val title: String, val selection: YouTubePublicSelection, val eligibility: YouTubeEligibility)
internal data class YouTubeCatalogPage private constructor(val source: YouTubeCatalogSource, val availability: String,
    val items: List<YouTubeCatalogRow>, val nextCursor: String?) {
    val message get() = when (availability) {
        "ready" -> if (items.isEmpty()) "YouTube returned no public videos on this page." else ""
        "notConfigured" -> "The in-app YouTube catalog service is unavailable. Open this source on YouTube."
        "notFound" -> "This YouTube channel or playlist is unavailable or private."
        "cursorExpired" -> "This YouTube page expired. Refresh the source to start again."
        else -> "YouTube could not load this page. Retry or open the original source."
    }
    companion object {
        fun parse(value: JSONObject, expected: YouTubeCatalogSource, now: Long): YouTubeCatalogPage {
            require(value.keys().asSequence().toSet() == setOf("schemaVersion","source","availability","items","nextCursor") &&
                value.get("schemaVersion") == 1) { "The YouTube catalog page is invalid." }
            val source = YouTubeCatalogSource.parse(value.getJSONObject("source"))
            require(source == expected) { "YouTube returned a different source." }
            val availability = value.getString("availability")
            require(availability in setOf("ready","notConfigured","notFound","unavailable","cursorExpired"))
            val cursor = if (value.isNull("nextCursor")) null else value.getString("nextCursor").also { require(youtubeCatalogCursor(it)) }
            val rows = value.getJSONArray("items")
            require(rows.length() <= 20) { "The YouTube page exceeds its supported size." }
            val items = (0 until rows.length()).map { index ->
                val row = rows.getJSONObject(index)
                require(row.keys().asSequence().toSet() == setOf("title","selection","eligibility"))
                val title = row.getString("title")
                require(title.isNotBlank() && title.toByteArray(Charsets.UTF_8).size <= 640 && title.none(Char::isISOControl))
                val selection = YouTubePublicSelection.parse(row.getJSONObject("selection"))
                require(selection.kind == "video" && selection.startSeconds == 0)
                val eligibility = YouTubeEligibility.parse(row.getJSONObject("eligibility"),selection,now)
                require(eligibility.availability == "ready" ||
                    eligibility.videos.isEmpty() && eligibility.checkedAt == null && eligibility.expiresAt == null)
                YouTubeCatalogRow(title,selection,eligibility)
            }
            require(availability == "ready" || items.isEmpty() && cursor == null)
            return YouTubeCatalogPage(source,availability,items,cursor)
        }
    }
}

/** Four visible pages retain provider order, including legitimate duplicate playlist entries. */
internal class YouTubeCatalogWindow(val source: YouTubeCatalogSource) {
    data class Point(val index: Int, val cursor: String?, val start: Int)
    data class Page(val point: Point, val value: YouTubeCatalogPage)
    data class Row(val key: String, val number: Int, val value: YouTubeCatalogRow)
    private val known = mutableListOf(Point(0,null,0))
    private val retained = mutableListOf<Page>()
    private val counts = mutableMapOf<Int,Int>()
    val first get() = known.first()
    val pages get() = retained.toList()
    val rows get() = retained.flatMap { page -> page.value.items.mapIndexed { index, row ->
        Row(page.point.index.toString()+"/"+index, page.point.start+index+1, row)
    } }
    val earlier get() = retained.firstOrNull()?.point?.index?.takeIf { it > 0 }?.let { known[it-1] }
    val next get() = retained.lastOrNull()?.let { after(it.point) }
    fun after(point: Point): Point? = known.getOrNull(point.index+1)
    fun accept(point: Point, page: YouTubeCatalogPage) {
        require(known.getOrNull(point.index) == point && page.source == source && page.availability == "ready")
        if (counts.containsKey(point.index)) {
            require(counts[point.index] == page.items.size) {
                "This YouTube catalog changed. Refresh to load its current order."
            }
            // A refetch receives a new opaque continuation even when the page is
            // unchanged. Rehydrate its rows without discarding later positions,
            // their input cursors, or the already discovered terminal boundary.
        } else {
            require(point.index == known.lastIndex) { "This YouTube page is outside the current browse window." }
            page.nextCursor?.let { cursor ->
                require(known.none { it.cursor == cursor }) { "YouTube repeated a page cursor." }
                require(point.index < 2047) { "This source exceeds the current browse window. Open its original YouTube page." }
                known.add(Point(point.index+1,cursor,point.start+page.items.size))
            }
            counts[point.index] = page.items.size
        }
        retained.removeAll { it.point.index == point.index }
        retained.add(Page(point,page));retained.sortBy { it.point.index }
        while (retained.size > 4) {
            if (retained.first().point.index == point.index) retained.removeAt(retained.lastIndex)
            else retained.removeAt(0)
        }
    }
}

/** Follow filtered empty pages without claiming an early end or fetching indefinitely. */
internal suspend fun loadYouTubeCatalogPages(window: YouTubeCatalogWindow, start: YouTubeCatalogWindow.Point,
    current: () -> Boolean, loader: suspend (String?) -> YouTubeCatalogPage,
    received: (YouTubeCatalogPage) -> Unit) {
    var point = start
    repeat(5) {
        if (!current()) throw CancellationException("This YouTube source is no longer active.")
        val page = loader(point.cursor)
        if (!current()) throw CancellationException("This YouTube source is no longer active.")
        if (page.availability == "ready") window.accept(point,page)
        received(page)
        val next = window.after(point)
        if (page.availability != "ready" || page.items.isNotEmpty() || next == null) return
        point = next
    }
    error("YouTube returned several empty pages. Retry this page or refresh the source.")
}
