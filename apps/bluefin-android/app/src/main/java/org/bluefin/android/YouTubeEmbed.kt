package org.bluefin.android

import org.json.JSONObject
import org.json.JSONArray
import java.net.URI
import java.net.URLEncoder
import java.util.UUID

/** Validated output of the pure shared Rust selector. This is not playback admission. */
internal data class YouTubePublicSelection private constructor(val kind: String, val id: String,
    val startSeconds: Int, val watchUrl: String) {
    val label get() = if (kind == "playlist") "YouTube playlist" else "YouTube video"
    companion object {
        fun parse(value: JSONObject): YouTubePublicSelection {
            require(value.keys().asSequence().toSet() == setOf("schemaVersion", "kind", "id", "startSeconds", "watchUrl") &&
                value.get("schemaVersion") == 1) { "The public YouTube selection is invalid." }
            val kind = value.getString("kind"); val id = value.getString("id")
            require(youtubeSelectionId(kind, id))
            val start = youtubeInteger(value, "startSeconds")
            require(start in 0..Int.MAX_VALUE.toLong() && (kind != "playlist" || start == 0L))
            val expected = if (kind == "video") "https://www.youtube.com/watch?v=" + id else
                "https://www.youtube.com/playlist?list=" + id
            val watch = expected + if (start > 0) "&t=" + start + "s" else ""
            require(value.getString("watchUrl") == watch) { "The public YouTube identity changed." }
            return YouTubePublicSelection(kind, id, start.toInt(), watch)
        }
    }
}
internal fun youtubeVideoId(id: String) = id.matches(Regex("[A-Za-z0-9_-]{11}"))
internal fun youtubeSelectionId(kind: String, id: String): Boolean = when (kind) {
    "video" -> youtubeVideoId(id)
    "playlist" -> id.length in 12..80 && listOf("PL", "UU", "OLAK5uy_").any(id::startsWith) &&
        id.matches(Regex("[A-Za-z0-9_-]+"))
    else -> false
}
private fun youtubeInteger(value: JSONObject, name: String): Long {
    val raw = value.get(name)
    require(raw is Int || raw is Long)
    return (raw as Number).toLong()
}
internal data class YouTubeCheckedVideo(val videoId: String, val madeForKids: Boolean)

/** Only a fresh, exact, finite provider-checked sequence can create a WebView target. */
internal class YouTubeEligibility private constructor(private val kind: String, private val id: String, val availability: String,
    val videos: List<YouTubeCheckedVideo>, val checkedAt: Long?, val expiresAt: Long?) {
    fun allows(selection: YouTubePublicSelection, now: Long): Boolean =
        kind == selection.kind && id == selection.id && availability == "ready" && now >= 0 && checkedAt != null && expiresAt != null &&
            checkedAt <= now + 30 && expiresAt > now && expiresAt > checkedAt && expiresAt - checkedAt <= 300 &&
            videos.size in 1..50 && videos.all { youtubeVideoId(it.videoId) } &&
            (selection.kind != "video" || videos.size == 1 && videos.single().videoId == selection.id)
    val message get() = when (availability) {
        "ready" -> "This selection is ready for the official YouTube player."
        "notConfigured" -> "The in-app YouTube eligibility service is unavailable. Open this link on YouTube."
        "notFound" -> "This selection or one of its videos is unavailable or private."
        "notEmbeddable" -> "A video owner does not allow embedded playback. Open this selection on YouTube."
        "playlistTooLarge" -> "Bluefin can check up to 50 videos. Open the full playlist on YouTube."
        else -> "YouTube playback eligibility could not be verified. Retry or open the original page."
    }
    companion object {
        fun parse(value: JSONObject, selection: YouTubePublicSelection, now: Long): YouTubeEligibility {
            require(value.keys().asSequence().toSet() == setOf("schemaVersion", "kind", "id", "availability", "videos", "checkedAt", "expiresAt"))
            require(value.get("schemaVersion") == 1 && value.getString("kind") == selection.kind && value.getString("id") == selection.id)
            val status = value.getString("availability")
            require(status in setOf("ready", "notConfigured", "notFound", "notEmbeddable", "unavailable", "playlistTooLarge"))
            val rows = value.getJSONArray("videos")
            require(rows.length() <= 50)
            val videos = (0 until rows.length()).map { index ->
                val row = rows.getJSONObject(index)
                require(row.keys().asSequence().toSet() == setOf("videoId", "madeForKids") && row.get("madeForKids") is Boolean)
                YouTubeCheckedVideo(row.getString("videoId").also { require(youtubeVideoId(it)) }, row.getBoolean("madeForKids"))
            }
            val checked = if (value.isNull("checkedAt")) null else youtubeInteger(value, "checkedAt").also { require(it >= 0) }
            val expires = if (value.isNull("expiresAt")) null else youtubeInteger(value, "expiresAt").also { require(it >= 0) }
            val result = YouTubeEligibility(selection.kind, selection.id, status, videos, checked, expires)
            require(status != "ready" || result.allows(selection, now)) { "The YouTube eligibility result is incomplete or expired." }
            return result
        }
    }
}
internal class YouTubeEmbedTarget private constructor(val selection: YouTubePublicSelection,
    val eligibility: YouTubeEligibility) {
    val label get() = selection.label
    val watchUrl get() = selection.watchUrl
    fun fresh(now: Long) = eligibility.allows(selection, now)
    companion object {
        fun checked(selection: YouTubePublicSelection, eligibility: YouTubeEligibility, now: Long): YouTubeEmbedTarget {
            require(eligibility.allows(selection, now)) { eligibility.message }
            return YouTubeEmbedTarget(selection, eligibility)
        }
    }
}

/** Package configuration only. Source URLs and signed-in accounts never select this origin. */
internal fun youtubePublicOrigin(value: String?): String? = runCatching {
    val raw = value?.takeIf { it.isNotBlank() } ?: return null
    require(raw.length <= 2048 && raw.none { it.isWhitespace() || it.isISOControl() || it in "\\%?#@" })
    val uri = URI(raw); val host = uri.host?.lowercase() ?: return null
    require(uri.scheme == "https" && uri.rawUserInfo == null && uri.port in setOf(-1, 443) &&
        uri.path.orEmpty() in setOf("", "/") && uri.rawQuery == null && uri.rawFragment == null)
    require(host.matches(Regex("[a-z0-9-]+(\\.[a-z0-9-]+)+")) && !host.matches(Regex("[0-9.]+")))
    require(listOf(".local", ".localhost", ".internal", ".invalid", ".test", ".lan", ".home").none(host::endsWith))
    "https://" + host
}.getOrNull()

internal fun publicYouTubeRequestFields(operation: String, fields: JSONObject): JSONObject {
    val required = when (operation) {
        "youtubePublicPrepare", "youtubePublicSourcePrepare" -> setOf("input")
        "youtubePublicEligibility", "youtubePublicBrowse" -> setOf("input", "publicOrigin")
        else -> error("Unsupported public YouTube operation.")
    }
    val keys = fields.keys().asSequence().toSet()
    require(keys == required || operation == "youtubePublicBrowse" && keys == required + "cursor") {
        "Public YouTube requests do not accept private account fields."
    }
    val input = fields.getString("input")
    require(input.isNotEmpty() && input.toByteArray(Charsets.UTF_8).size <= 2048 && input.none(Char::isISOControl))
    val copy = JSONObject(fields.toString())
    if ("publicOrigin" in required) {
        copy.put("publicOrigin", checkNotNull(youtubePublicOrigin(copy.getString("publicOrigin"))) {
            "The in-app YouTube service is unavailable in this package."
        })
    }
    if (copy.has("cursor")) require(youtubeCatalogCursor(copy.getString("cursor"))) { "Invalid YouTube page cursor." }
    return copy
}

internal fun youtubeAppOrigin(appId: String): String {
    require(appId.matches(Regex("[a-z][a-z0-9_]*(\\.[a-z][a-z0-9_]*)+")))
    return "https://" + appId
}
internal fun youtubeProviderError(code: Int): String = when (code) {
    2 -> "YouTube rejected this video or playlist address."
    5 -> "YouTube could not play this video in the embedded player."
    100 -> "YouTube reports that this video is unavailable, removed or private."
    101, 150 -> "The video owner does not allow playback in an embedded player."
    153 -> "YouTube could not identify this Bluefin player. Try loading it again."
    else -> "YouTube could not play this selection. Try again or open it on YouTube."
}
/** Foreground display only. These events never enter history, analytics or an account request. */
internal class YouTubePlaybackObservation(val occurrence: String = UUID.randomUUID().toString(),
    private val admittedIds: Set<String> = emptySet()) {
    init { require(admittedIds.size <= 50 && admittedIds.all(::youtubeVideoId)) }
    private fun unchecked() {
        problem = "YouTube selected a different video. Check its link before playback."
        ready = false; state = -1
    }
    private fun knownContent(value: JSONObject): Boolean {
        if (admittedIds.isEmpty()) return true
        val id = value.opt("videoId") as? String
        require(id != null && youtubeVideoId(id))
        if (id !in admittedIds) { unchecked(); return false }
        return true
    }
    var active = true; private set
    var ready = false; private set
    var state = -1; private set
    var positionSeconds = 0.0; private set
    var durationSeconds = 0.0; private set
    var problem: String? = null; private set
    fun close() { active = false; ready = false }
    fun event(owner: String, kind: String, raw: String): Boolean {
        if (!active || owner != occurrence || raw.length > 2048) return false
        return runCatching {
            val value = JSONObject(raw)
            when (kind) {
                "ready" -> { ready = true; problem = null }
                "state" -> {
                    val code = youtubeInteger(value, "state"); require(code in setOf(-1L, 0L, 1L, 2L, 3L, 5L))
                    if (!knownContent(value)) return true
                    state = code.toInt()
                }
                "progress" -> {
                    if (!knownContent(value)) return true
                    val position = value.getDouble("position"); val duration = value.getDouble("duration")
                    require(position.isFinite() && duration.isFinite() && position in 0.0..604800.0 && duration in 0.0..604800.0)
                    positionSeconds = position; durationSeconds = duration
                }
                "error" -> { problem = youtubeProviderError(value.getInt("code")); ready = false }
                "blocked" -> problem = "Use Play in the YouTube player to start this selection."
                "unchecked" -> unchecked()
                else -> return false
            }
            true
        }.getOrDefault(false)
    }
}

/** The official iframe, controls, branding and ads remain unobscured. No remote playlist identity is loaded. */
internal fun youtubePlayerHtml(target: YouTubeEmbedTarget, appId: String, occurrence: String, dark: Boolean, now: Long): String {
    require(target.fresh(now)) { "Refresh YouTube playback eligibility." }
    require(occurrence.matches(Regex("[A-Za-z0-9-]{1,64}")))
    val origin = youtubeAppOrigin(appId)
    val checked = target.eligibility.videos.map { it.videoId }
    val params = linkedMapOf("enablejsapi" to "1", "controls" to "1", "autoplay" to "0",
        "playsinline" to "1", "origin" to origin)
    if (checked.size > 1) params["playlist"] = checked.drop(1).joinToString(",")
    if (target.selection.startSeconds > 0) params["start"] = target.selection.startSeconds.toString()
    val url = "https://www.youtube-nocookie.com/embed/" + checked.first() + "?" +
        params.entries.joinToString("&") { it.key + "=" + URLEncoder.encode(it.value, "UTF-8") }
    val color = if (dark) "#061727" else "#CCD0D3"
    return "<!doctype html><html><head><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">" +
        "<meta name=\"referrer\" content=\"strict-origin-when-cross-origin\">" +
        "<style>html,body{margin:0;width:100%;height:100%;background:" + color + ";overflow:hidden}" +
        "iframe{display:block;width:100%;height:100%;min-width:200px;min-height:200px;border:0}</style></head><body>" +
        "<iframe id=\"player\" title=\"YouTube player\" src=\"" + url.replace("&", "&amp;") +
        "\" referrerpolicy=\"strict-origin-when-cross-origin\" allow=\"autoplay; encrypted-media; fullscreen\" allowfullscreen></iframe>" +
        "<script>var player=null,alive=true;const owner=" + JSONObject.quote(occurrence) + ";" +
        "const admitted=new Set(" + JSONArray(checked).toString() + ");" +
        "function report(k,v){if(alive&&window.BluefinYouTube){BluefinYouTube.event(owner,k,JSON.stringify(v||{}));}}" +
        "function checkedVideo(){if(!alive||!player||!player.getVideoUrl)return null;let id=null;" +
        "try{const u=new URL(player.getVideoUrl());if(['https:','http:'].includes(u.protocol)&&" +
        "['youtube.com','www.youtube.com','m.youtube.com'].includes(u.hostname)){id=u.searchParams.get('v');}}catch(e){}" +
        "if(!id||!(/^[A-Za-z0-9_-]{11}$/).test(id))return null;" +
        "if(!admitted.has(id)){report('unchecked',{});alive=false;try{player.stopVideo();}catch(e){}return null;}return id;}" +
        "function onYouTubeIframeAPIReady(){if(!alive)return;player=new YT.Player('player',{events:{" +
        "onReady:function(){checkedVideo();if(alive)report('ready',{});}," +
        "onStateChange:function(e){const id=checkedVideo();if(id)report('state',{state:e.data,videoId:id});}," +
        "onError:function(e){report('error',{code:e.data});}," +
        "onAutoplayBlocked:function(){report('blocked',{});}}});}" +
        "window.bluefinPlay=function(){if(alive&&player&&checkedVideo()){player.playVideo();}};" +
        "window.bluefinStop=function(){alive=false;if(player){player.stopVideo();player.destroy();player=null;}};" +
        "setInterval(function(){if(alive&&player&&player.getCurrentTime&&player.getDuration){const id=checkedVideo();" +
        "if(id){report('progress',{videoId:id,position:player.getCurrentTime(),duration:player.getDuration()});}}},1000);" +
        "</script><script src=\"https://www.youtube.com/iframe_api\" referrerpolicy=\"strict-origin-when-cross-origin\"" +
        " onerror=\"report('error',{code:0})\"></script></body></html>"
}
