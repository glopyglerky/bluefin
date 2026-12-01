package org.bluefin.android

import android.content.Context
import android.graphics.Bitmap
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

private data class SourceBook(val text: List<String>? = null, val pdf: ByteArray? = null, val image: ByteArray? = null)
private data class SourceBookPage(val image: Bitmap, val count: Int)

/** Shared Rust resolves and validates the entire resource before the native view sees any bytes. */
private suspend fun readSourceBook(core: CoreClient, item: FreeLibraryItem, access: FreeLibraryAccess,
    current: () -> Boolean): SourceBook {
    val resource = core.freeLibraryResource(item, access, if (item.kind == "image") "download" else "read", current)
    return when (resource.mimeType) {
        "text/plain" -> SourceBook(text = sourceTextChunks(requireNotNull(resource.text)))
        "application/pdf" -> SourceBook(pdf = resource.bytes)
        "image/png", "image/jpeg" -> SourceBook(image = resource.bytes)
        else -> error("This format opens at its original source.")
    }
}
private fun renderSourceImage(bytes: ByteArray): SourceBookPage {
    val bounds = android.graphics.BitmapFactory.Options().apply { inJustDecodeBounds = true }
    android.graphics.BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    require(bounds.outWidth in 1..16384 && bounds.outHeight in 1..16384 &&
        bounds.outWidth.toLong() * bounds.outHeight <= 40_000_000) { "This image exceeds the native viewer's dimensions." }
    val options = android.graphics.BitmapFactory.Options()
    while (maxOf(bounds.outWidth, bounds.outHeight) / options.inSampleSize.coerceAtLeast(1) > 2048)
        options.inSampleSize = options.inSampleSize.coerceAtLeast(1) * 2
    val bitmap = requireNotNull(android.graphics.BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)) { "The source image could not be decoded." }
    return SourceBookPage(bitmap, 1)
}

private fun renderSourceBookPage(context: Context, bytes: ByteArray, index: Int): SourceBookPage {
    val file = java.io.File.createTempFile("public-book-", ".pdf", context.cacheDir)
    try {
        file.writeBytes(bytes)
        ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).use { descriptor ->
            PdfRenderer(descriptor).use { renderer ->
                require(index in 0 until renderer.pageCount && renderer.pageCount <= 5000) { "This PDF has too many pages." }
                renderer.openPage(index).use { page ->
                    val scale = minOf(2.0, 2048.0 / maxOf(page.width, page.height).coerceAtLeast(1))
                    val bitmap = Bitmap.createBitmap((page.width * scale).toInt().coerceAtLeast(1),
                        (page.height * scale).toInt().coerceAtLeast(1), Bitmap.Config.ARGB_8888)
                    bitmap.eraseColor(android.graphics.Color.rgb(204, 208, 211))
                    page.render(bitmap, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                    return SourceBookPage(bitmap, renderer.pageCount)
                }
            }
        }
    } finally { file.delete() }
}

@Composable internal fun FreeLibraryBookReader(core: CoreClient, item: FreeLibraryItem,
    access: FreeLibraryAccess, done: () -> Unit) {
    val context = LocalContext.current
    val owner = remember(item.key) { core.account }
    val lifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    var book by remember(item.key) { mutableStateOf<SourceBook?>(null) }
    var page by remember(item.key) { mutableIntStateOf(0) }
    var rendered by remember(item.key) { mutableStateOf<SourceBookPage?>(null) }
    var problem by remember(item.key) { mutableStateOf<String?>(null) }
    var loading by remember(item.key) { mutableStateOf(true) }
    fun current() = core.account == owner && lifecycle.currentState.isAtLeast(androidx.lifecycle.Lifecycle.State.STARTED) &&
        FreeLibraryPreferences.read(context) == access && access.permits(item)
    LaunchedEffect(item.key, access) {
        try {
            book = readSourceBook(core, item, access, ::current)
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { problem = failure.message ?: "This book could not open." }
        finally { loading = false }
    }
    LaunchedEffect(book, page) {
        val selected = book ?: return@LaunchedEffect
        if (selected.pdf == null && selected.image == null) return@LaunchedEffect
        try {
            val next = withContext(Dispatchers.IO) {
                selected.image?.let(::renderSourceImage) ?: renderSourceBookPage(context, requireNotNull(selected.pdf), page)
            }
            currentCoroutineContext().ensureActive()
            if (current()) rendered = next
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { problem = failure.message ?: "This PDF page could not render." }
    }
    LaunchedEffect(item.key, owner) {
        while (true) {
            delay(250)
            if (core.account != owner) { done(); break }
        }
    }
    DisposableEffect(lifecycle) {
        val observer = androidx.lifecycle.LifecycleEventObserver { _, event ->
            if (event == androidx.lifecycle.Lifecycle.Event.ON_STOP) { book = null; rendered = null; done() }
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }
    val latest = rememberFreeLibraryAccess()
    LaunchedEffect(latest) { if (latest != access) done() }
    BackHandler(onBack = done)
    Dialog(onDismissRequest = done, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize()) {
            Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                TextButton(onClick = done) { Text(if (item.kind == "image") "Back to image" else "Back to book") }
                Text(item.title, style = MaterialTheme.typography.headlineSmall)
                Text(item.attribution, style = MaterialTheme.typography.bodySmall)
                if (loading) LinearProgressIndicator(Modifier.fillMaxWidth())
                problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                book?.text?.let { paragraphs ->
                    SelectionContainer(Modifier.weight(1f)) {
                        LazyColumn(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            items(paragraphs) { paragraph -> Text(paragraph.ifEmpty { " " }) }
                        }
                    }
                }
                rendered?.let { result ->
                    Image(result.image.asImageBitmap(), contentDescription = if (item.kind == "image") item.title else "Page " + (page + 1),
                        modifier = Modifier.weight(1f).fillMaxWidth())
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        OutlinedButton(onClick = { page-- }, enabled = page > 0) { Text("Previous page") }
                        Text((page + 1).toString() + " / " + result.count)
                        OutlinedButton(onClick = { page++ }, enabled = page + 1 < result.count) { Text("Next page") }
                    }
                }
                TextButton(onClick = {
                    runCatching { context.startActivity(android.content.Intent(android.content.Intent.ACTION_VIEW,
                        android.net.Uri.parse(item.sourceUrl))) }
                        .onFailure { problem = "No app on this device can open the original source." }
                }) { Text("Original source") }
            }
        }
    }
}
