package org.bluefin.android

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.content.FileProvider
import java.io.File
import java.io.InputStream
import java.util.UUID

/** Dedicated provider: only the app-private, non-backed-up capture cache is exposed. */
class MeshCaptureProvider : FileProvider(R.xml.mesh_capture_paths)

internal class MeshCaptureFiles(private val context: Context) {
    private val directory = File(context.cacheDir, "mesh-capture")

    private fun file(name: String): File {
        require(name.matches(Regex("[0-9a-f-]{36}\\.jpg"))) { "Invalid capture reference." }
        val file = File(directory, name)
        check(file.canonicalFile.parentFile == directory.canonicalFile) { "Invalid capture location." }
        return file
    }

    private fun uri(file: File): Uri =
        FileProvider.getUriForFile(context, context.packageName + ".mesh-capture", file)

    fun create(): Pair<String, Uri> {
        check(directory.isDirectory || directory.mkdirs()) { "Photo storage is unavailable." }
        val name = UUID.randomUUID().toString() + ".jpg"
        val file = file(name)
        check(file.createNewFile()) { "Photo storage is unavailable." }
        return try { name to uri(file) }
        catch (failure: Exception) { file.delete(); throw failure }
    }

    fun open(name: String): InputStream = file(name).inputStream()

    fun remove(name: String) {
        val file = file(name)
        try {
            context.revokeUriPermission(uri(file),
                Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
        } finally {
            check(!file.exists() || file.delete()) { "Temporary photo could not be removed." }
        }
    }

    fun removeAbandoned(keep: Set<String>) {
        directory.listFiles()?.forEach { file ->
            if (file.name !in keep && file.name.matches(Regex("[0-9a-f-]{36}\\.jpg"))) remove(file.name)
        }
    }
}
