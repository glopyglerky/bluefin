package org.bluefin.android

import android.content.Context
import android.content.SharedPreferences
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import org.json.JSONArray
import org.json.JSONObject
import java.net.URI
import java.security.MessageDigest
import java.time.OffsetDateTime

internal val publicSportsDiscoveryOperations = setOf(
    "publicSportsDirectory", "publicSportsCompetitionInfo", "publicSportsCompetition",
    "publicSportsEventContests", "publicSportsContest"
)

internal object DiscoveryContract {
    fun text(value: JSONObject, key: String, bound: Int, optional: Boolean = false): String? {
        if (optional && (!value.has(key) || value.isNull(key))) return null
        return value.getString(key).also {
            require(it.isNotEmpty() && it.toByteArray(Charsets.UTF_8).size <= bound && it.none(Char::isISOControl))
        }
    }
    fun number(value: JSONObject, key: String, range: IntRange, optional: Boolean = false): Int? {
        if (optional && (!value.has(key) || value.isNull(key))) return null
        val raw = value.get(key)
        require(raw is Number && raw.toDouble().isFinite() &&
            raw.toDouble() == raw.toLong().toDouble() && raw.toLong() in range.first.toLong()..range.last.toLong())
        return raw.toInt()
    }
    fun boolean(value: JSONObject, key: String, optional: Boolean = false): Boolean? {
        if (optional && (!value.has(key) || value.isNull(key))) return null
        return requireNotNull(value.get(key) as? Boolean)
    }
    fun rows(value: JSONObject, key: String, max: Int): List<JSONObject> {
        val rows = value.getJSONArray(key); require(rows.length() <= max)
        return (0 until rows.length()).map(rows::getJSONObject)
    }
    fun objectOrNull(value: JSONObject, key: String): JSONObject? =
        if (!value.has(key) || value.isNull(key)) null else value.getJSONObject(key)
    fun time(value: JSONObject, key: String, optional: Boolean = true): String? =
        text(value, key, 64, optional)?.also { OffsetDateTime.parse(it) }
    fun id(value: String) = value.matches(Regex("[A-Za-z0-9_-]{1,64}"))
    fun slug(value: String, dotted: Boolean = false) =
        value.matches(Regex(if (dotted) "[a-z0-9][a-z0-9._-]{0,63}" else "[a-z0-9][a-z0-9-]{0,63}")) &&
            ".." !in value && !value.endsWith('.')
    fun competition(value: String): List<String> {
        val parts = value.split(':')
        require(parts.size == 3 && parts[0] == "espn" && slug(parts[1]) && slug(parts[2], true))
        return parts
    }
    fun cursor(value: String) = value.matches(Regex("[A-Za-z0-9_-]{1,1024}"))
    fun eventURL(raw: String?, competitionId: String, eventId: String): String? {
        if (raw == null) return null
        val key = competition(competitionId)
        val uri = URI(raw)
        require(raw.length <= 1024 && raw.all { it.code in 33..126 } && '%' !in raw && '\\' !in raw && ".." !in raw &&
            uri.scheme == "https" && uri.host == "www.espn.com" && uri.port == -1 &&
            uri.rawUserInfo == null && uri.rawFragment == null)
        val parts = uri.path.trim('/').split('/')
        val prefix = parts.firstOrNull()
        val correctSport = when (key[1]) {
            "soccer", "rugby", "tennis", "golf", "mma" -> prefix == key[1]
            "australian-football" -> prefix == "afl"
            "racing" -> prefix == key[2] || prefix == "racing"
            else -> prefix == key[1] || prefix == key[2]
        }
        require(correctSport)
        if (key[1] == "golf") require(uri.path == "/golf/leaderboard" && uri.rawQuery == "tournamentId=" + eventId)
        else require(uri.rawQuery == null && parts.zipWithNext().any {
            it.first in setOf("gameId", "eventId", "id") && it.second == eventId
        })
        return raw
    }
    fun source(raw: String, request: PublicSportsDiscoveryRequest) {
        val uri = URI(raw)
        require(raw.length <= 1024 && '%' !in raw && '\\' !in raw && ".." !in raw &&
            uri.scheme == "https" && uri.port == -1 && uri.rawUserInfo == null && uri.rawFragment == null)
        if (request.operation == "publicSportsDirectory") {
            val path = "/v2/sports" + (request.sport?.let { "/" + it + "/leagues" } ?: "")
            require(uri.host == "sports.core.api.espn.com" && uri.path == path)
            val query = uri.rawQuery?.split('&').orEmpty()
            require(query.size == 2 && query[0] == "limit=20" &&
                query[1].matches(Regex("page=[0-9]{1,4}")) && query[1].substringAfter('=').toInt() in 1..5000)
            return
        }
        val key = competition(requireNotNull(request.competitionId))
        val route = key[1] + "/" + key[2]
        val expected = when {
            request.operation == "publicSportsCompetitionInfo" ->
                "https://sports.core.api.espn.com/v2/sports/" + key[1] + "/leagues/" + key[2] + "?lang=en&region=us"
            request.detail -> "https://site.api.espn.com/apis/site/v2/sports/" + route + "/summary?event=" + request.contestId
            else -> "https://site.api.espn.com/apis/site/v2/sports/" + route + "/scoreboard?dates=" + request.date?.replace("-", "")
        }
        require(raw == expected)
    }
}

internal data class PublicSportsDiscoveryRequest(
    val operation: String = "publicSportsDirectory",
    val sport: String? = null,
    val competitionId: String? = null,
    val date: String? = null,
    val eventId: String? = null,
    val contestId: String? = null,
    val participantIds: List<String>? = null,
    val detail: Boolean = false
) {
    val key get() = listOf(operation, sport, competitionId, date, eventId, contestId,
        participantIds?.joinToString("/"), detail.toString()).joinToString("|")
    val polls get() = operation in setOf("publicSportsCompetition", "publicSportsEventContests", "publicSportsContest")
    fun fields(cursor: String? = null): JSONObject {
        require(operation in publicSportsDiscoveryOperations)
        val value = JSONObject()
        if (operation == "publicSportsDirectory") {
            require(competitionId == null && date == null && eventId == null && contestId == null && participantIds == null && !detail)
            sport?.let { require(DiscoveryContract.slug(it)); value.put("sport", it) }
        } else {
            require(sport == null)
            val key = DiscoveryContract.competition(requireNotNull(competitionId))
            value.put("competitionId", competitionId)
            if (operation != "publicSportsCompetitionInfo") {
                require(date != null && publicSportsDate(date)); value.put("date", date)
            } else require(date == null)
            if (operation in setOf("publicSportsEventContests", "publicSportsContest")) {
                require(eventId != null && DiscoveryContract.id(eventId)); value.put("eventId", eventId)
            } else require(eventId == null)
            if (operation == "publicSportsContest") {
                require(contestId != null && DiscoveryContract.id(contestId)); value.put("contestId", contestId)
                participantIds?.let {
                    require(it.size == 2 && it.distinct().size == 2 && it.all(DiscoveryContract::id))
                    value.put("participantIds", JSONArray(it))
                }
                if (detail) {
                    require(key[1] in setOf("football", "basketball", "baseball", "hockey", "soccer") &&
                        eventId == contestId && publicSportsId(contestId) &&
                        participantIds?.all(::publicSportsId) == true)
                    value.put("detail", true)
                }
            } else require(contestId == null && participantIds == null && !detail)
        }
        cursor?.let {
            require(operation != "publicSportsCompetitionInfo" && DiscoveryContract.cursor(it))
            value.put("cursor", it)
        }
        return value
    }
}

internal fun publicSportsDiscoveryFields(operation: String, fields: JSONObject): JSONObject {
    val allowed = when (operation) {
        "publicSportsDirectory" -> setOf("sport", "cursor")
        "publicSportsCompetitionInfo" -> setOf("competitionId")
        "publicSportsCompetition" -> setOf("competitionId", "date", "cursor")
        "publicSportsEventContests" -> setOf("competitionId", "date", "eventId", "cursor")
        "publicSportsContest" -> setOf("competitionId", "date", "eventId", "contestId", "participantIds", "cursor", "detail")
        else -> error("Unsupported public sports discovery operation")
    }
    require(fields.toString().toByteArray(Charsets.UTF_8).size <= 16 * 1024 &&
        fields.keys().asSequence().all { it in allowed })
    fun field(name: String): String? = if (fields.has(name)) fields.getString(name) else null
    val participants = if (!fields.has("participantIds")) null else fields.getJSONArray("participantIds").let {
        require(it.length() == 2); (0 until it.length()).map(it::getString)
    }
    val request = PublicSportsDiscoveryRequest(operation, field("sport"), field("competitionId"), field("date"),
        field("eventId"), field("contestId"), participants, if (fields.has("detail")) requireNotNull(DiscoveryContract.boolean(fields, "detail")) else false)
    return request.fields(field("cursor"))
}

internal data class DiscoveryRecord(val id: String, val sport: String, val slug: String?, val name: String,
    val nameStatus: String?, val sourceUrl: String) {
    companion object {
        fun parse(value: JSONObject, isCompetition: Boolean): DiscoveryRecord {
            require(value.getString("providerId") == "espn" && value.getString("dataAuthorization") == "operatorEvidenceRequired")
            val sport = requireNotNull(DiscoveryContract.text(value, "sport", 64)); require(DiscoveryContract.slug(sport))
            val id = requireNotNull(DiscoveryContract.text(value, "id", 140))
            val name = requireNotNull(DiscoveryContract.text(value, "name", 256))
            val slug = DiscoveryContract.text(value, "slug", 64, true)
            val status = DiscoveryContract.text(value, "nameStatus", 32, true)
            val source = requireNotNull(DiscoveryContract.text(value, "sourceUrl", 1024))
            if (isCompetition) require(slug != null && DiscoveryContract.slug(slug, true) &&
                id == "espn:" + sport + ":" + slug && status in setOf("publisherName", "providerKey") &&
                source == "https://sports.core.api.espn.com/v2/sports/" + sport + "/leagues/" + slug + "?lang=en&region=us")
            else require(id == "espn:" + sport && source == "https://sports.core.api.espn.com/v2/sports/" + sport)
            DiscoveryContract.text(value, "abbreviation", 64, true)
            return DiscoveryRecord(id, sport, slug, name, status, source)
        }
    }
}
internal data class DiscoveryStatus(val state: String, val detail: String?, val period: Int?, val clock: String?, val completed: Boolean?) {
    val label get() = detail ?: when (state) { "pre" -> "Scheduled"; "in" -> "Live"; "post" -> "Completed"; else -> "Status not reported" }
    companion object {
        fun parse(value: JSONObject): DiscoveryStatus {
            val state = value.getString("state"); require(state in setOf("pre", "in", "post", "unknown"))
            return DiscoveryStatus(state, DiscoveryContract.text(value, "detail", 256, true),
                DiscoveryContract.number(value, "period", 0..10000, true), DiscoveryContract.text(value, "clock", 64, true),
                DiscoveryContract.boolean(value, "completed", true))
        }
    }
}
internal data class DiscoverySegment(val period: Int?, val label: String?, val value: String,
    val tiebreak: String?, val winner: Boolean?, val children: List<DiscoverySegment>) {
    val title get() = label ?: period?.let { "Period " + it } ?: "Reported score"
    companion object {
        fun parse(value: JSONObject, depth: Int, budget: IntArray): DiscoverySegment {
            require(depth <= 2 && ++budget[0] <= 256)
            return DiscoverySegment(DiscoveryContract.number(value, "period", 0..10000, true),
                DiscoveryContract.text(value, "label", 64, true), requireNotNull(DiscoveryContract.text(value, "value", 64)),
                DiscoveryContract.text(value, "tiebreak", 32, true), DiscoveryContract.boolean(value, "winner", true),
                DiscoveryContract.rows(value, "children", 100).map { parse(it, depth + 1, budget) })
        }
    }
}
internal data class DiscoveryMetric(val name: String, val label: String, val value: String)
internal data class DiscoveryMember(val id: String?, val name: String)
internal data class DiscoveryParticipant(val id: String, val kind: String, val name: String,
    val abbreviation: String?, val shortName: String?, val side: String?, val order: Int?, val score: String?,
    val winner: Boolean?, val segments: List<DiscoverySegment>, val metrics: List<DiscoveryMetric>,
    val members: List<DiscoveryMember>, val logo: String?) {
    companion object {
        fun parse(value: JSONObject): DiscoveryParticipant {
            val id = requireNotNull(DiscoveryContract.text(value, "id", 64)); require(DiscoveryContract.id(id))
            val kind = value.getString("kind"); require(kind in setOf("team", "athlete", "roster"))
            val side = DiscoveryContract.text(value, "side", 4, true)?.also { require(it in setOf("home", "away")) }
            val budget = intArrayOf(0)
            val metrics = DiscoveryContract.rows(value, "metrics", 20).map {
                DiscoveryMetric(requireNotNull(DiscoveryContract.text(it, "name", 96)),
                    requireNotNull(DiscoveryContract.text(it, "label", 128)), requireNotNull(DiscoveryContract.text(it, "value", 128)))
            }
            require(metrics.map { it.name }.distinct().size == metrics.size)
            val members = DiscoveryContract.rows(value, "members", 4).map {
                DiscoveryMember(DiscoveryContract.text(it, "id", 64, true)?.also { member -> require(DiscoveryContract.id(member)) },
                    requireNotNull(DiscoveryContract.text(it, "name", 256)))
            }
            require(kind != "roster" || members.isNotEmpty())
            return DiscoveryParticipant(id, kind, requireNotNull(DiscoveryContract.text(value, "name", 256)),
                DiscoveryContract.text(value, "abbreviation", 32, true), DiscoveryContract.text(value, "shortName", 128, true),
                side, DiscoveryContract.number(value, "order", 0..10000, true), DiscoveryContract.text(value, "score", 64, true),
                DiscoveryContract.boolean(value, "winner", true),
                DiscoveryContract.rows(value, "segments", 100).map { DiscoverySegment.parse(it, 0, budget) }, metrics, members,
                DiscoveryContract.text(value, "logo", 256, true)?.also { require(publicSportsLogo(it)) })
        }
    }
}
internal data class DiscoveryEvent(val id: String, val kind: String, val name: String, val date: String?,
    val endDate: String?, val status: DiscoveryStatus, val sourceUrl: String?, val contestCount: Int,
    val participantCount: Int?, val participants: List<DiscoveryParticipant>) {
    companion object {
        fun parse(value: JSONObject, competition: String): DiscoveryEvent {
            val id = requireNotNull(DiscoveryContract.text(value, "id", 64)); require(DiscoveryContract.id(id))
            val kind = value.getString("kind"); require(kind in setOf("teamMatch", "athleteMatch", "leaderboard", "tournament", "unsupported"))
            val participants = DiscoveryContract.rows(value, "participants", 2).map(DiscoveryParticipant::parse)
            require(participants.map { it.id }.distinct().size == participants.size)
            return DiscoveryEvent(id, kind, requireNotNull(DiscoveryContract.text(value, "name", 256)),
                DiscoveryContract.time(value, "date"), DiscoveryContract.time(value, "endDate"),
                DiscoveryStatus.parse(value.getJSONObject("status")),
                DiscoveryContract.eventURL(DiscoveryContract.text(value, "sourceUrl", 1024, true), competition, id),
                requireNotNull(DiscoveryContract.number(value, "contestCount", 0..512)),
                DiscoveryContract.number(value, "participantCount", 0..512, true), participants)
        }
    }
}
internal data class DiscoveryState(val possession: String?, val down: String?, val yards: Int?,
    val balls: Int?, val strikes: Int?, val outs: Int?, val first: Boolean?, val second: Boolean?, val third: Boolean?) {
    val hasValues get() = possession != null || down != null || yards != null || balls != null || strikes != null ||
        outs != null || first != null || second != null || third != null
    companion object {
        fun parse(value: JSONObject, status: String, participants: Set<String>): DiscoveryState {
            val result = DiscoveryState(DiscoveryContract.text(value, "possessionParticipantId", 64, true)?.also { require(it in participants) },
                DiscoveryContract.text(value, "downAndDistance", 128, true), DiscoveryContract.number(value, "yardsToEndzone", 0..100, true),
                DiscoveryContract.number(value, "balls", 0..4, true), DiscoveryContract.number(value, "strikes", 0..3, true),
                DiscoveryContract.number(value, "outs", 0..3, true), DiscoveryContract.boolean(value, "onFirst", true),
                DiscoveryContract.boolean(value, "onSecond", true), DiscoveryContract.boolean(value, "onThird", true))
            require(status == "in" || !result.hasValues)
            return result
        }
    }
}
internal data class DiscoveryBaseball(val playId: String, val inning: Int?, val half: String?,
    val balls: Int?, val strikes: Int?, val outs: Int?, val first: Boolean?, val second: Boolean?, val third: Boolean?)
internal data class DiscoveryFootball(val possession: String, val yards: Int, val down: String, val firstDown: Int?)
internal data class DiscoveryReportedState(val possession: String?, val latest: PublicSportsPlay?,
    val metrics: List<PublicSportsStat>, val baseball: DiscoveryBaseball?)
internal data class DiscoveryDrive(val id: String, val teamId: String?, val description: String?, val result: String?, val plays: List<String>)
internal data class DiscoveryCapabilities(val summary: Boolean, val stats: String, val plays: String, val state: String, val source: String)

private fun discoveryStat(value: JSONObject) = PublicSportsStat(
    requireNotNull(DiscoveryContract.text(value, "name", 256)), requireNotNull(DiscoveryContract.text(value, "label", 512)),
    DiscoveryContract.text(value, "home", 512, true), DiscoveryContract.text(value, "away", 512, true))
private fun discoveryPlay(value: JSONObject, participants: Set<String>): PublicSportsPlay {
    val id = requireNotNull(DiscoveryContract.text(value, "id", 20)); require(publicSportsId(id))
    return PublicSportsPlay(id, requireNotNull(DiscoveryContract.text(value, "text", 2048)),
        DiscoveryContract.number(value, "period", 0..50, true), DiscoveryContract.text(value, "clock", 64, true),
        DiscoveryContract.text(value, "homeScore", 64, true), DiscoveryContract.text(value, "awayScore", 64, true),
        requireNotNull(DiscoveryContract.boolean(value, "scoring")),
        DiscoveryContract.text(value, "teamId", 20, true)?.also { require(it in participants) })
}

internal data class DiscoveryContest(val id: String, val kind: String, val name: String?, val grouping: String?,
    val date: String?, val endDate: String?, val round: String?, val status: DiscoveryStatus,
    val participantCount: Int, val participants: List<DiscoveryParticipant>, val state: DiscoveryState,
    val capabilities: DiscoveryCapabilities, val stats: List<PublicSportsStat>, val plays: List<PublicSportsPlay>,
    val latest: PublicSportsPlay?, val reported: DiscoveryReportedState?, val football: DiscoveryFootball?,
    val drives: List<DiscoveryDrive>) {
    val selectionIds get() = if (kind in setOf("teamMatch", "athleteMatch")) participants.map { it.id } else null
    fun validateSummaryIdentity(competitionId: String, eventId: String) {
        val sport = DiscoveryContract.competition(competitionId)[1]
        val supported = kind == "teamMatch" && sport in setOf("football", "basketball", "baseball", "hockey", "soccer") &&
            id == eventId && publicSportsId(id) && participantCount == 2 && participants.size == 2 &&
            participants.all { it.kind == "team" && publicSportsId(it.id) } && participants.map { it.side } == listOf("home", "away")
        require(capabilities.summary == supported && (capabilities.source != "summary" || supported))
    }
    companion object {
        fun parse(value: JSONObject, competitionId: String, preview: Boolean): DiscoveryContest {
            val sport = DiscoveryContract.competition(competitionId)[1]
            val id = requireNotNull(DiscoveryContract.text(value, "id", 64)); require(DiscoveryContract.id(id))
            val kind = value.getString("kind"); require(kind in setOf("teamMatch", "athleteMatch", "leaderboard", "unsupported"))
            val status = DiscoveryStatus.parse(value.getJSONObject("status"))
            val count = requireNotNull(DiscoveryContract.number(value, "participantCount", 0..512))
            val participants = DiscoveryContract.rows(value, "participants", if (preview) 2 else 20).map(DiscoveryParticipant::parse)
            val ids = participants.map { it.id }.toSet(); require(ids.size == participants.size && participants.size <= count)
            if (kind in setOf("teamMatch", "athleteMatch")) require(count == 2 && participants.size == 2)
            if (kind == "teamMatch") require(participants.all { it.kind == "team" } && participants.map { it.side } == listOf("home", "away"))
            if (kind == "athleteMatch") require(participants.all { it.kind in setOf("athlete", "roster") })
            if (kind == "leaderboard") require(participants.all { it.kind == "athlete" })
            val caps = value.getJSONObject("detailCapabilities")
            val capabilities = DiscoveryCapabilities(requireNotNull(DiscoveryContract.boolean(caps, "summary")), caps.getString("stats"),
                caps.getString("plays"), caps.getString("state"), caps.getString("source"))
            require(capabilities.stats in setOf("available", "notReported") && capabilities.plays in setOf("available", "notReported", "unsupported") &&
                capabilities.state in setOf("available", "notReported") && capabilities.source in setOf("scoreboard", "summary"))
            if (capabilities.summary) require(kind == "teamMatch" && publicSportsId(id) &&
                sport in setOf("football", "basketball", "baseball", "hockey", "soccer") && ids.all(::publicSportsId))
            val stats = DiscoveryContract.rows(value, "stats", 50).map(::discoveryStat)
            require(stats.map { it.name }.distinct().size == stats.size)
            val plays = DiscoveryContract.rows(value, "plays", 1000).map { discoveryPlay(it, ids) }
            require(plays.map { it.id }.distinct().size == plays.size)
            val latest = DiscoveryContract.objectOrNull(value, "latestPlay")?.let { discoveryPlay(it, ids) }
            require(latest == plays.lastOrNull())
            val reported = DiscoveryContract.objectOrNull(value, "reportedState")?.let { state ->
                require(state.getString("sport") == sport && state.getString("phase") == status.state)
                val possession = DiscoveryContract.text(state, "possessionTeamId", 20, true)?.also { require(status.state == "in" && it in ids) }
                val last = DiscoveryContract.objectOrNull(state, "latestPlay")?.let { discoveryPlay(it, ids) }
                require(last == null || last == latest)
                val metrics = DiscoveryContract.rows(state, "metrics", 6).map(::discoveryStat)
                require(metrics.map { it.name }.distinct().size == metrics.size && metrics.all { it in stats })
                val baseball = DiscoveryContract.objectOrNull(state, "baseball")?.let { bases ->
                    require(sport == "baseball")
                    val play = requireNotNull(DiscoveryContract.text(bases, "playId", 20)); require(publicSportsId(play) && play == latest?.id)
                    DiscoveryBaseball(play, DiscoveryContract.number(bases, "inning", 1..50, true),
                        DiscoveryContract.text(bases, "half", 6, true)?.also { require(it in setOf("top", "bottom")) },
                        DiscoveryContract.number(bases, "balls", 0..4, true), DiscoveryContract.number(bases, "strikes", 0..3, true),
                        DiscoveryContract.number(bases, "outs", 0..3, true), DiscoveryContract.boolean(bases, "onFirst", true),
                        DiscoveryContract.boolean(bases, "onSecond", true), DiscoveryContract.boolean(bases, "onThird", true))
                }
                DiscoveryReportedState(possession, last, metrics, baseball)
            }
            val football = DiscoveryContract.objectOrNull(value, "football")?.let { position ->
                require(sport == "football" && status.state == "in")
                val possession = requireNotNull(DiscoveryContract.text(position, "possessionTeamId", 20)); require(possession in ids)
                val yards = requireNotNull(DiscoveryContract.number(position, "yardsToEndzone", 0..100))
                val first = DiscoveryContract.objectOrNull(position, "firstDown")?.let {
                    val gain = requireNotNull(DiscoveryContract.number(it, "yardsToGain", 1..100))
                    val line = requireNotNull(DiscoveryContract.number(it, "yardsToEndzone", 0..100))
                    require(gain <= yards && yards - gain == line); line
                }
                DiscoveryFootball(possession, yards, requireNotNull(DiscoveryContract.text(position, "downAndDistance", 256)), first)
            }
            val emitted = plays.map { it.id }.toSet()
            val driveMembers = mutableSetOf<String>()
            val drives = DiscoveryContract.rows(value, "drives", 64).map { drive ->
                require(sport == "football")
                val driveId = requireNotNull(DiscoveryContract.text(drive, "id", 20)); require(publicSportsId(driveId))
                val playIds = drive.getJSONArray("playIds"); require(playIds.length() <= 1000)
                val members = (0 until playIds.length()).map { playIds.getString(it).also { play ->
                    require(play in emitted && driveMembers.add(play))
                } }
                DiscoveryContract.boolean(drive, "scoring", true)
                DiscoveryDrive(driveId, DiscoveryContract.text(drive, "teamId", 20, true)?.also { require(it in ids) },
                    DiscoveryContract.text(drive, "description", 240, true), DiscoveryContract.text(drive, "result", 64, true), members)
            }
            require(drives.map { it.id }.distinct().size == drives.size)
            if (capabilities.source == "scoreboard") require(stats.isEmpty() && plays.isEmpty() && latest == null &&
                reported == null && football == null && drives.isEmpty())
            val group = DiscoveryContract.objectOrNull(value, "grouping")?.let {
                DiscoveryContract.text(it, "id", 64, true); DiscoveryContract.text(it, "name", 128, true)
            }
            return DiscoveryContest(id, kind, DiscoveryContract.text(value, "name", 256, true), group,
                DiscoveryContract.time(value, "date"), DiscoveryContract.time(value, "endDate"), DiscoveryContract.text(value, "round", 128, true),
                status, count, participants, DiscoveryState.parse(value.getJSONObject("state"), status.state, ids),
                capabilities, stats, plays, latest, reported, football, drives)
        }
    }
}
internal data class DiscoveryOffer(val id: String, val broadcaster: String, val medium: String,
    val country: String?, val market: String?, val language: String?, val sourceUrl: String)
internal data class DiscoveryCoverage(val observedAt: String, val offers: List<DiscoveryOffer>) {
    companion object {
        fun parse(value: JSONObject, request: PublicSportsDiscoveryRequest, event: DiscoveryEvent): DiscoveryCoverage {
            val identity = value.getJSONObject("event")
            require(identity.getString("providerId") == "espn" && identity.getString("competitionId") == request.competitionId &&
                identity.getString("eventId") == event.id && value.getString("scope") == "event" && value.getString("playback") == "sourceOnly")
            val offers = DiscoveryContract.rows(value, "offers", 32).map {
                val id = requireNotNull(DiscoveryContract.text(it, "id", 100)); require(id.matches(Regex("espn-listing:[a-f0-9]{64}")))
                val medium = it.getString("medium"); require(medium in setOf("television", "radio", "online", "unknown"))
                require(it.getString("territory") == "unverified" && it.getString("carriage") == "providerListing" &&
                    it.getString("entitlement") == "unknown" && it.getString("playback") == "sourceOnly")
                val source = requireNotNull(DiscoveryContract.text(it, "sourceUrl", 1024)); require(source == event.sourceUrl)
                DiscoveryContract.eventURL(source, requireNotNull(request.competitionId), event.id)
                DiscoveryOffer(id, requireNotNull(DiscoveryContract.text(it, "broadcaster", 160)), medium,
                    DiscoveryContract.text(it, "reportedCountry", 2, true)?.also { country -> require(country.matches(Regex("[A-Z]{2}"))) },
                    DiscoveryContract.text(it, "market", 64, true), DiscoveryContract.text(it, "language", 16, true), source)
            }
            require(offers.map { it.id }.distinct().size == offers.size)
            return DiscoveryCoverage(requireNotNull(DiscoveryContract.time(value, "observedAt", false)), offers)
        }
    }
}
internal sealed interface DiscoveryRow {
    val id: String
    data class Record(val value: DiscoveryRecord) : DiscoveryRow { override val id get() = value.id }
    data class Event(val value: DiscoveryEvent) : DiscoveryRow { override val id get() = value.id }
    data class Contest(val value: DiscoveryContest) : DiscoveryRow { override val id get() = value.id }
    data class Participant(val value: DiscoveryParticipant) : DiscoveryRow { override val id get() = value.id }
}
internal data class PublicSportsDiscoveryPage(val request: PublicSportsDiscoveryRequest, val fetchedAt: String, val stale: Boolean,
    val availability: String, val unsupported: Int, val records: List<DiscoveryRecord>, val competition: DiscoveryRecord?,
    val events: List<DiscoveryEvent>, val event: DiscoveryEvent?, val contests: List<DiscoveryContest>,
    val contest: DiscoveryContest?, val coverage: DiscoveryCoverage?, val total: Int?, val nextCursor: String?) {
    val rows: List<DiscoveryRow> get() = when (request.operation) {
        "publicSportsDirectory" -> records.map { DiscoveryRow.Record(it) }
        "publicSportsCompetition" -> events.map { DiscoveryRow.Event(it) }
        "publicSportsEventContests" -> contests.map { DiscoveryRow.Contest(it) }
        "publicSportsContest" -> contest?.participants.orEmpty().map { DiscoveryRow.Participant(it) }
        else -> emptyList()
    }
    fun old(now: Long = System.currentTimeMillis() / 1000) = stale || now - OffsetDateTime.parse(fetchedAt).toEpochSecond() > 120
    companion object {
        fun parse(value: JSONObject, request: PublicSportsDiscoveryRequest): PublicSportsDiscoveryPage {
            require(value.toString().toByteArray(Charsets.UTF_8).size <= 2 * 1024 * 1024)
            require(value.get("schema") == 1 && value.getString("provider") == "ESPN" &&
                value.getString("dataAuthorization") == "operatorEvidenceRequired")
            DiscoveryContract.source(requireNotNull(DiscoveryContract.text(value, "sourceUrl", 1024)), request)
            val fetched = requireNotNull(DiscoveryContract.time(value, "fetchedAt", false))
            require(OffsetDateTime.parse(fetched).toEpochSecond() <= System.currentTimeMillis() / 1000 + 300)
            val stale = requireNotNull(DiscoveryContract.boolean(value, "stale"))
            val availability = value.getString("availability"); require(availability in setOf("ready", "empty", "partial", "unsupported"))
            val next = DiscoveryContract.text(value, "nextCursor", 1024, true)?.also { require(DiscoveryContract.cursor(it)) }
            val total = DiscoveryContract.number(value, "total", 0..100000, true)
            val unsupported = DiscoveryContract.number(value, "unsupportedRecords", 0..512, true) ?: 0
            var records = emptyList<DiscoveryRecord>(); var events = emptyList<DiscoveryEvent>(); var contests = emptyList<DiscoveryContest>()
            var competition: DiscoveryRecord? = null; var event: DiscoveryEvent? = null
            var contest: DiscoveryContest? = null; var coverage: DiscoveryCoverage? = null
            if (request.operation == "publicSportsDirectory") {
                require(value.getString("kind") == if (request.sport == null) "sports" else "competitions")
                require(DiscoveryContract.text(value, "sport", 64, true) == request.sport)
                records = DiscoveryContract.rows(value, "items", 20).map { DiscoveryRecord.parse(it, request.sport != null) }
                require(records.map { it.id }.distinct().size == records.size && total != null && total >= records.size)
                if (request.sport != null) require(records.all { it.sport == request.sport })
            } else {
                val selectedCompetition = DiscoveryRecord.parse(value.getJSONObject("competition"), true)
                competition = selectedCompetition
                require(selectedCompetition.id == request.competitionId)
                if (request.operation != "publicSportsCompetitionInfo") {
                    require(value.getString("date") == request.date)
                    if (request.operation == "publicSportsCompetition") {
                        events = DiscoveryContract.rows(value, "events", 20).map { DiscoveryEvent.parse(it, selectedCompetition.id) }
                        require(events.map { it.id }.distinct().size == events.size && total != null && total in events.size..512)
                    } else {
                        val selectedEvent = DiscoveryEvent.parse(value.getJSONObject("event"), selectedCompetition.id)
                        event = selectedEvent
                        require(selectedEvent.id == request.eventId)
                        coverage = DiscoveryCoverage.parse(value.getJSONObject("coverage"), request, selectedEvent)
                        if (request.operation == "publicSportsEventContests") {
                            contests = DiscoveryContract.rows(value, "contests", 20).map { DiscoveryContest.parse(it, selectedCompetition.id, true) }
                            require(contests.map { it.id }.distinct().size == contests.size && total != null && total in contests.size..512)
                            contests.forEach { it.validateSummaryIdentity(selectedCompetition.id, selectedEvent.id) }
                        } else {
                            val selectedContest = DiscoveryContest.parse(value.getJSONObject("contest"), selectedCompetition.id, false)
                            contest = selectedContest
                            require(selectedContest.id == request.contestId)
                            selectedContest.validateSummaryIdentity(selectedCompetition.id, selectedEvent.id)
                            val identity = value.getJSONObject("identity")
                            require(identity.getString("providerId") == "espn" && identity.getString("competitionId") == selectedCompetition.id &&
                                identity.getString("eventId") == selectedEvent.id && identity.getString("contestId") == selectedContest.id)
                            val expected = if (identity.isNull("participantIds")) null else identity.getJSONArray("participantIds").let {
                                require(it.length() == 2); (0 until it.length()).map(it::getString)
                            }
                            require(expected == request.participantIds && selectedContest.selectionIds == request.participantIds)
                            require(selectedContest.capabilities.source == if (request.detail) "summary" else "scoreboard")
                        }
                    }
                }
            }
            return PublicSportsDiscoveryPage(request, fetched, stale, availability, unsupported, records, competition, events,
                event, contests, contest, coverage, total, next)
        }
    }
}

private val discoveryMetadataSlots = Semaphore(2)
internal suspend fun CoreClient.publicSportsDiscovery(request: PublicSportsDiscoveryRequest, cursor: String? = null,
    current: () -> Boolean = { true }): PublicSportsDiscoveryPage {
    suspend fun read(): PublicSportsDiscoveryPage {
        currentCoroutineContext().ensureActive()
        if (!current()) throw CancellationException("The sports selection changed.")
        val response = publicSportsCall(request.operation, request.fields(cursor), current)
        currentCoroutineContext().ensureActive()
        if (!current()) throw CancellationException("The sports selection changed.")
        return PublicSportsDiscoveryPage.parse(response, request)
    }
    return if (request.operation == "publicSportsCompetitionInfo") discoveryMetadataSlots.withPermit { read() } else read()
}

/** Geometry retains every discovered position; only four contiguous 20-row pages retain payloads. */
internal class PublicSportsDiscoveryWindow(val request: PublicSportsDiscoveryRequest) {
    data class Point(val index: Int, val cursor: String?, val start: Int)
    data class Located(val position: Int, val row: DiscoveryRow, val fetchedAt: String)
    private val known = mutableListOf(Point(0, null, 0))
    private val counts = mutableMapOf<Int, Int>()
    private val identities = mutableMapOf<Int, String>()
    private fun fingerprint(rows: List<DiscoveryRow>) = MessageDigest.getInstance("SHA-256")
        .digest(rows.joinToString("|") { it.id }.toByteArray(Charsets.UTF_8)).joinToString("") { "%02x".format(it) }
    private val pages = sortedMapOf<Int, PublicSportsDiscoveryPage>()
    private var acceptedTotal: Int? = null
    val first get() = known.first()
    val pageCount get() = pages.size
    val retainedRowCount get() = pages.values.sumOf { it.rows.size }
    val rowCount get() = counts.entries.maxOfOrNull { known[it.key].start + it.value } ?: 0
    val frontier get() = known.lastOrNull()?.takeIf { !counts.containsKey(it.index) }
    fun point(index: Int) = known.getOrNull(index)
    fun after(point: Point) = known.getOrNull(point.index + 1)
    fun contains(point: Point) = pages.containsKey(point.index)
    fun participant(id: String): DiscoveryParticipant? = pages.values.asSequence().flatMap { it.contest?.participants.orEmpty().asSequence() }.firstOrNull { it.id == id }
    fun recordsAt(positions: List<Int>): List<DiscoveryRecord> = positions.distinct().mapNotNull { position ->
        (row(position)?.row as? DiscoveryRow.Record)?.value
    }
    fun pointAt(position: Int): Point? = known.lastOrNull {
        val count = counts[it.index] ?: 0
        position >= it.start && position < it.start + count
    }
    fun row(position: Int): Located? {
        val point = pointAt(position) ?: return null
        val page = pages[point.index] ?: return null
        return page.rows.getOrNull(position - point.start)?.let { Located(position, it, page.fetchedAt) }
    }
    fun needed(first: Int, last: Int): Point? {
        if (rowCount == 0) return frontier
        for (position in first.coerceAtLeast(0)..last.coerceAtMost(rowCount - 1)) {
            pointAt(position)?.takeIf { !contains(it) }?.let { return it }
        }
        val lastPoint = pointAt(last.coerceAtMost(rowCount - 1))
        if (lastPoint != null) {
            val end = lastPoint.start + (counts[lastPoint.index] ?: 0)
            if (last >= end - 4) after(lastPoint)?.takeIf { !contains(it) }?.let { return it }
        }
        return null
    }
    fun accept(point: Point, page: PublicSportsDiscoveryPage) {
        require(known.getOrNull(point.index) == point && page.request == request)
        val rows = page.rows; require(rows.size <= 20)
        val total = page.total ?: page.contest?.participantCount ?: 0
        val end = point.start + rows.size
        check(end <= total && (page.nextCursor == null && end == total || page.nextCursor != null && end < total)) {
            "The provider returned an inconsistent result boundary. Refresh this selection."
        }
        check(acceptedTotal == null || acceptedTotal == total) {
            "The provider changed its result count. Refresh this selection."
        }
        if (counts.containsKey(point.index)) {
            check(counts[point.index] == rows.size && identities[point.index] == fingerprint(rows)) {
                "The provider changed this page. Refresh this selection."
            }
            // Shared discovery cursors are deterministic, scoped identity snapshots.
            // Unlike random service cursors, a changed continuation requires a fresh list.
            check(known.getOrNull(point.index + 1)?.cursor == page.nextCursor) {
                "The provider changed the continuation. Refresh this selection."
            }
        } else {
            require(point.index == known.lastIndex)
            page.nextCursor?.let {
                check(known.size < 5000 && known.none { existing -> existing.cursor == it }) {
                    "The provider repeated or exceeded its continuation. Refresh this selection."
                }
                known += Point(point.index + 1, it, point.start + rows.size)
            }
            counts[point.index] = rows.size; identities[point.index] = fingerprint(rows)
        }
        acceptedTotal = total
        pages[point.index] = page
        var left = point.index; var right = point.index
        while (pages.containsKey(left - 1)) left--
        while (pages.containsKey(right + 1)) right++
        pages.keys.toList().filter { it < left || it > right }.forEach { pages.remove(it) }
        while (pages.size > 4) {
            if (pages.firstKey() == point.index) pages.remove(pages.lastKey()) else pages.remove(pages.firstKey())
        }
    }
}

@Stable internal class PublicSportsDiscoveryLoad(val request: PublicSportsDiscoveryRequest) {
    var window by mutableStateOf(PublicSportsDiscoveryWindow(request)); private set
    var response by mutableStateOf<PublicSportsDiscoveryPage?>(null); private set
    var details by mutableStateOf<PublicSportsDiscoveryPage?>(null); private set
    var detailsStale by mutableStateOf(false); private set
    var loading by mutableStateOf(false); private set
    var detailLoading by mutableStateOf(false); private set
    var problem by mutableStateOf<String?>(null); private set
    var detailProblem by mutableStateOf<String?>(null); private set
    var revision by mutableIntStateOf(0); private set
    var wantsDetails = false; private set
    var retryPoint: PublicSportsDiscoveryWindow.Point? = window.first; private set
    var continueEmpty by mutableStateOf(false); private set
    var retryReset = false; private set
    private var refreshWindow: PublicSportsDiscoveryWindow? = null
    private var generation = 0
    private var detailGeneration = 0
    fun invalidate() {
        generation++; detailGeneration++; loading = false; detailLoading = false
        detailsStale = details != null
        if (refreshWindow != null) { refreshWindow = null; retryPoint = window.first; retryReset = false }
    }
    suspend fun load(start: PublicSportsDiscoveryWindow.Point, reset: Boolean = false, current: () -> Boolean,
        fetch: suspend (PublicSportsDiscoveryRequest, String?, () -> Boolean) -> PublicSportsDiscoveryPage) {
        if (loading || !current()) return
        val target = if (reset) PublicSportsDiscoveryWindow(request) else window
        refreshWindow = if (reset) target else null
        loadInto(target, if (reset) target.first else start, current, fetch)
    }
    suspend fun retry(current: () -> Boolean,
        fetch: suspend (PublicSportsDiscoveryRequest, String?, () -> Boolean) -> PublicSportsDiscoveryPage) {
        if (loading || !current()) return
        val point = retryPoint ?: return
        loadInto(refreshWindow ?: window, point, current, fetch)
    }
    private suspend fun loadInto(targetWindow: PublicSportsDiscoveryWindow, start: PublicSportsDiscoveryWindow.Point,
        current: () -> Boolean,
        fetch: suspend (PublicSportsDiscoveryRequest, String?, () -> Boolean) -> PublicSportsDiscoveryPage) {
        val own = ++generation; detailGeneration++; detailLoading = false; detailsStale = details != null
        loading = true; problem = null; continueEmpty = false
        var point = start
        fun active() = generation == own && current()
        try {
            repeat(5) {
                if (!active()) throw CancellationException("This sports selection is no longer active.")
                retryPoint = point; retryReset = targetWindow !== window
                val page = fetch(request, point.cursor, ::active)
                currentCoroutineContext().ensureActive()
                if (!active()) throw CancellationException("This sports selection is no longer active.")
                targetWindow.accept(point, page)
                val next = targetWindow.after(point)
                if (page.rows.isNotEmpty() || next == null) {
                    window = targetWindow; response = page; revision++
                    refreshWindow = null; retryReset = false; retryPoint = null
                    return
                }
                // A candidate refresh stays private until its bounded continuation succeeds.
                if (targetWindow === window) { response = page; revision++ }
                point = next
            }
            retryPoint = point; retryReset = targetWindow !== window; continueEmpty = true
            problem = "The provider returned five empty pages. Continue from the next page, or refresh this selection."
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Exception) {
            if (active()) problem = "This page could not refresh. Saved rows remain visible. Retry this exact page, or refresh if the provider changed its list."
        } finally { if (generation == own) loading = false }
    }
    suspend fun loadDetails(current: () -> Boolean,
        fetch: suspend (PublicSportsDiscoveryRequest, String?, () -> Boolean) -> PublicSportsDiscoveryPage) {
        if (detailLoading || response?.contest?.capabilities?.summary != true || !current()) return
        val own = ++detailGeneration; val parent = generation
        wantsDetails = true; detailLoading = true; detailProblem = null
        fun active() = own == detailGeneration && parent == generation && current()
        try {
            val selected = request.copy(detail = true)
            val result = fetch(selected, null, ::active)
            require(result.request == selected)
            currentCoroutineContext().ensureActive()
            if (active()) { details = result; detailsStale = false }
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Exception) {
            if (active()) {
                detailsStale = details != null
                detailProblem = "Detailed statistics could not refresh. The last available contest and detailed response are retained."
            }
        } finally { if (own == detailGeneration) detailLoading = false }
    }
}

internal data class DiscoveryFollowTarget(val competitionId: String, val participantKind: String, val participantId: String) {
    val key get() = competitionId + "|" + participantKind + "|" + participantId
    fun legacyKey(): String? = PublicSportsLeague.entries.firstOrNull {
        participantKind == "team" && publicSportsId(participantId) && legacyDiscoveryCompetition(it.id) == competitionId
    }?.let { "ESPN/" + it.id + "/team/" + participantId }
    fun valid() = runCatching {
        DiscoveryContract.competition(competitionId)
        participantKind in setOf("team", "athlete", "roster") && DiscoveryContract.id(participantId)
    }.getOrDefault(false)
    fun matches(competition: String, participant: DiscoveryParticipant) = valid() && competitionId == competition &&
        (participantKind == participant.kind && participantId == participant.id ||
            participantKind == "athlete" && participant.kind == "roster" && participant.members.any { it.id == participantId })
    companion object {
        fun fromKey(value: String): DiscoveryFollowTarget? = value.split('|').takeIf { it.size == 3 }?.let {
            DiscoveryFollowTarget(it[0], it[1], it[2]).takeIf(DiscoveryFollowTarget::valid)
        }
        fun legacy(value: String): DiscoveryFollowTarget? {
            if (!validPublicSportsFollowKey(value)) return null
            val parts = value.split('/')
            val competition = legacyDiscoveryCompetition(parts[1]) ?: return null
            return DiscoveryFollowTarget(competition, "team", parts[3])
        }
    }
}
private fun legacyDiscoveryCompetition(league: String): String? = when (league) {
    "nhl" -> "espn:hockey:nhl"; "nfl" -> "espn:football:nfl"; "nba" -> "espn:basketball:nba"
    "mlb" -> "espn:baseball:mlb"; "wnba" -> "espn:basketball:wnba"
    "epl" -> "espn:soccer:eng.1"; "mls" -> "espn:soccer:usa.1"; else -> null
}
/** Exact owned fields, including absence, are retained for a failed write rollback. */
internal data class DiscoveryFollowingSnapshot(val typed: Set<String>?, val teams: Set<String>?, val names: String?)
internal interface DiscoveryFollowingStorage {
    fun read(): DiscoveryFollowingSnapshot
    fun write(value: DiscoveryFollowingSnapshot): Boolean
}
internal class DiscoveryFollowingOwner(private val storage: DiscoveryFollowingStorage) {
    var targets by mutableStateOf<Set<DiscoveryFollowTarget>>(emptySet()); private set
    var labels by mutableStateOf<Map<DiscoveryFollowTarget, String>>(emptyMap()); private set
    var problem by mutableStateOf<String?>(null); private set
    private var writing = false
    private var failedSnapshot: DiscoveryFollowingSnapshot? = null
    private data class Decoded(val targets: Set<DiscoveryFollowTarget>, val labels: Map<DiscoveryFollowTarget, String>)
    private fun decode(snapshot: DiscoveryFollowingSnapshot): Decoded {
        require(snapshot.typed.orEmpty().size <= 256 && snapshot.teams.orEmpty().size <= 256)
        val typed = snapshot.typed.orEmpty().map { requireNotNull(DiscoveryFollowTarget.fromKey(it)) }
        val legacy = snapshot.teams.orEmpty().map { requireNotNull(DiscoveryFollowTarget.legacy(it)) }
        val combined = (typed + legacy).toSet(); require(combined.size <= 256)
        val raw = snapshot.names ?: "{}"; require(raw.toByteArray(Charsets.UTF_8).size <= 128 * 1024)
        val objectValue = JSONObject(raw); require(objectValue.length() <= 256)
        val names = objectValue.keys().asSequence().associate { key ->
            val target = requireNotNull(DiscoveryFollowTarget.fromKey(key))
            target to requireNotNull(DiscoveryContract.text(objectValue, key, 256))
        }
        return Decoded(combined, names.filterKeys { it in combined })
    }
    @Synchronized fun read(): Set<DiscoveryFollowTarget> {
        if (writing || failedSnapshot != null) return targets
        try {
            val decoded = decode(storage.read())
            targets = decoded.targets; labels = decoded.labels; problem = null
        } catch (_: Exception) {
            problem = "Saved sports follows are unreadable or exceed the limit. The stored list has been preserved."
        }
        return targets
    }
    @Synchronized fun set(target: DiscoveryFollowTarget, enabled: Boolean, displayName: String?) {
        require(target.valid())
        if (displayName != null) require(displayName.isNotEmpty() &&
            displayName.toByteArray(Charsets.UTF_8).size <= 256 && displayName.none(Char::isISOControl))
        if (writing) return
        val before: DiscoveryFollowingSnapshot
        val decoded: Decoded
        try {
            val observed = storage.read()
            require(failedSnapshot == null || failedSnapshot == observed) { "The saved follows changed after a failed write." }
            before = observed
            decoded = decode(before)
        } catch (_: Exception) {
            problem = "Saved sports follows are unreadable or exceed the limit. Reload or repair the saved list before changing it."
            return
        }
        val after = if (enabled) decoded.targets + target else decoded.targets - target
        if (after.size > 256) { problem = "Unfollow a participant before adding another."; return }
        val nextLabels = decoded.labels.filterKeys { it in after }.toMutableMap()
        if (enabled && displayName != null) nextLabels[target] = displayName
        val encodedNames = JSONObject()
        nextLabels.forEach { (key, name) -> encodedNames.put(key.key, name) }
        val next = DiscoveryFollowingSnapshot(after.filter { it.legacyKey() == null }.map { it.key }.toSet(),
            after.mapNotNull(DiscoveryFollowTarget::legacyKey).toSet(), encodedNames.toString())
        // SharedPreferences updates its memory and listeners even when commit() returns false.
        // Readers keep the accepted selection throughout both the attempt and exact rollback.
        targets = decoded.targets; labels = decoded.labels; writing = true
        try {
            if (storage.write(next)) {
                targets = after; labels = nextLabels.toMap(); failedSnapshot = null; problem = null
            } else {
                failedSnapshot = before
                runCatching { storage.write(before) }
                problem = "The sports follow could not be saved. Your previous selection is retained. Try again."
            }
        } catch (_: Exception) {
            failedSnapshot = before
            runCatching { storage.write(before) }
            problem = "The sports follow could not be saved. Your previous selection is retained. Try again."
        } finally { writing = false }
    }
}
internal object PublicSportsDiscoveryFollowing {
    private const val KEY = "discoveryTargetsV1"
    private const val NAMES = "discoveryNamesV1"
    private val owners = java.util.IdentityHashMap<SharedPreferences, DiscoveryFollowingOwner>()
    private var observedOwner by mutableStateOf<DiscoveryFollowingOwner?>(null)
    val problem get() = observedOwner?.problem
    @Synchronized internal fun owner(context: Context): DiscoveryFollowingOwner {
        val prefs = PublicSportsFollowing.store(context)
        val owner = owners.getOrPut(prefs) {
            DiscoveryFollowingOwner(object : DiscoveryFollowingStorage {
                override fun read() = DiscoveryFollowingSnapshot(
                    if (prefs.contains(KEY)) prefs.getStringSet(KEY, null)?.toSet() else null,
                    if (prefs.contains("teams")) prefs.getStringSet("teams", null)?.toSet() else null,
                    if (prefs.contains(NAMES)) prefs.getString(NAMES, null) else null)
                override fun write(value: DiscoveryFollowingSnapshot): Boolean {
                    val editor = prefs.edit()
                    if (value.typed == null) editor.remove(KEY) else editor.putStringSet(KEY, value.typed.toSet())
                    if (value.teams == null) editor.remove("teams") else editor.putStringSet("teams", value.teams.toSet())
                    if (value.names == null) editor.remove(NAMES) else editor.putString(NAMES, value.names)
                    return editor.commit()
                }
            })
        }
        observedOwner = owner
        return owner
    }
    fun read(context: Context) = owner(context).read()
    fun names(context: Context, targets: Set<DiscoveryFollowTarget>): Map<DiscoveryFollowTarget, String> {
        val owner = owner(context)
        return owner.labels.filterKeys { it in targets }
    }
    fun set(context: Context, target: DiscoveryFollowTarget, enabled: Boolean, displayName: String? = null) {
        owner(context).set(target, enabled, displayName)
    }
}
@Composable internal fun rememberSportsDiscoveryFollowing(): Set<DiscoveryFollowTarget> {
    val context = LocalContext.current
    val owner = remember(context) { PublicSportsDiscoveryFollowing.owner(context).also { it.read() } }
    DisposableEffect(context, owner) {
        val prefs = PublicSportsFollowing.store(context)
        val listener = SharedPreferences.OnSharedPreferenceChangeListener { _, _ -> owner.read() }
        prefs.registerOnSharedPreferenceChangeListener(listener)
        onDispose { prefs.unregisterOnSharedPreferenceChangeListener(listener) }
    }
    return owner.targets
}
