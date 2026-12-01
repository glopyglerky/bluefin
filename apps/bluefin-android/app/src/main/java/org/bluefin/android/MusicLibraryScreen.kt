package org.bluefin.android

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.border
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp

@Composable private fun MusicAction(text: String, enabled: Boolean = true, click: () -> Unit) {
    var focused by remember { mutableStateOf(false) }
    OutlinedButton(onClick = click, enabled = enabled, modifier = Modifier
        .onFocusChanged { focused = it.isFocused }
        .border(if (focused) 3.dp else 0.dp, if (focused) MaterialTheme.colorScheme.primary else Color.Transparent, RoundedCornerShape(24.dp))) {
        Text(text)
    }
}

@Composable internal fun MusicServicesHandoff(account: Account?, television: Boolean) {
    val context = LocalContext.current
    val address = remember(account?.server) { account?.server?.let(::musicServicesAddress) }
    var show by remember(account) { mutableStateOf(false) }
    var failure by remember(account) { mutableStateOf<String?>(null) }
    MusicAction("Music services", account != null) { show = true }
    if (show) AlertDialog(
        onDismissRequest = { show = false },
        title = { Text("Music services") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("Connect Spotify and Apple Music in Bluefin’s browser workflow. Sign in to Bluefin separately in that browser.")
                Text("This opens a web page. It does not connect those accounts to Android playback.")
                if (television) Text("If this TV has no browser, open this address on your phone or computer.")
                if (address == null) Text("Music services needs an HTTPS Bluefin server address.")
                else SelectionContainer { Text(address, style = MaterialTheme.typography.bodySmall) }
                failure?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            }
        },
        confirmButton = {
            Button(enabled = address != null, onClick = {
                try {
                    context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(checkNotNull(address))).addCategory(Intent.CATEGORY_BROWSABLE))
                    failure = null
                } catch (_: ActivityNotFoundException) { failure = "No browser is available here. Open the address on another device." }
                catch (_: SecurityException) { failure = "This device could not open the browser. Open the address on another device." }
            }) { Text("Open browser") }
        },
        dismissButton = { TextButton(onClick = { show = false }) { Text("Done") } }
    )
}

@Composable internal fun UnifiedMusicScreen(model: LibraryModel, television: Boolean, open: (LibraryItem) -> Unit) {
    val account = model.core.account ?: return
    val library = remember(model, account) { model.localMusicLibrary() }
    DisposableEffect(library) {
        library.resume()
        onDispose { library.pause() }
    }
    LazyColumn(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item(key = "heading") {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Your music", style = MaterialTheme.typography.headlineMedium)
                Text("Your server library, organized on this device.", style = MaterialTheme.typography.bodyMedium)
                MusicServicesHandoff(account, television)
                OutlinedTextField(
                    value = library.query, onValueChange = library::search,
                    label = { Text("Search loaded music") }, singleLine = true,
                    modifier = Modifier.fillMaxWidth(), keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                    keyboardActions = KeyboardActions(onSearch = { library.search(library.query) })
                )
                LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    items(listOf("" to "All", "artist" to "Artists", "album" to "Albums", "track" to "Songs", "playlist" to "Playlists"), key = { it.first }) { (kind, label) ->
                        FilterChip(selected = library.query.isBlank() && library.kind == kind, onClick = { library.category(kind) }, label = { Text(label) })
                    }
                }
                if (library.counts.isNotBlank()) Text(library.counts, style = MaterialTheme.typography.bodySmall)
                if (library.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
                Text(when {
                    library.atLimit -> "Loaded the first 10,000 source items. Search covers loaded music."
                    library.incomplete && library.busy -> "Loading library pages. You can search the music already on this device."
                    library.incomplete -> "Search covers loaded music. More source items remain."
                    else -> "All returned library pages are loaded."
                }, style = MaterialTheme.typography.bodySmall)
                Text("Search runs locally. Your search text is not sent to the server.", style = MaterialTheme.typography.bodySmall)
            }
        }
        items(library.rows, key = { it.id }) { row ->
            var chooseSource by remember(row.id) { mutableStateOf(false) }
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(row.title, style = MaterialTheme.typography.titleMedium)
                    if (row.subtitle.isNotBlank()) Text(row.subtitle, style = MaterialTheme.typography.bodyMedium)
                    Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        MusicAction(if (row.kind == "track") "Play" else "Open", row.available && row.sources.isNotEmpty()) {
                            if (row.sources.size > 1) chooseSource = true
                            else row.sources.singleOrNull()?.let { library.source(row, it) }?.let(open)
                        }
                        if (!row.available) Text("Unavailable")
                    }
                    DropdownMenu(expanded = chooseSource, onDismissRequest = { chooseSource = false }) {
                        row.sources.take(20).forEachIndexed { index, source ->
                            DropdownMenuItem(text = { Text("Server copy " + (index + 1)) }, onClick = {
                                chooseSource = false
                                library.source(row, source)?.let(open)
                            })
                        }
                        if (row.sources.size > 20) DropdownMenuItem(text = { Text("More copies are available in the server library.") }, enabled = false, onClick = {})
                    }
                }
            }
        }
        if (library.rows.isEmpty() && !library.busy && library.revision != null) item {
            Text(if (library.query.isBlank()) "No music in this category." else "No matching music in the loaded library.")
        }
        if (library.total > 100) item(key = "pages") {
            Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (library.offset > 0) MusicAction("Previous") { library.previous() }
                Text((library.offset + 1).toString() + "–" + (library.offset + library.rows.size) + " of " + library.total)
                if (library.hasMoreResults) MusicAction("Next") { library.next() }
            }
        }
        item(key = "status") {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                library.message?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                if (library.skipped > 0) Text(library.skipped.toString() + " source items could not be indexed with reliable music metadata. They remain in the server library.")
                if (library.conflicts > 0) Text(library.conflicts.toString() + " recordings or editions were kept separate.")
                Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    MusicAction("Refresh library", !library.busy) { library.load(refresh = true) }
                    if (library.incomplete && !library.atLimit && !library.busy) MusicAction("Continue loading") { library.load() }
                }
            }
        }
        if (library.message != null && library.revision == null) {
            item { Text("Server library", style = MaterialTheme.typography.titleLarge) }
            items(model.rows, key = { "source:" + it.id }) { item ->
                MusicAction(item.name) { if (model.core.account == account) open(item) }
            }
            if (model.hasMore) item { MusicAction("Load more from server", !model.busy) { model.more() } }
        }
        item { Spacer(Modifier.height(if (television) 24.dp else 12.dp)) }
    }
}
