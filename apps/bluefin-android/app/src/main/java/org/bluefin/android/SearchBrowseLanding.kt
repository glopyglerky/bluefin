package org.bluefin.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

private data class SearchBrowseDestination(val title: String, val summary: String)
private val searchBrowseDestinations = listOf(
    SearchBrowseDestination("Movies", "Find films, credits and official places to watch."),
    SearchBrowseDestination("TV Shows", "Explore series, cast and episode information."),
    SearchBrowseDestination("Music", "Discover artists, albums and recordings."),
    SearchBrowseDestination("Sports", "Follow scores, teams and competitions.")
)

/** The dedicated Search landing shares the current public navigation, not a second Home. */
@Composable internal fun SearchBrowseWelcome(television: Boolean, connect: () -> Unit,
    controls: @Composable () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(vertical = if (television) 16.dp else 8.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Welcome to Bluefin", style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.onSurface)
                Text("Find something worth watching. Or listening to.",
                    style = if (television) MaterialTheme.typography.headlineLarge else MaterialTheme.typography.headlineMedium,
                    fontWeight = FontWeight.Bold)
            }
            DeviceLinkLogo(connect, Modifier.width(if (television) 200.dp else 96.dp)
                .height(if (television) 150.dp else 96.dp))
        }
        Text("Explore public catalogs, find official services and bring your own library into Bluefin.",
            style = MaterialTheme.typography.bodyLarge)
        controls()
    }
}

@Composable internal fun SearchBrowseExplore(television: Boolean, open: (String) -> Unit) {
    Column(Modifier.fillMaxWidth().padding(bottom = 16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text("Explore", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
        searchBrowseDestinations.chunked(if (television) 2 else 1).forEach { row ->
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                row.forEach { destination ->
                    var focused by remember(destination.title) { mutableStateOf(false) }
                    OutlinedButton(onClick = { open(destination.title) },
                        modifier = Modifier.weight(1f).heightIn(min = 112.dp)
                            .onFocusChanged { focused = it.isFocused }
                            .semantics { contentDescription = "Explore " + destination.title },
                        shape = RoundedCornerShape(20.dp),
                        colors = ButtonDefaults.outlinedButtonColors(contentColor = MaterialTheme.colorScheme.onSurface),
                        border = BorderStroke(if (focused) 3.dp else 1.dp,
                            if (focused) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline),
                        contentPadding = PaddingValues(18.dp)) {
                        Icon(painterResource(destinationIcon(destination.title)), null, Modifier.size(32.dp))
                        Spacer(Modifier.width(16.dp))
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text(destination.title, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                            Text(destination.summary, style = MaterialTheme.typography.bodyMedium)
                        }
                    }
                }
            }
        }
    }
}
