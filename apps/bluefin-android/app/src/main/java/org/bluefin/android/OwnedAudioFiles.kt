package org.bluefin.android

import android.content.Context
import android.media.MediaCodecList
import android.media.MediaExtractor
import android.media.MediaFormat
import android.net.Uri
import android.provider.OpenableColumns
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import java.io.File
import java.io.FileOutputStream
import java.util.UUID

/** Explicit system-picker imports, separate from account caches and received peer ranges. */
internal class OwnedAudioFiles(private val context: Context) {
    private fun directory(name: String): File {
        val parent = context.noBackupFilesDir.canonicalFile
        val file = File(parent, name)
        check(file.canonicalFile == file) { "Private song storage is unavailable." }
        check(file.isDirectory || file.mkdir()) { "Private song storage could not be created." }
        return file
    }
    val libraryRoot get() = directory("owned-audio-v1")
    private val staging get() = directory("owned-audio-imports-v1")
    fun requireStaged(path: String): File {
        val file = File(path)
        require(file.isAbsolute && file.canonicalFile == file && file.parentFile == staging &&
            file.name.matches(Regex("[0-9a-f-]{36}\\.(mp3|aac|m4a|flac|wav|aif|aiff)")) &&
            file.isFile && file.length() in 1..peerAudioMaximumBytes) { "Choose a local audio file with the system picker." }
        return file
    }
    suspend fun importSelected(uri: Uri, coordinator: DeviceLinkCoordinator): ImportedAudioCatalog = withContext(Dispatchers.IO) {
        require(uri.scheme == "content") { "Choose audio with the system file picker." }
        val resolver = context.contentResolver
        require(resolver.getType(uri).orEmpty().startsWith("audio/")) { "Choose an audio file." }
        val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { cursor ->
            require(cursor.moveToFirst())
            val sizeIndex = cursor.getColumnIndex(OpenableColumns.SIZE)
            if (sizeIndex >= 0 && !cursor.isNull(sizeIndex)) require(cursor.getLong(sizeIndex) in 1..peerAudioMaximumBytes)
            cursor.getString(cursor.getColumnIndexOrThrow(OpenableColumns.DISPLAY_NAME))
        } ?: error("The selected audio file could not be opened.")
        require(name.none(Char::isISOControl) && name.toByteArray(Charsets.UTF_8).size in 1..512)
        val extension = name.substringAfterLast('.', "").lowercase()
        require(extension in setOf("mp3", "aac", "m4a", "flac", "wav", "aif", "aiff")) { "Choose MP3, AAC, M4A, FLAC, WAV or AIFF audio." }
        val target = File(staging, UUID.randomUUID().toString() + "." + extension)
        check(target.createNewFile()) { "The import could not be started." }
        try {
            checkNotNull(resolver.openInputStream(uri)).use { source ->
                FileOutputStream(target).use { sink ->
                    val buffer = ByteArray(64 * 1024)
                    var total = 0L
                    try {
                        while (true) {
                            currentCoroutineContext().ensureActive()
                            val n = source.read(buffer)
                            if (n < 0) break
                            if (n == 0) continue
                            require(total <= peerAudioMaximumBytes - n) { "Choose audio no larger than 2 GiB." }
                            sink.write(buffer, 0, n); total += n
                        }
                        require(total > 0); sink.fd.sync()
                    } finally { buffer.fill(0) }
                }
            }
            currentCoroutineContext().ensureActive()
            requireStaged(target.absolutePath)
            requirePlayableAudio(target)
            currentCoroutineContext().ensureActive()
            coordinator.importAudio(target.absolutePath, name.substringBeforeLast('.').ifBlank { name })
        } finally {
            withContext(NonCancellable + Dispatchers.IO) {
                check(!target.exists() || target.delete()) { "The temporary import still needs cleanup." }
            }
        }
    }
    private fun requirePlayableAudio(file: File) {
        val extractor = MediaExtractor()
        try {
            extractor.setDataSource(file.absolutePath)
            require(extractor.drmInitData == null && extractor.psshInfo.isNullOrEmpty()) { "Protected service audio cannot be imported for sharing." }
            require(extractor.trackCount in 1..16)
            val codecs = MediaCodecList(MediaCodecList.REGULAR_CODECS)
            for (index in 0 until extractor.trackCount) {
                val format = extractor.getTrackFormat(index)
                require(format.getString(MediaFormat.KEY_MIME).orEmpty().startsWith("audio/") &&
                    (!format.containsKey("is-encrypted") || format.getInteger("is-encrypted") == 0) &&
                    codecs.findDecoderForFormat(format) != null) { "Choose an unprotected audio file this device can play." }
            }
        } finally { extractor.release() }
    }
}
