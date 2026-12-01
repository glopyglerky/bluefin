package org.bluefin.android

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import org.json.JSONObject
import java.security.MessageDigest
import java.util.Base64

/** Complete shared-core resource. No caller URL, stream credentials or cached authority enters this request. */
internal data class FreeLibraryResource(val item: FreeLibraryItem, val mimeType: String,
    val bytes: ByteArray, val text: String?) {
    companion object {
        fun parse(value: JSONObject, selected: FreeLibraryItem, access: FreeLibraryAccess, action: String): FreeLibraryResource {
            require(value.keys().asSequence().all { it in setOf("schema", "sourceId", "itemId", "mimeType", "byteCount", "contentSha256", "item", "text", "base64") })
            require(value.getInt("schema") == 1 && value.getString("sourceId") == selected.sourceId && value.getString("itemId") == selected.id)
            val item = FreeLibraryItem.parse(value.getJSONObject("item"), selected.sourceId, selected.sourceId in access.customSources)
            require(item.id == selected.id && !item.hasChildren && access.permits(item) && action in item.permittedActions &&
                item.catalogCursor == selected.catalogCursor)
            val mime = value.getString("mimeType")
            require(mime in setOf("text/plain", "application/pdf", "image/png", "image/jpeg")) { "This format opens at its original source." }
            require(if (mime.startsWith("image/")) item.kind == "image" && action == "download" else item.kind == "book")
            val count = value.getLong("byteCount")
            require(count in 1..(if (mime == "text/plain") 4L * 1024 * 1024 else 8L * 1024 * 1024))
            val text: String?
            val bytes: ByteArray
            if (mime == "text/plain") {
                require(value.has("text") && !value.has("base64"))
                text = value.getString("text")
                require(text.isNotEmpty() && text.length <= 4 * 1024 * 1024 &&
                    text.none { it.isISOControl() && it !in setOf('\n', '\r', '\t', '\u000c') })
                bytes = text.toByteArray(Charsets.UTF_8)
                require(bytes.toString(Charsets.UTF_8) == text)
            } else {
                require(value.has("base64") && !value.has("text"))
                text = null
                val encoded = value.getString("base64")
                require(encoded.length <= 11_184_812 && encoded.length % 4 == 0)
                bytes = Base64.getDecoder().decode(encoded)
                require(Base64.getEncoder().encodeToString(bytes) == encoded)
                require(when (mime) {
                    "application/pdf" -> bytes.take(5).toByteArray().contentEquals("%PDF-".toByteArray(Charsets.US_ASCII)) &&
                        bytes.takeLast(1024).toByteArray().toString(Charsets.US_ASCII).contains("%%EOF")
                    "image/png" -> bytes.size >= 33 && bytes.take(8).toByteArray().contentEquals(byteArrayOf(-119,80,78,71,13,10,26,10)) &&
                        bytes.takeLast(12).toByteArray().contentEquals(byteArrayOf(0,0,0,0,73,69,78,68,-82,66,96,-126))
                    "image/jpeg" -> bytes.size >= 4 && bytes[0] == (-1).toByte() && bytes[1] == (-40).toByte() && bytes[2] == (-1).toByte() && bytes[bytes.lastIndex - 1] == (-1).toByte() && bytes.last() == (-39).toByte()
                    else -> false
                }) { "The source returned a different resource format." }
            }
            require(bytes.size.toLong() == count)
            val digest = value.getString("contentSha256")
            require(digest.matches(Regex("[0-9a-f]{64}")) && MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it.toInt() and 255) } == digest)
            return FreeLibraryResource(item, mime, bytes, text)
        }
    }
}
internal suspend fun CoreClient.freeLibraryResource(item: FreeLibraryItem, access: FreeLibraryAccess,
    action: String, current: () -> Boolean): FreeLibraryResource {
    suspend fun checkCurrent() {
        currentCoroutineContext().ensureActive()
        if (!current()) throw CancellationException("This public resource selection changed.")
    }
    checkCurrent()
    require(action in setOf("read", "download") && !item.hasChildren && action in item.permittedActions && access.permits(item))
    val request = access.request(item.sourceId).put("itemId", item.id).put("action", action)
    val external = access.customSources[item.sourceId]
    external?.let { request.put("source", it.descriptor.json()); item.catalogCursor?.let { cursor -> request.put("cursor", cursor) } }
    val response = freeLibraryCall(if (external == null) "freeLibraryResource" else "externalSourceResource", request)
    checkCurrent()
    return FreeLibraryResource.parse(response, item, access, action)
}
/** Bounded lazy text rows preserve the exact full text, including blank lines and surrogate pairs. */
internal fun sourceTextChunks(text: String): List<String> {
    val rows = mutableListOf<String>(); var start = 0
    while (start < text.length) {
        var end = minOf(start + 4096, text.length)
        if (end < text.length && text[end - 1].isHighSurrogate() && text[end].isLowSurrogate()) end--
        rows += text.substring(start, end); start = end
    }
    return rows
}
