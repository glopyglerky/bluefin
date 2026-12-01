package org.bluefin.android

import java.net.URI
import java.net.URLDecoder
import java.util.Locale

/** Envelope checks for records already normalized and resolved by the shared Rust catalog. */
internal val freeLibraryKinds = setOf("movie", "episode", "musicVideo", "audio", "audiobook", "book", "image", "tvChannel")
private val libraryUuid = Regex("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
private val libraryNumber = Regex("[1-9][0-9]{0,11}")
private val libraryPrivateQuery = setOf("token", "access_token", "auth", "authorization", "api_key", "apikey", "password", "passwd", "secret", "key", "hdnea", "hdnts", "signature", "sig")
internal fun catalogPublicHttps(raw: String): Boolean = runCatching {
    val uri = URI(raw); val host = uri.host?.lowercase(Locale.ROOT).orEmpty()
    raw.length <= 4096 && raw.none { it.isISOControl() || it.isWhitespace() } && '\\' !in raw &&
        uri.scheme == "https" && uri.rawUserInfo == null && uri.port in setOf(-1, 443) && uri.rawFragment == null &&
        host.contains('.') && !host.contains(':') && !host.matches(Regex("[0-9.]+")) &&
        listOf("localhost", "local", "internal", "home", "lan", "test", "invalid", "example", "onion").none { host == it || host.endsWith(".$it") } &&
        uri.path.split('/').none { it == "." || it == ".." } &&
        uri.rawQuery.orEmpty().split('&').none { pair ->
            URLDecoder.decode(pair.substringBefore('='), "UTF-8").lowercase(Locale.ROOT) in libraryPrivateQuery
        }
}.getOrDefault(false)
internal fun archiveLibraryIdentity(id: String): Pair<String, String?>? {
    if (!id.startsWith("archive-")) return null
    val parts = id.removePrefix("archive-").split(':')
    if (parts.size !in 1..2 || !parts[0].matches(Regex("[A-Za-z0-9_.-]{1,100}")) || ".." in parts[0]) return null
    if (parts.size == 2 && !parts[1].matches(Regex("[0-9a-f]{64}"))) return null
    return parts[0] to parts.getOrNull(1)
}
internal fun validCanonicalLibraryId(source: String, id: String): Boolean = when (source) {
    "blender" -> id in setOf("sample-bunny", "sintel") || id.startsWith("video-") && libraryUuid.matches(id.removePrefix("video-"))
    "incompetech" -> id == "sample-carefree" || id.matches(Regex("isrc-[A-Z0-9]{12}"))
    "commons" -> id == "commons-spring" || id.startsWith("commons-") && libraryNumber.matches(id.removePrefix("commons-"))
    "internet-archive" -> archiveLibraryIdentity(id) != null
    "radio-browser" -> id.startsWith("station-") && libraryUuid.matches(id.removePrefix("station-"))
    "gutenberg" -> id in setOf("book-11", "book-1342") || id.startsWith("ebook-") && libraryNumber.matches(id.removePrefix("ebook-"))
    "dvids" -> id in setOf("sample-citizen-soldiers", "sample-m-pact", "dvids-search") || id.startsWith("dvids-") && libraryNumber.matches(id.removePrefix("dvids-"))
    "loc" -> id in setOf("film-2023602025", "film-00694220") || id.matches(Regex("loc-[A-Za-z0-9_.-]{1,64}")) && ".." !in id
    "ccmixter" -> id.startsWith("track-") && libraryNumber.matches(id.removePrefix("track-"))
    "librivox" -> id.matches(Regex("book-[1-9][0-9]{0,11}(-section-[1-9][0-9]{0,11})?"))
    else -> isExternalSourceId(source) && validExternalItemId(id)
}
internal fun libraryParentId(source: String, id: String): String? = when {
    source == "librivox" && id.contains("-section-") -> id.substringBefore("-section-")
    source == "internet-archive" && archiveLibraryIdentity(id)?.second != null -> id.substringBefore(':')
    else -> null
}
internal fun validLibraryParent(source: String, id: String) =
    source == "librivox" && id.matches(Regex("book-[1-9][0-9]{0,11}")) ||
        source == "internet-archive" && archiveLibraryIdentity(id)?.let { it.second == null } == true
internal fun freeLibraryPageLimit(source: String, parent: String?): Int = when {
    parent != null -> 50
    source == "gutenberg" -> 32
    source == "commons" -> 5
    else -> 20
}
internal fun freeLibraryCursor(source: String, parent: String?, cursor: String): Boolean {
    val prefix = if (parent == null) "remote:" else "chapters:"
    if (!cursor.startsWith(prefix) || cursor.length > 40) return false
    val raw = cursor.removePrefix(prefix)
    if (!raw.matches(Regex("[0-9]{1,6}"))) return false
    val offset = raw.toIntOrNull() ?: return false
    return offset <= 100000 && offset % freeLibraryPageLimit(source, parent) == 0
}
internal fun dynamicLibraryPlanURL(item: FreeLibraryItem, raw: String, mime: String?, action: String): Boolean {
    if (!catalogPublicHttps(raw)) return false
    val uri = URI(raw); val path = uri.path; val host = uri.host.lowercase(Locale.ROOT)
    return when (item.sourceId) {
        "blender" -> item.id.startsWith("video-") && host == "video.blender.org" && uri.rawQuery == null &&
            (mime == "video/mp4" && path.startsWith("/object-storage/web_videos/") &&
                path.substringAfterLast('/').startsWith(item.id.removePrefix("video-") + "-") && path.endsWith(".mp4") ||
                mime == "application/vnd.apple.mpegurl" && path.startsWith("/static/streaming-playlists/"))
        "incompetech" -> item.id.startsWith("isrc-") && mime == "audio/mpeg" && host == "incompetech.com" && uri.rawQuery == null &&
            path.startsWith("/music/royalty-free/mp3-royaltyfree/") && path.removePrefix("/music/royalty-free/mp3-royaltyfree/").let { '/' !in it && ".." !in it && it.endsWith(".mp3") }
        "commons" -> item.id.startsWith("commons-") && item.id != "commons-spring" && host == "upload.wikimedia.org" &&
            path.startsWith("/wikipedia/commons/") && mime in setOf("video/mp4", "video/quicktime", "audio/mpeg", "audio/mp4", "text/plain", "application/pdf", "image/png", "image/jpeg", "image/webp", "image/gif", "image/svg+xml", "video/webm", "video/ogg", "audio/ogg", "application/ogg")
        "internet-archive" -> archiveLibraryIdentity(item.id)?.let { identity ->
            identity.second != null && host.endsWith(".archive.org") && uri.rawQuery == null &&
                path.contains("/items/${identity.first}/") && path.substringAfter("/items/${identity.first}/").let { '/' !in it && ".." !in it } &&
                mime in setOf("audio/mpeg", "video/mp4", "text/plain", "application/pdf")
        } == true
        "gutenberg" -> {
            val id = item.id.removePrefix("ebook-")
            item.id.startsWith("ebook-") && mime == "text/plain" && action in setOf("read", "download") && host == "gutenberg.pglaf.org" && uri.rawQuery == null &&
                (path == "/cache/epub/$id/pg$id.txt" || path.endsWith("/$id/" + path.substringAfterLast('/')) &&
                    path.substringAfterLast('/').startsWith(id) && path.substringAfterLast('/').matches(Regex("[A-Za-z0-9_.-]+[.]txt")) &&
                    path.substringBeforeLast('/') == "/" + (id.dropLast(1).map { it.toString() }.joinToString("/").ifEmpty { "0" }) + "/$id")
        }
        "radio-browser" -> item.id.startsWith("station-") && action == "play" && mime in setOf("audio/mpeg", "audio/aac", "audio/flac", "application/vnd.apple.mpegurl") && item.permittedActions == setOf("play", "openSource")
        else -> false
    }
}

internal fun isCommonsLibraryArtwork(raw: String): Boolean {
    if (!catalogPublicHttps(raw)) return false
    val uri = URI(raw)
    return uri.host in setOf("thumb.wikimedia.org", "upload.wikimedia.org") &&
        uri.path.startsWith("/wikipedia/commons/") && listOf(".jpg", ".jpeg", ".png", ".webp").any { uri.path.lowercase(Locale.ROOT).endsWith(it) }
}
