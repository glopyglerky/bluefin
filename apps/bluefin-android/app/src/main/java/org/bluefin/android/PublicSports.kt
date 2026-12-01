package org.bluefin.android

import android.content.Context
import android.content.SharedPreferences
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import org.json.JSONArray
import org.json.JSONObject
import java.net.URI
import java.time.LocalDate
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/** Native presentation of the shared Rust sports contract; provider HTTP and normalization stay in Rust. */
enum class PublicSportsLeague(val id: String, val title: String) {
    NHL("nhl", "NHL"), NFL("nfl", "NFL"), NBA("nba", "NBA"), MLB("mlb", "MLB"),
    WNBA("wnba", "WNBA"), EPL("epl", "Premier League"), MLS("mls", "MLS");
    companion object { fun from(id: String) = entries.firstOrNull { it.id == id } }
}
internal fun publicSportsId(id: String) = id.matches(Regex("[0-9]{1,20}"))
internal fun publicSportsDate(value: String): Boolean = runCatching {
    val date = LocalDate.parse(value)
    value == date.toString() && date.year in 1900..2200
}.getOrDefault(false)
private fun sportsText(value: JSONObject, key: String, bound: Int, optional: Boolean = false): String? {
    if (optional && (!value.has(key) || value.isNull(key))) return null
    return value.getString(key).also {
        require(it.isNotBlank() && it.toByteArray(Charsets.UTF_8).size <= bound && it.none(Char::isISOControl)) {
            "The sports provider returned invalid text."
        }
    }
}
private fun sportsRows(value: JSONObject, key: String, bound: Int): List<JSONObject> {
    val rows = value.getJSONArray(key)
    require(rows.length() <= bound) { "The sports provider returned too many records." }
    return (0 until rows.length()).map(rows::getJSONObject)
}
private fun sportsStrings(value: JSONObject, key: String, bound: Int, textBound: Int): List<String> {
    val rows = value.getJSONArray(key); require(rows.length() <= bound)
    return (0 until rows.length()).map { rows.getString(it).also { text ->
        require(text.isNotBlank() && text.toByteArray(Charsets.UTF_8).size <= textBound && text.none(Char::isISOControl))
    } }
}
private fun sportsTime(value: JSONObject, key: String, optional: Boolean = true): String? =
    sportsText(value, key, 64, optional)?.also { OffsetDateTime.parse(it) }
private fun sportsInt(value: JSONObject, key: String): Int? {
    if (!value.has(key) || value.isNull(key)) return null
    val number = value.get(key)
    require(number is Number && number.toDouble().isFinite() &&
        number.toDouble() == number.toLong().toDouble() && number.toLong() in Int.MIN_VALUE.toLong()..Int.MAX_VALUE.toLong())
    return number.toInt()
}
internal fun publicSportsLogo(raw: String): Boolean = runCatching {
    val uri = URI(raw)
    raw.length <= 256 && raw.all { it.code in 33..126 } && '%' !in raw && '\\' !in raw && ".." !in raw &&
        uri.scheme == "https" && uri.host == "a.espncdn.com" && uri.port == -1 && uri.rawUserInfo == null &&
        uri.rawQuery == null && uri.rawFragment == null && uri.path.startsWith("/i/teamlogos/") &&
        uri.path.endsWith(".png")
}.getOrDefault(false)

data class PublicSportsTeam(val id: String, val name: String, val shortName: String?,
    val abbreviation: String?, val logo: String?, val score: String?, val record: String?) {
    fun followKey(league: PublicSportsLeague) = "ESPN/" + league.id + "/team/" + id
    companion object {
        fun parse(value: JSONObject): PublicSportsTeam {
            val id = requireNotNull(sportsText(value, "id", 20)); require(publicSportsId(id))
            val logo = sportsText(value, "logo", 256, true)?.also { require(publicSportsLogo(it)) }
            return PublicSportsTeam(id, requireNotNull(sportsText(value, "name", 1024)),
                sportsText(value, "shortName", 256, true), sportsText(value, "abbreviation", 64, true), logo,
                sportsText(value, "score", 64, true), sportsText(value, "record", 256, true))
        }
    }
}
data class PublicSportsStatus(val state: String?, val detail: String?, val period: Int?, val clock: String?)
data class PublicSportsStat(val name: String, val label: String, val home: String?, val away: String?)
data class PublicSportsPlay(val id: String, val text: String, val period: Int?, val clock: String?,
    val homeScore: String?, val awayScore: String?, val scoring: Boolean, val teamId: String?)
data class PublicSportsEvent(val id: String, val league: PublicSportsLeague, val name: String,
    val shortName: String?, val date: String?, val status: PublicSportsStatus,
    val home: PublicSportsTeam, val away: PublicSportsTeam, val venue: String?, val broadcasts: List<String>,
    val stats: List<PublicSportsStat>, val plays: List<PublicSportsPlay>) {
    val key get() = league.id + "/" + id
    fun selection() = JSONObject().put("id", id).put("league", league.id).put("name", name)
        .put("shortName", shortName ?: JSONObject.NULL).put("date", date ?: JSONObject.NULL)
        .put("homeId", home.id).put("awayId", away.id).put("venue", venue ?: JSONObject.NULL)
        .put("broadcasts", JSONArray(broadcasts))
    fun sameGame(other: PublicSportsEvent) = id == other.id && league == other.league &&
        home.id == other.home.id && away.id == other.away.id
    fun startLabel(): String = date?.let {
        runCatching { OffsetDateTime.parse(it).atZoneSameInstant(ZoneId.systemDefault())
            .format(DateTimeFormatter.ofPattern("EEE, MMM d · h:mm a", Locale.getDefault())) }.getOrNull()
    } ?: "Start time not reported"
    fun follows(keys: Set<String>) = home.followKey(league) in keys || away.followKey(league) in keys
    companion object {
        fun parse(value: JSONObject, league: PublicSportsLeague): PublicSportsEvent {
            require(value.getString("league") == league.id)
            val id = requireNotNull(sportsText(value, "id", 20)); require(publicSportsId(id))
            val home = PublicSportsTeam.parse(value.getJSONObject("home"))
            val away = PublicSportsTeam.parse(value.getJSONObject("away")); require(home.id != away.id)
            val status = value.getJSONObject("status")
            val stats = sportsRows(value, "stats", 50).map {
                PublicSportsStat(requireNotNull(sportsText(it, "name", 256)), requireNotNull(sportsText(it, "label", 512)),
                    sportsText(it, "home", 512, true), sportsText(it, "away", 512, true))
            }
            require(stats.map { it.name }.distinct().size == stats.size)
            val plays = sportsRows(value, "plays", 1000).map {
                val playId = requireNotNull(sportsText(it, "id", 20)); require(publicSportsId(playId))
                val team = sportsText(it, "teamId", 20, true)?.also { teamId -> require(publicSportsId(teamId)) }
                PublicSportsPlay(playId, requireNotNull(sportsText(it, "text", 8192)), sportsInt(it, "period"),
                    sportsText(it, "clock", 64, true), sportsText(it, "homeScore", 64, true),
                    sportsText(it, "awayScore", 64, true), it.getBoolean("scoring"), team)
            }
            require(plays.map { it.id }.distinct().size == plays.size)
            return PublicSportsEvent(id, league, requireNotNull(sportsText(value, "name", 1024)),
                sportsText(value, "shortName", 256, true), sportsTime(value, "date"),
                PublicSportsStatus(sportsText(status, "state", 64, true), sportsText(status, "detail", 1024, true),
                    sportsInt(status, "period"), sportsText(status, "clock", 64, true)),
                home, away, sportsText(value, "venue", 512, true), sportsStrings(value, "broadcasts", 32, 256), stats, plays)
        }
    }
}

data class PublicSportsCoverage(val broadcaster: String, val medium: String, val note: String, val sourceUrl: String)
data class PublicSportsDetail(val rows: List<Pair<String, String>>, val offers: List<PublicSportsCoverage>,
    val coverageObservedAt: String?) {
    companion object {
        fun parse(value: JSONObject, event: PublicSportsEvent): PublicSportsDetail {
            val rows = mutableListOf<Pair<String, String>>()
            val sport = when (event.league) {
                PublicSportsLeague.NFL -> "football"
                PublicSportsLeague.NHL -> "hockey"
                PublicSportsLeague.NBA, PublicSportsLeague.WNBA -> "basketball"
                PublicSportsLeague.MLB -> "baseball"
                PublicSportsLeague.EPL, PublicSportsLeague.MLS -> "soccer"
            }
            fun team(id: String): String = when (id) {
                event.home.id -> event.home.name
                event.away.id -> event.away.name
                else -> error("The sports provider returned a different team.")
            }
            fun count(data: JSONObject, key: String, range: IntRange): Int? =
                sportsInt(data, key)?.also { require(it in range) }
            fun base(data: JSONObject, key: String): Boolean? {
                if (!data.has(key) || data.isNull(key)) return null
                return (data.get(key) as? Boolean) ?: error("The provider returned an invalid base state.")
            }
            val eventPhase = event.status.state?.takeIf { it in setOf("pre", "in", "post") } ?: "unknown"
            value.optJSONObject("progression")?.let { progression ->
                progression.optJSONArray("periods")?.let { periods ->
                    require(periods.length() <= 50)
                    for (i in 0 until periods.length()) {
                        val period = periods.getJSONObject(i)
                        rows += "Period ${i + 1}" to
                            "${event.away.name}: ${sportsText(period, "away", 64, true) ?: "Not reported"} · " +
                            "${event.home.name}: ${sportsText(period, "home", 64, true) ?: "Not reported"}"
                    }
                }
                progression.optJSONObject("football")?.let { position ->
                    require(sport == "football" && eventPhase == "in")
                    rows += "Possession" to team(requireNotNull(sportsText(position, "possessionTeamId", 20)))
                    rows += "Down and distance" to requireNotNull(sportsText(position, "downAndDistance", 256))
                    count(position, "yardsToEndzone", 0..100)?.let { rows += "Ball" to "$it yards to the end zone" }
                    position.optJSONObject("firstDown")?.let { first ->
                        val gain = requireNotNull(count(first, "yardsToGain", 0..100))
                        val line = requireNotNull(count(first, "yardsToEndzone", 0..100))
                        rows += "First-down line" to "$gain yards to gain · $line yards to the end zone"
                    }
                }
                progression.optJSONObject("state")?.let { state ->
                    require(state.getString("sport") == sport)
                    val phase = state.getString("phase"); require(phase == eventPhase) {
                        "The reported game phase differs from the selected event."
                    }
                    rows += "Game state" to when (phase) {
                        "pre" -> "Before the game"; "in" -> "In progress"; "post" -> "Completed"
                        else -> "Not reported"
                    }
                    sportsText(state, "possessionTeamId", 20, true)?.let { id ->
                        require(phase == "in") { "Possession is not current outside a live game." }
                        val name = team(id)
                        if (rows.none { it.first == "Possession" }) rows += "Possession" to name
                    }
                    val latest = state.optJSONObject("latestPlay")?.let { play ->
                        val playId = requireNotNull(sportsText(play, "id", 20)); require(publicSportsId(playId))
                        val participant = sportsText(play, "teamId", 20, true)?.also { team(it) }
                        val normalized = PublicSportsPlay(playId, requireNotNull(sportsText(play, "text", 2048)),
                            count(play, "period", 0..50), sportsText(play, "clock", 64, true),
                            sportsText(play, "homeScore", 64, true), sportsText(play, "awayScore", 64, true),
                            requireNotNull(play.opt("scoring") as? Boolean), participant)
                        require(normalized == event.plays.lastOrNull()) {
                            "The reported latest play differs from this event."
                        }
                        rows += "Latest reported play" to normalized.text
                        normalized
                    }
                    if (state.has("metrics")) sportsRows(state, "metrics", 6).forEach { metric ->
                        val label = requireNotNull(sportsText(metric, "label", 512))
                        val away = sportsText(metric, "away", 512, true)
                        val home = sportsText(metric, "home", 512, true)
                        if (away != null || home != null) rows += label to
                            "${event.away.name}: ${away ?: "Not reported"} · ${event.home.name}: ${home ?: "Not reported"}"
                    }
                    state.optJSONObject("baseball")?.let { baseball ->
                        require(sport == "baseball")
                        val playId = requireNotNull(sportsText(baseball, "playId", 20))
                        require(publicSportsId(playId) && latest != null && playId == latest.id) {
                            "The baseball counts belong to a different play."
                        }
                        val inning = count(baseball, "inning", 1..50)
                        val half = sportsText(baseball, "half", 16, true)?.also { require(it in setOf("top", "bottom")) }
                        if (inning != null || half != null) rows += "Inning" to
                            listOfNotNull(half?.replaceFirstChar { it.uppercaseChar() }, inning?.toString()).joinToString(" ")
                        for ((key, label, bound) in listOf(Triple("balls", "Balls", 4), Triple("strikes", "Strikes", 3), Triple("outs", "Outs", 3)))
                            count(baseball, key, 0..bound)?.let { rows += label to it.toString() }
                        for ((key, label) in listOf("onFirst" to "First base", "onSecond" to "Second base", "onThird" to "Third base"))
                            base(baseball, key)?.let { rows += label to if (it) "Occupied" else "Empty" }
                    }
                }
            }
            var observedAt: String? = null
            val offers = value.optJSONObject("coverage")?.let { coverage ->
                val selected = coverage.getJSONObject("event")
                require(selected.getString("providerId") == "espn" && selected.getString("league") == event.league.id &&
                    selected.getString("id") == event.id && selected.getString("homeId") == event.home.id &&
                    selected.getString("awayId") == event.away.id) { "The coverage belongs to a different game." }
                val providerPath = when (event.league) {
                    PublicSportsLeague.NHL -> "hockey/nhl"; PublicSportsLeague.NFL -> "football/nfl"
                    PublicSportsLeague.NBA -> "basketball/nba"; PublicSportsLeague.MLB -> "baseball/mlb"
                    PublicSportsLeague.WNBA -> "basketball/wnba"; PublicSportsLeague.EPL -> "soccer/eng.1"
                    PublicSportsLeague.MLS -> "soccer/usa.1"
                }
                require(coverage.getString("sourceUrl") ==
                    "https://site.api.espn.com/apis/site/v2/sports/$providerPath/summary?event=${event.id}")
                observedAt = requireNotNull(sportsTime(coverage, "observedAt", false))
                val link = if (sport == "soccer") "https://www.espn.com/soccer/match/_/gameId/${event.id}"
                    else "https://www.espn.com/${event.league.id}/game/_/gameId/${event.id}"
                sportsRows(coverage, "offers", 32).map { offer ->
                    require(offer.getString("territory") == "unverified" && offer.getString("carriage") == "providerListing" &&
                        offer.getString("entitlement") == "unknown" && offer.getString("playback") == "sourceOnly" &&
                        offer.getString("sourceUrl") == link) { "The coverage is not a verified provider listing." }
                    val medium = offer.getString("medium")
                    require(medium in setOf("television", "radio", "online", "unknown"))
                    val notes = listOfNotNull(sportsText(offer, "market", 256, true),
                        sportsText(offer, "reportedCountry", 128, true)?.let { "Reported region: $it" },
                        sportsText(offer, "language", 128, true))
                    PublicSportsCoverage(requireNotNull(sportsText(offer, "broadcaster", 256)), medium,
                        (notes + "Access and territory unverified").joinToString(" · "), link)
                }
            }.orEmpty()
            return PublicSportsDetail(rows, offers, observedAt)
        }
    }
}

data class PublicSportsStanding(val team: PublicSportsTeam, val rank: Int?, val stats: Map<String, String>)
data class PublicSportsGroup(val id: String, val name: String, val entries: List<PublicSportsStanding>)
data class PublicSportsFeed<T>(val league: PublicSportsLeague, val fetchedAt: String, val stale: Boolean, val data: T,
    val detail: PublicSportsDetail? = null) {
    companion object {
        private fun <T> parse(value: JSONObject, league: PublicSportsLeague, data: () -> T): PublicSportsFeed<T> {
            require(value.getInt("schema") == 1 && value.getString("provider") == "ESPN" &&
                value.getString("league") == league.id)
            require(listOf("server", "token", "headers", "account").none(value::has))
            return PublicSportsFeed(league, requireNotNull(sportsTime(value, "fetchedAt", false)),
                value.getBoolean("stale"), data())
        }
        fun scoreboard(value: JSONObject, league: PublicSportsLeague) = parse(value, league) {
            sportsRows(value, "events", 100).map { PublicSportsEvent.parse(it, league) }.also { rows ->
                require(rows.map { it.id }.distinct().size == rows.size)
            }
        }
        fun event(value: JSONObject, expected: PublicSportsEvent): PublicSportsFeed<PublicSportsEvent> {
            val feed = parse(value, expected.league) {
                PublicSportsEvent.parse(value.getJSONObject("event"), expected.league).also { require(it.sameGame(expected)) {
                    "The sports provider returned a different game."
                } }
            }
            return feed.copy(detail = PublicSportsDetail.parse(value, feed.data))
        }
        fun teams(value: JSONObject, league: PublicSportsLeague) = parse(value, league) {
            sportsRows(value, "teams", 100).map(PublicSportsTeam::parse).also { rows ->
                require(rows.isNotEmpty() && rows.map { it.id }.distinct().size == rows.size)
            }
        }
        fun standings(value: JSONObject, league: PublicSportsLeague) = parse(value, league) {
            sportsRows(value, "groups", 20).map { group ->
                val entries = sportsRows(group, "entries", 100).map { entry ->
                    val raw = entry.getJSONObject("stats"); require(raw.length() <= 60)
                    val stats = raw.keys().asSequence().associateWith { key ->
                        require(key.isNotBlank() && key.length <= 256 && key.none(Char::isISOControl))
                        requireNotNull(sportsText(raw, key, 512))
                    }
                    PublicSportsStanding(PublicSportsTeam.parse(entry.getJSONObject("team")),
                        sportsInt(entry, "rank"), stats)
                }
                require(entries.map { it.team.id }.distinct().size == entries.size)
                PublicSportsGroup(requireNotNull(sportsText(group, "id", 128)),
                    requireNotNull(sportsText(group, "name", 512)), entries)
            }.also { groups -> require(groups.map { it.id }.distinct().size == groups.size) }
        }
    }
}

internal fun publicSportsRequestFields(operation: String, fields: JSONObject): JSONObject {
    if (operation in publicSportsDiscoveryOperations) return publicSportsDiscoveryFields(operation, fields)
    val allowed = when (operation) {
        "publicSportsScoreboard" -> setOf("league", "date")
        "publicSportsTeams", "publicSportsStandings" -> setOf("league")
        "publicSportsEvent" -> setOf("league", "event")
        else -> error("Unsupported public sports operation")
    }
    require(fields.keys().asSequence().toSet() == allowed)
    require(PublicSportsLeague.from(fields.getString("league")) != null)
    if (operation == "publicSportsScoreboard") require(publicSportsDate(fields.getString("date")))
    if (operation == "publicSportsEvent") {
        val selected = fields.getJSONObject("event")
        require(selected.keys().asSequence().toSet() == setOf("id", "league", "name", "shortName", "date", "homeId", "awayId", "venue", "broadcasts"))
        require(selected.getString("league") == fields.getString("league"))
        listOf("id", "homeId", "awayId").forEach { require(publicSportsId(selected.getString(it))) }
        require(selected.getString("homeId") != selected.getString("awayId"))
        sportsText(selected, "name", 1024); sportsText(selected, "shortName", 256, true)
        sportsTime(selected, "date"); sportsText(selected, "venue", 512, true)
        sportsStrings(selected, "broadcasts", 32, 256)
    }
    require(fields.toString().toByteArray(Charsets.UTF_8).size <= 16 * 1024)
    return JSONObject(fields.toString())
}
internal suspend fun CoreClient.publicSportsScoreboard(league: PublicSportsLeague, date: String,
    current: () -> Boolean = { true }) = PublicSportsFeed.scoreboard(publicSportsCall("publicSportsScoreboard",
    JSONObject().put("league", league.id).put("date", date), current), league)
internal suspend fun CoreClient.publicSportsTeams(league: PublicSportsLeague, current: () -> Boolean = { true }) =
    PublicSportsFeed.teams(publicSportsCall("publicSportsTeams", JSONObject().put("league", league.id), current), league)
internal suspend fun CoreClient.publicSportsStandings(league: PublicSportsLeague, current: () -> Boolean = { true }) =
    PublicSportsFeed.standings(publicSportsCall("publicSportsStandings", JSONObject().put("league", league.id), current), league)
internal suspend fun CoreClient.publicSportsEvent(event: PublicSportsEvent, current: () -> Boolean = { true }) =
    PublicSportsFeed.event(publicSportsCall("publicSportsEvent",
        JSONObject().put("league", event.league.id).put("event", event.selection()), current), event)

internal fun validPublicSportsFollowKey(key: String): Boolean {
    val pieces = key.split('/')
    return pieces.size == 4 && pieces[0] == "ESPN" && PublicSportsLeague.from(pieces[1]) != null &&
        pieces[2] == "team" && publicSportsId(pieces[3])
}
object PublicSportsFollowing {
    private const val STORE = "bluefin.public-sports"
    val problem get() = PublicSportsDiscoveryFollowing.problem
    fun store(context: Context): SharedPreferences = context.getSharedPreferences(STORE, Context.MODE_PRIVATE)
    fun read(context: Context): Set<String> = PublicSportsDiscoveryFollowing.read(context)
        .mapNotNull(DiscoveryFollowTarget::legacyKey).toSet()
    fun set(context: Context, team: PublicSportsTeam, league: PublicSportsLeague, enabled: Boolean) {
        val key = team.followKey(league); require(validPublicSportsFollowKey(key))
        PublicSportsDiscoveryFollowing.set(context, requireNotNull(DiscoveryFollowTarget.legacy(key)), enabled, team.name)
    }
}
@Composable internal fun rememberPublicSportsFollowing(): Set<String> {
    val targets = rememberSportsDiscoveryFollowing()
    return remember(targets) { targets.mapNotNull(DiscoveryFollowTarget::legacyKey).toSet() }
}
