package org.bluefin.android

import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import kotlinx.coroutines.CancellationException
import org.json.JSONObject
import java.util.Locale

internal const val catalogLibraryPageSize = 60

internal data class CatalogLibraryPage(val items: List<LibraryItem>, val next: Int?) {
    companion object {
        fun parse(value: JSONObject, start: Int): CatalogLibraryPage {
            val rows = value.getJSONArray("Items")
            check(rows.length() <= catalogLibraryPageSize && value.has("NextStartIndex")) {
                "The library returned an invalid catalog page."
            }
            val next = if (value.isNull("NextStartIndex")) null else {
                val cursor = value.get("NextStartIndex")
                check(cursor is Int && cursor > start && cursor <= 1_000_000) {
                    "The library returned an invalid catalog cursor."
                }
                cursor
            }
            return CatalogLibraryPage(value.items(), next)
        }
    }
}

internal fun videoCatalogLibraryIdentity(
    kind: String, initial: PublicTitleSources?, initialImdbId: String?, detail: PublicTitleSources?
): CatalogIdentity? {
    if (kind !in setOf("movie", "series")) return null
    if (detail != null && !detail.catalogIdentitySupplied && detail.imdbIds.isNotEmpty()) return null
    val evidence = if (detail?.catalogIdentitySupplied == true) detail else initial
    val selected = evidence?.catalogIdentity
    if (evidence?.catalogIdentitySupplied == true && selected?.kind != kind) return null

    val claims = buildList {
        addAll(selected?.ids.orEmpty())
        addAll(initial?.imdbIds.orEmpty().map { CatalogIdentifier("imdb", it) })
        addAll(detail?.imdbIds.orEmpty().map { CatalogIdentifier("imdb", it) })
        initialImdbId?.let { add(CatalogIdentifier("imdb", it)) }
    }
    val ids = mutableMapOf<String, String>()
    for (claim in claims) {
        val source = claim.source.lowercase(Locale.ROOT)
        val valid = when (source) {
            "imdb" -> claim.id.matches(Regex("tt[0-9]{7,12}"))
            "tmdb" -> claim.id.matches(Regex("[1-9][0-9]{0,11}"))
            else -> continue
        }
        if (!valid || ids[source]?.let { it != claim.id } == true) return null
        ids[source] = claim.id
    }
    // A different TMDB claim on the same search result invalidates the match.
    if (initial?.catalogIdentity?.ids.orEmpty().any { claim ->
            claim.source.equals("tmdb", ignoreCase = true) && ids["tmdb"]?.let { it != claim.id } == true
        }) return null
    if (ids.isEmpty()) return null
    return CatalogIdentity(kind, ids.map { (source, id) -> CatalogIdentifier(source, id) })
}

@Composable
internal fun CatalogLibrarySection(core: CoreClient, identity: CatalogIdentity?, open: (LibraryItem) -> Unit) {
    val owner = core.account ?: return
    identity ?: return
    key(core, owner, identity.key) {
        var active by remember { mutableStateOf(true) }
        DisposableEffect(Unit) { onDispose { active = false } }
        var copies by remember { mutableStateOf(emptyList<LibraryItem>()) }
        var start by remember { mutableIntStateOf(0) }
        var retry by remember { mutableIntStateOf(0) }
        var next by remember { mutableStateOf<Int?>(null) }
        var busy by remember { mutableStateOf(true) }
        var failed by remember { mutableStateOf(false) }
        val latestOpen by rememberUpdatedState(open)
        LaunchedEffect(start, retry) {
            busy = true
            failed = false
            try {
                val page = core.catalogLibraryPage(owner, identity, start)
                if (active && core.account == owner) {
                    copies = (copies + page.items).distinctBy { it.id }
                    next = page.next
                }
            } catch (error: CancellationException) {
                throw error
            } catch (_: Exception) {
                if (active && core.account == owner) failed = true
            } finally {
                busy = false
            }
        }
        copies.forEach { item ->
            val action = when {
                !item.playable -> "Open in your library"
                item.ticks > 0 -> "Resume in Bluefin"
                else -> "Play in Bluefin"
            }
            Button(onClick = {
                if (active && core.account == owner && copies.any { it.id == item.id }) latestOpen(item)
            }) { Text("$action · ${item.name}") }
        }
        if (busy) Text("Checking your library…")
        if (failed) Button(onClick = { retry++ }) { Text("Retry library lookup") }
        if (!busy && !failed) next?.let { cursor ->
            Button(onClick = { start = cursor }) { Text("More library copies") }
        }
    }
}
