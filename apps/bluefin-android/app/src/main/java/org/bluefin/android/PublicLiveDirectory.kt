package org.bluefin.android

import android.content.Context
import android.content.SharedPreferences
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import org.json.JSONObject
import java.net.URI

internal fun publicDirectoryIdentity(id: String) = id.matches(Regex("public-live-iptv-[0-9a-f]{24}"))
data class PublicLiveAccess(val enabled: Boolean, val directoryEnabled: Boolean, val country: String, val revision: Long) {
    fun permits(id: String) = enabled && (id in setOf("public-live-ebs", "public-live-ebsplus") || directoryEnabled && publicDirectoryIdentity(id))
    fun request() = JSONObject().put("providerId", "iptv-org").put("enabled", directoryEnabled).put("freeTVEnabled", enabled)
}
data class PublicLivePlayback(val channel: PublicLiveChannel, val access: PublicLiveAccess,
    val occurrence: String = java.util.UUID.randomUUID().toString()) {
    init { require(access.permits(channel.id)) }
    val key get() = channel.id + "/" + occurrence
}
internal data class PublicLiveDirectoryPage(val items: List<PublicLiveChannel>, val nextCursor: String?, val total: Int, val notice: String) {
    companion object {
        fun parse(value: JSONObject): PublicLiveDirectoryPage {
            require(value.getInt("schema") == 1 && value.getString("providerId") == "iptv-org" &&
                value.getString("sourceUrl") == "https://iptv-org.github.io/")
            val rows = value.getJSONArray("items"); require(rows.length() <= 40)
            val items = (0 until rows.length()).map { PublicLiveChannel.parseDirectory(rows.getJSONObject(it)) }
            require(items.map { it.id }.distinct().size == items.size)
            val total = value.getInt("total"); require(total in items.size..50000)
            val cursor = value.optString("nextCursor").takeIf { it.isNotEmpty() && it != "null" }
            require(cursor == null || cursor.matches(Regex("iptv:[1-9][0-9]{0,4}:[0-9a-f]{16}")) &&
                cursor.split(':')[1].toInt().let { it in 40..50000 && it % 40 == 0 })
            val notice = value.getString("notice"); require(notice.length <= 2048 && notice.none(Char::isISOControl))
            return PublicLiveDirectoryPage(items, cursor, total, notice)
        }
    }
}
internal class PublicLiveDirectoryWindow {
    val known = mutableListOf(FreeLibraryPoint(0, null, 0))
    private val counts = mutableMapOf<Int, Int>()
    private val pages = sortedMapOf<Int, PublicLiveDirectoryPage>()
    val items get() = pages.values.flatMap { it.items }.distinctBy { it.id }
    val earlier get() = if (pages.isEmpty()) null else known.getOrNull(pages.firstKey() - 1)
    val next get() = if (pages.isEmpty()) null else known.getOrNull(pages.lastKey() + 1)
    fun accept(point: FreeLibraryPoint, page: PublicLiveDirectoryPage) {
        require(known.getOrNull(point.index) == point)
        if (counts.containsKey(point.index)) check(counts[point.index] == page.items.size) { "The channel page changed. Refresh the directory." }
        else {
            check(point.index == known.lastIndex)
            page.nextCursor?.let { cursor ->
                check(known.size < 1251 && known.none { it.cursor == cursor }) { "The directory repeated a page. Refresh channels." }
                known += FreeLibraryPoint(point.index + 1, cursor, point.start + page.items.size)
            }
            counts[point.index] = page.items.size
        }
        pages[point.index] = page
        var left = point.index; var right = point.index
        while (pages.containsKey(left - 1)) left--
        while (pages.containsKey(right + 1)) right++
        pages.keys.toList().filter { it < left || it > right }.forEach { pages.remove(it) }
        while (pages.size > 4) { if (pages.firstKey() == point.index) pages.remove(pages.lastKey()) else pages.remove(pages.firstKey()) }
    }
}
internal suspend fun CoreClient.publicLiveDirectory(access: PublicLiveAccess, query: String?, cursor: String?, current: () -> Boolean): PublicLiveDirectoryPage {
    currentCoroutineContext().ensureActive()
    if (!current()) throw CancellationException("This channel directory was closed.")
    require(access.enabled && access.directoryEnabled)
    require(query == null || query.toByteArray(Charsets.UTF_8).size <= 120 && query.none(Char::isISOControl))
    val fields = access.request().put("country", access.country)
    query?.takeIf(String::isNotBlank)?.let { fields.put("query", it) }; cursor?.let { fields.put("cursor", it) }
    val response = freeLibraryCall("publicLiveDirectoryBrowse", fields)
    currentCoroutineContext().ensureActive()
    if (!current()) throw CancellationException("This channel directory was closed.")
    return PublicLiveDirectoryPage.parse(response)
}
@Composable internal fun rememberPublicLiveAccess(): PublicLiveAccess {
    val context = LocalContext.current
    var access by remember(context) { mutableStateOf(PublicLivePreference.read(context)) }
    DisposableEffect(context) {
        val stores = listOf(PublicLivePreference.store(context), context.getSharedPreferences("catalog_display", Context.MODE_PRIVATE))
        val listener = SharedPreferences.OnSharedPreferenceChangeListener { _, _ -> access = PublicLivePreference.read(context) }
        stores.forEach { it.registerOnSharedPreferenceChangeListener(listener) }
        onDispose { stores.forEach { it.unregisterOnSharedPreferenceChangeListener(listener) } }
    }
    return access
}
