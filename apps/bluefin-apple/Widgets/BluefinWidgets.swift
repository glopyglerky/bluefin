import SwiftUI
import WidgetKit
import ActivityKit
import UIKit

private struct QuickAccessEntry: TimelineEntry {
    let date: Date
    let status: WidgetSnapshot.Status
}

private struct QuickAccessProvider: TimelineProvider {
    func placeholder(in context: Context) -> QuickAccessEntry { .init(date: Date(), status: .unavailable) }
    func getSnapshot(in context: Context, completion: @escaping (QuickAccessEntry) -> Void) {
        completion(entry(at: Date()))
    }
    func getTimeline(in context: Context, completion: @escaping (Timeline<QuickAccessEntry>) -> Void) {
        let now = Date()
        let group = Bundle.main.object(forInfoDictionaryKey: "BluefinWidgetAppGroup") as? String
        let state = WidgetSnapshotReader.presentation(io: WidgetSnapshotFile(configuredGroup: group), now: now)
        var entries = [QuickAccessEntry(date: now, status: state.status)]
        if let expiry = state.expiresAt { entries.append(.init(date: expiry, status: .stale)) }
        completion(Timeline(entries: entries, policy: .after(state.expiresAt ?? now.addingTimeInterval(900))))
    }
    private func entry(at now: Date) -> QuickAccessEntry {
        let group = Bundle.main.object(forInfoDictionaryKey: "BluefinWidgetAppGroup") as? String
        return .init(date: now, status: WidgetSnapshotReader.status(io: WidgetSnapshotFile(configuredGroup: group), now: now))
    }
}

private struct QuickAccessView: View {
    @Environment(\.widgetFamily) private var family
    @Environment(\.colorScheme) private var scheme
    @Environment(\.widgetRenderingMode) private var renderingMode
    let entry: QuickAccessEntry

    private func color(_ light: UInt32, _ dark: UInt32) -> Color {
        let hex = scheme == .dark ? dark : light
        return Color(red: Double((hex >> 16) & 255) / 255,
                     green: Double((hex >> 8) & 255) / 255,
                     blue: Double(hex & 255) / 255)
    }
    private var background: Color { color(0xCCD0D3, 0x061727) }
    private var text: Color { color(0x061727, 0xCCD0D3) }
    private var accent: Color { color(0x061727, 0x8289A5) }
    private var statusText: String {
        switch entry.status {
        case .signedOut: "Sign in on your iPhone"
        case .unavailable: "Open Bluefin on your iPhone"
        case .stale: "Status needs refresh"
        case .current: "Browse in Bluefin"
        }
    }
    var body: some View {
        Group {
            switch family {
            case .accessoryCircular:
                Image(systemName: WidgetRoute.library.symbol).accessibilityLabel("Open Bluefin Library")
            case .accessoryInline:
                Label("Bluefin Library", systemImage: WidgetRoute.library.symbol)
            case .accessoryRectangular:
                VStack(alignment: .leading) {
                    Text("Bluefin Library").font(.headline)
                    Text(statusText).font(.caption).privacySensitive()
                }
            case .systemSmall:
                VStack(alignment: .leading, spacing: 8) {
                    Image(systemName: WidgetRoute.library.symbol).font(.title)
                    Text("Bluefin Library").font(.headline)
                    Text(statusText).font(.caption).privacySensitive()
                }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            default:
                VStack(alignment: .leading, spacing: 12) {
                    Text("Bluefin").font(.headline)
                    Text(statusText).font(.caption).foregroundStyle(.secondary).privacySensitive()
                    if family == .systemLarge {
                        ForEach(WidgetRoute.allCases, id: \.rawValue) { route in routeLink(route) }
                    } else {
                        HStack { routeLink(.library); routeLink(.music) }
                        HStack { routeLink(.liveTV); routeLink(.search) }
                    }
                }
            }
        }
        .widgetURL(WidgetRoute.library.url)
        .foregroundStyle(renderingMode == .fullColor ? text : Color.primary)
        .tint(accent)
        .containerBackground(renderingMode == .fullColor ? background : Color.clear, for: .widget)
    }
    private func routeLink(_ route: WidgetRoute) -> some View {
        Link(destination: route.url) {
            Label(route.title, systemImage: route.symbol).font(.subheadline)
                .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 4)
        }.accessibilityLabel("Open Bluefin " + route.title)
    }
}

@main struct BluefinWidgetBundle: WidgetBundle {
    var body: some Widget {
        BluefinQuickAccessWidget()
        BluefinNowPlayingWidget()
        BluefinLiveScoreWidget()
    }
}

struct BluefinQuickAccessWidget: Widget {
    var body: some WidgetConfiguration {
        let configuration = StaticConfiguration(kind: "BluefinQuickAccess", provider: QuickAccessProvider()) { entry in
            QuickAccessView(entry: entry)
        }
        .configurationDisplayName("Bluefin quick access")
        .description("Open Library, Music, Live TV or Search on your iPhone. Personal media stays in Bluefin.")
        .supportedFamilies([.systemSmall, .systemMedium, .systemLarge, .accessoryCircular, .accessoryRectangular, .accessoryInline])
        if #available(iOS 26.0, *) {
            // Navigation requires the native iPhone scene.
            return configuration.disfavoredLocations([.carPlay], for: [.systemSmall])
        }
        return configuration
    }
}

private struct BluefinNowPlayingWidget: Widget {
    private let navy = Color(red: 6 / 255.0, green: 23 / 255.0, blue: 39 / 255.0)
    private let silver = Color(red: 204 / 255.0, green: 208 / 255.0, blue: 211 / 255.0)
    private let accent = Color(red: 130 / 255.0, green: 137 / 255.0, blue: 165 / 255.0)

    var body: some WidgetConfiguration {
        ActivityConfiguration(for: BluefinPlaybackActivity.self) { context in
            panel(context.state, stale: context.isStale, artworkSize: 42)
            .padding(16)
            .foregroundStyle(silver)
            .activityBackgroundTint(navy)
            .widgetURL(route(context.state))
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.bottom) {
                    panel(context.state, stale: context.isStale, artworkSize: 32)
                    .foregroundStyle(silver)
                    .padding(.horizontal, 12)
                }
            } compactLeading: {
                if let score = context.state.liveScore {
                    HStack(spacing: 3) {
                        if context.state.controls != nil, context.state.artwork != nil {
                            artwork(context.state, stale: false, size: 13)
                        }
                        compactScore(team: score.away, score: score.awayScore)
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityHint(context.isStale && !score.final ? "Last available score" : score.status)
                } else {
                    artwork(context.state, stale: context.isStale, size: 18)
                }
            } compactTrailing: {
                if let score = context.state.liveScore {
                    compactScore(team: score.home, score: score.homeScore)
                        .accessibilityHint(context.isStale && !score.final ? "Last available score" : score.status)
                } else {
                    Image(systemName: symbol(context.state, stale: context.isStale))
                        .foregroundStyle(silver)
                        .accessibilityLabel(context.state.isPlaying && !context.isStale ? "Playing" : "Bluefin Music")
                }
            } minimal: {
                if let score = context.state.liveScore {
                    Text("\(score.awayScore)–\(score.homeScore)")
                        .font(.caption2.monospacedDigit().bold()).foregroundStyle(silver)
                        .lineLimit(1).minimumScaleFactor(0.6)
                        .accessibilityLabel("\(score.away) \(score.awayScore), \(score.home) \(score.homeScore)")
                } else {
                    artwork(context.state, stale: context.isStale, size: 18)
                }
            }
            .widgetURL(route(context.state))
            .keylineTint(accent)
        }
    }

    private func route(_ state: BluefinPlaybackActivity.ContentState) -> URL {
        state.liveScore == nil ? BluefinPlaybackActivity.playerURL : BluefinPlaybackActivity.scoreURL
    }

    private func compactScore(team: String, score: String) -> some View {
        Text("\(team) \(score)").font(.caption2.monospacedDigit().bold())
            .foregroundStyle(silver).lineLimit(1).minimumScaleFactor(0.65)
    }

    private func panel(_ state: BluefinPlaybackActivity.ContentState, stale: Bool, artworkSize: CGFloat) -> some View {
        let musicStale = stale && state.liveScore == nil
        return VStack(spacing: 5) {
            if let score = state.liveScore {
                HStack(spacing: 8) {
                    compactScore(team: score.away, score: score.awayScore)
                    Spacer(minLength: 0)
                    Text(stale && !score.final ? "Last update" : score.status)
                        .foregroundStyle(accent).font(.caption2.weight(.semibold))
                        .lineLimit(1).minimumScaleFactor(0.7)
                    Spacer(minLength: 0)
                    compactScore(team: score.home, score: score.homeScore)
                }
                .accessibilityElement(children: .combine)
                if !stale, let position = score.footballPosition, (0...100).contains(position) {
                    BluefinScorePosition(position: position)
                }
                if !stale, let state = score.gameState {
                    BluefinActivityStateView(state: state)
                }
            }
            if state.controls != nil {
                HStack(spacing: 10) {
                    Link(destination: BluefinPlaybackActivity.playerURL) {
                        HStack(spacing: 8) {
                            artwork(state, stale: musicStale, size: artworkSize)
                            track(state, stale: musicStale)
                        }
                    }.accessibilityHint("Opens Now Playing")
                    Spacer(minLength: 0)
                    controls(state, stale: musicStale)
                }
            }
        }
    }

    private func artwork(_ state: BluefinPlaybackActivity.ContentState, stale: Bool, size: CGFloat) -> some View {
        Group {
            if !stale, let bytes = state.artwork, let image = UIImage(data: bytes) {
                Image(uiImage: image).resizable().scaledToFill().privacySensitive()
            } else {
                Image(systemName: "music.note").foregroundStyle(silver)
            }
        }
        .frame(width: size, height: size)
        .clipShape(RoundedRectangle(cornerRadius: size / 6))
        .accessibilityHidden(true)
    }

    @ViewBuilder private func controls(_ state: BluefinPlaybackActivity.ContentState, stale: Bool) -> some View {
        if !stale, let controls = state.controls {
            HStack(spacing: 2) {
                if controls.previous {
                    control(.previous, title: "Previous track", symbol: "backward.end.fill", token: controls.token)
                }
                if state.isPlaying {
                    control(.pause, title: "Pause", symbol: "pause.fill", token: controls.token)
                } else {
                    control(.play, title: "Play", symbol: "play.fill", token: controls.token)
                }
                if controls.next {
                    control(.next, title: "Next track", symbol: "forward.end.fill", token: controls.token)
                }
            }
            .buttonStyle(.plain)
            .foregroundStyle(silver)
        }
    }

    private func control(_ action: BluefinPlaybackAction, title: String, symbol: String, token: UUID) -> some View {
        Button(intent: BluefinPlaybackControlIntent(action, token: token)) {
            Image(systemName: symbol)
                .font(.system(size: 19, weight: .semibold))
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .accessibilityLabel(title)
    }

    private func symbol(_ state: BluefinPlaybackActivity.ContentState, stale: Bool) -> String {
        stale ? "music.note" : state.isPlaying ? "waveform" : "pause.fill"
    }

    private func track(_ state: BluefinPlaybackActivity.ContentState, stale: Bool) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(stale || state.title.isEmpty ? "Bluefin Music" : state.title)
                .font(.headline).lineLimit(1).privacySensitive()
            if !stale && !state.artist.isEmpty {
                Text(state.artist).font(.subheadline).lineLimit(1)
                    .foregroundStyle(.secondary).privacySensitive()
            }
        }
    }
}

private struct BluefinLiveScoreWidget: Widget {
    private let navy = Color(red: 6 / 255.0, green: 23 / 255.0, blue: 39 / 255.0)
    private let silver = Color(red: 204 / 255.0, green: 208 / 255.0, blue: 211 / 255.0)
    private let accent = Color(red: 130 / 255.0, green: 137 / 255.0, blue: 165 / 255.0)

    var body: some WidgetConfiguration {
        ActivityConfiguration(for: BluefinScoreActivity.self) { context in
            score(context.state, stale: context.isStale)
                .padding(16)
                .foregroundStyle(silver)
                .activityBackgroundTint(navy)
                .activitySystemActionForegroundColor(silver)
                .widgetURL(BluefinPlaybackActivity.scoreURL)
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.bottom) {
                    score(context.state, stale: context.isStale).foregroundStyle(silver)
                        .padding(.horizontal, 12)
                }
            } compactLeading: {
                if let contest = context.state.contest {
                    if let first = contest.rows.first { side(first.name, value: first.score ?? "") }
                    else { Image(systemName: "sportscourt").foregroundStyle(silver) }
                } else if let away = context.state.away {
                    side(away, value: context.state.awayScore ?? "")
                        .accessibilityHint(context.isStale && !context.state.final ? "Last available score" : context.state.status)
                }
            } compactTrailing: {
                if let contest = context.state.contest {
                    if contest.kind != "leaderboard", contest.rows.count == 2 {
                        side(contest.rows[1].name, value: contest.rows[1].score ?? "")
                    } else {
                        Text(compactStatus(context.state, stale: context.isStale))
                            .font(.caption2.monospacedDigit().bold()).foregroundStyle(silver).lineLimit(1)
                    }
                } else if let home = context.state.home {
                    side(home, value: context.state.homeScore ?? "")
                        .accessibilityHint(context.isStale && !context.state.final ? "Last available score" : context.state.status)
                }
            } minimal: {
                if let away = context.state.away, let home = context.state.home,
                   let left = context.state.awayScore, let right = context.state.homeScore {
                    Text("\(left)–\(right)")
                        .font(.caption2.monospacedDigit().bold()).foregroundStyle(silver)
                        .lineLimit(1).minimumScaleFactor(0.6)
                        .accessibilityLabel("\(away) \(left), \(home) \(right)")
                } else if let value = context.state.contest?.rows.first?.score {
                    Text(value).font(.caption2.monospacedDigit().bold()).foregroundStyle(silver).lineLimit(1)
                        .accessibilityLabel(context.state.contest?.title ?? context.state.status)
                } else {
                    Image(systemName: "sportscourt").foregroundStyle(silver)
                        .accessibilityLabel(context.state.contest?.title ?? context.state.status)
                }
            }
            .widgetURL(BluefinPlaybackActivity.scoreURL)
            .keylineTint(accent)
        }
    }

    private func side(_ name: String, value: String) -> some View {
        HStack(spacing: 3) {
            Text(name).font(.caption2.bold())
            Text(value).font(.caption.monospacedDigit().bold()).contentTransition(.numericText())
        }.foregroundStyle(silver).lineLimit(1).minimumScaleFactor(0.75)
            .accessibilityElement(children: .combine)
    }

    private func compactStatus(_ state: BluefinScoreActivity.ContentState, stale: Bool) -> String {
        if state.final { return "Final" }
        if stale { return "Stale" }
        return state.contest?.clock ?? "Live"
    }

    private func score(_ state: BluefinScoreActivity.ContentState, stale: Bool) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            if let contest = state.contest {
                Text(contest.title).font(.headline).lineLimit(1)
                if contest.kind == "leaderboard" {
                    ForEach(contest.rows.prefix(4)) { row in
                        side(row.name, value: row.score ?? "")
                    }
                } else {
                    HStack {
                        ForEach(contest.rows.prefix(2)) { row in
                            side(row.name, value: row.score ?? "")
                            if row.id != contest.rows.last?.id { Spacer() }
                        }
                    }
                }
                if !stale, let bases = contest.bases {
                    BluefinActivityStateView(state: .init(sport: "baseball", period: contest.period,
                        clock: nil, possession: nil, latestPlay: nil, baseball: bases))
                }
                if !stale, let play = contest.downAndDistance {
                    Text(play).font(.caption2).foregroundStyle(silver).lineLimit(1)
                }
            } else if let away = state.away, let home = state.home {
                HStack {
                    side(away, value: state.awayScore ?? "")
                    Spacer()
                    side(home, value: state.homeScore ?? "")
                }
            }
            Text(stale && !state.final ? "Last available result" : state.status)
                .font(.caption).foregroundStyle(silver)
            if !stale, let position = state.footballPosition, (0...100).contains(position) {
                BluefinScorePosition(position: position)
            }
            if !stale, let game = state.gameState {
                BluefinActivityStateView(state: game)
            }
        }
    }

}

private struct BluefinActivityStateView: View {
    let state: BluefinActivityGameState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let current = state.sanitized
        VStack(alignment: .leading, spacing: 4) {
            if !current.sport.isEmpty {
                if let bases = current.baseball {
                    HStack(spacing: 8) {
                        if bases.onFirst != nil || bases.onSecond != nil || bases.onThird != nil {
                            HStack(spacing: 5) {
                                base(bases.onFirst, name: "First")
                                base(bases.onSecond, name: "Second")
                                base(bases.onThird, name: "Third")
                            }
                        }
                        if !bases.label.isEmpty {
                            Text(bases.label).font(.caption2.monospacedDigit()).lineLimit(2)
                        }
                    }
                } else if let team = current.possession {
                    Text("Possession: \(team)").font(.caption2.weight(.semibold))
                }
                if let play = current.latestPlay {
                    Text(play).font(.caption2).lineLimit(2)
                        .id(play).transition(reduceMotion ? .identity : .opacity)
                }
            }
        }
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.25), value: current)
        .accessibilityElement(children: .combine)
    }

    private func base(_ occupied: Bool?, name: String) -> some View {
        RoundedRectangle(cornerRadius: 1)
            .fill(occupied == true ? Color(red: 130 / 255.0, green: 137 / 255.0, blue: 165 / 255.0) : .clear)
            .overlay { RoundedRectangle(cornerRadius: 1).stroke(.foreground.opacity(occupied == nil ? 0.3 : 0.8)) }
            .frame(width: 8, height: 8).rotationEffect(.degrees(45))
            .accessibilityLabel("\(name) base")
            .accessibilityValue(occupied.map { $0 ? "Occupied" : "Empty" } ?? "Not reported")
    }
}

private struct BluefinScorePosition: View {
    let position: Int
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        GeometryReader { geometry in
            let markerTravel = max(0, geometry.size.width - 10)
            ZStack(alignment: .leading) {
                Capsule().strokeBorder(Color(red: 130 / 255.0, green: 137 / 255.0, blue: 165 / 255.0))
                HStack {
                    ForEach(0..<9) { _ in
                        Spacer(minLength: 0)
                        Rectangle().fill(.foreground.opacity(0.45)).frame(width: 1, height: 6)
                    }
                    Spacer(minLength: 0)
                }
                Circle().fill(Color(red: 130 / 255.0, green: 137 / 255.0, blue: 165 / 255.0))
                    .frame(width: 10, height: 10)
                    .offset(x: markerTravel * CGFloat(position) / 100)
                    .animation(reduceMotion ? nil : .easeInOut(duration: 0.35), value: position)
            }
        }
        .frame(height: 10)
        .accessibilityLabel("Ball position on the field")
        .accessibilityValue("\(position) yards from the left end zone")
    }
}
