package org.bluefin.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.Alignment
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

private val destinations = listOf("Home", "Sports", "TV Shows", "Movies", "Live TV", "Music")
private val compactDestinations = listOf("Home", "TV Shows", "Movies", "Music")
internal fun destinationIcon(name: String): Int = when (name) {
    "Home" -> R.drawable.bluefin_nav_home
    "Sports" -> R.drawable.bluefin_nav_sports
    "TV Shows" -> R.drawable.bluefin_nav_shows
    "Movies" -> R.drawable.bluefin_nav_movies
    "Live TV" -> R.drawable.bluefin_nav_live
    else -> R.drawable.bluefin_nav_music
}

/** Stable media destinations use the system navigation bar or rail at the current window size. */
@Composable internal fun NativeNavigationScaffold(
    television: Boolean,
    selected: String,
    connected: Boolean,
    onSection: (String) -> Unit,
    onConnect: () -> Unit,
    onLogo: () -> Unit = onConnect,
    onUtility: (String) -> Unit,
    bottom: @Composable () -> Unit = {},
    content: @Composable () -> Unit
) {
    var menu by remember { mutableStateOf(false) }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val expanded = television
        Row(Modifier.fillMaxSize()) {
            if (expanded) {
                NavigationRail(Modifier.width(if (television) 180.dp else 104.dp).fillMaxHeight()
                    .verticalScroll(rememberScrollState()).focusGroup()
                    .semantics { contentDescription = "Landscape television navigation" }) {
                    destinations.forEach { name ->
                        NavigationRailItem(
                            selected = selected == name,
                            onClick = { onSection(name) },
                            icon = { Icon(painterResource(destinationIcon(name)), contentDescription = null) },
                            label = { Text(name) },
                            alwaysShowLabel = true
                        )
                    }
                }
            }
            Column(Modifier.weight(1f).fillMaxHeight()) {
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = if (television) 28.dp else 16.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp)
                ) {
                    DeviceLinkLogo(onLogo, Modifier.width(64.dp).height(48.dp))
                    Text("Bluefin", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
                    if (!connected) Button(onClick = onConnect) { Text("Connect") }
                    Box {
                        TextButton(onClick = { menu = true }) { Text("More") }
                        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                            DropdownMenuItem(text = { Text("Bluefin Connect") }, onClick = { menu = false; onConnect() })
                            HorizontalDivider()
                            if (!expanded) {
                                listOf("Sports", "Live TV").forEach { title ->
                                    DropdownMenuItem(
                                        text = { Text(title) },
                                        leadingIcon = { Icon(painterResource(destinationIcon(title)), contentDescription = null) },
                                        onClick = { menu = false; onSection(title) }
                                    )
                                }
                                HorizontalDivider()
                            }
                            listOf("Search", "Libraries & sources", "Collections", "Queue", "Downloads", "Settings").forEach { title ->
                                DropdownMenuItem(text = { Text(title) }, onClick = {
                                    menu = false
                                    onUtility(title)
                                })
                            }
                        }
                    }
                }
                Box(Modifier.weight(1f).fillMaxWidth()) { content() }
                bottom()
                if (!expanded) {
                    NavigationBar(Modifier.semantics { contentDescription = "Portrait phone navigation" }) {
                        compactDestinations.forEach { name ->
                            NavigationBarItem(
                                selected = selected == name,
                                onClick = { onSection(name) },
                                icon = { Icon(painterResource(destinationIcon(name)), contentDescription = null) },
                                label = { Text(name, maxLines = 2) },
                                alwaysShowLabel = true
                            )
                        }
                    }
                }
            }
        }
    }
}
