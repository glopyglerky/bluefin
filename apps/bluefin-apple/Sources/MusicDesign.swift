import SwiftUI

/// iOS content labels keep native text colors instead of inheriting link tint.
struct MusicContentLinkStyle: ViewModifier {
    @ViewBuilder func body(content: Content) -> some View {
        #if os(iOS)
        content.buttonStyle(.plain)
        #else
        content
        #endif
    }
}

struct MusicCover: View {
    let item: MediaItem
    var radius: CGFloat = BluefinStyle.artworkRadius
    var body: some View {
        Artwork(item: item)
            .aspectRatio(1, contentMode: .fit)
            .clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: radius).strokeBorder(.primary.opacity(0.06)))
    }
}

struct MusicShelfCard: View {
    let item: MediaItem
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            MusicCover(item: item)
            Text(item.title).font(.headline).lineLimit(2)
            if !item.subtitle.isEmpty { Text(item.subtitle).font(.subheadline).foregroundStyle(.secondary).lineLimit(2) }
        }.accessibilityElement(children: .combine)
    }
}

struct MusicEmptyState: View {
    let title: String
    let message: String
    var body: some View {
        VStack(spacing: 14) {
            Image(systemName: "music.note.house").font(.largeTitle).foregroundStyle(.secondary).accessibilityHidden(true)
            Text(title).font(.title2.bold())
            Text(message).foregroundStyle(.secondary).multilineTextAlignment(.center)
        }.frame(maxWidth: .infinity).padding(.vertical, 48).padding(.horizontal)
    }
}

struct MusicRow: View {
    let item: MediaItem
    var trackNumber: Int? = nil
    var body: some View {
        HStack(spacing: 14) {
            if let trackNumber {
                Text(String(trackNumber)).font(.subheadline.monospacedDigit()).foregroundStyle(.secondary).frame(minWidth: 24)
            } else { MusicCover(item: item, radius: 6).frame(width: 52, height: 52) }
            VStack(alignment: .leading, spacing: 4) {
                Text(item.title).font(.body.weight(.medium)).foregroundStyle(.primary).fixedSize(horizontal: false, vertical: true)
                if trackNumber == nil && !item.subtitle.isEmpty { Text(item.subtitle).font(.subheadline).foregroundStyle(.secondary).lineLimit(2) }
            }
            Spacer(minLength: 8)
            if item.UserData?.IsFavorite == true { Image(systemName: "star.fill").font(.caption).foregroundStyle(BluefinStyle.accent).accessibilityLabel("Favorite") }
            if let ticks = item.RunTimeTicks, item.Type == "Audio" {
                Text(musicTime(Double(ticks) / 10_000_000)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
            }
        }.padding(.vertical, 8).frame(minHeight: 44).contentShape(Rectangle()).accessibilityElement(children: .combine)
    }
}

/// Native tvOS button styles preserve Focus; iOS gets a quiet full-width action.
struct MusicPlayActions: View {
    var pageOnly: Bool
    var songCount: Int
    var disabled: Bool
    let play: (Bool) -> Void
    private var songLabel: String { "\(songCount) \(songCount == 1 ? "song" : "songs")" }
    var body: some View {
        HStack(spacing: 14) {
            Button { play(false) } label: { Label(pageOnly ? "Play \(songLabel)" : "Play", systemImage: "play.fill").frame(maxWidth: .infinity, minHeight: 44) }
            Button { play(true) } label: { Label(pageOnly ? "Shuffle \(songLabel)" : "Shuffle", systemImage: "shuffle").frame(maxWidth: .infinity, minHeight: 44) }
        }.buttonStyle(.bordered).tint(BluefinStyle.accent).disabled(disabled)
    }
}

struct MusicSearch: ViewModifier {
    @Binding var text: String
    var enabled: Bool
    var prompt: String
    @ViewBuilder func body(content: Content) -> some View {
        if enabled { content.searchable(text: $text, prompt: Text(prompt)) }
        else { content }
    }
}

struct MusicNavigationTitle: ViewModifier {
    var large: Bool
    @ViewBuilder func body(content: Content) -> some View {
        #if os(iOS)
        content.navigationBarTitleDisplayMode(large ? .large : .inline)
        #else
        content
        #endif
    }
}

/// Shared sizing for library, Apple Music and on-device playback.
struct NowPlayingLayout {
    let viewport: CGSize
    let largeText: Bool

    var wide: Bool {
        !largeText && viewport.width >= 550 && viewport.width > viewport.height
    }

    var coverSize: CGFloat {
        if wide {
            return max(1, min(viewport.width * 0.37, viewport.height - 104, 410))
        }
        return max(1, min(viewport.width - 48, max(158, viewport.height * 0.48), 410))
    }
}

/// The ambient scene stays within Now Playing and uses the cover's palette.
struct NowPlayingAtmosphere: View {
    let colors: [Color]
    let playing: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        ZStack {
            BluefinStyle.background
            if !reduceTransparency && !colors.isEmpty {
                TimelineView(.animation(minimumInterval: 1 / 24, paused: reduceMotion || !playing || scenePhase != .active)) { frame in
                    let time = reduceMotion ? 0 : frame.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 96)
                    let turn = time * .pi / 48
                    ZStack {
                        RadialGradient(colors: [colors[0].opacity(0.39), .clear],
                                       center: UnitPoint(x: 0.29 + 0.23 * sin(turn), y: 0.24 + 0.21 * cos(turn)),
                                       startRadius: 0, endRadius: 520)
                        RadialGradient(colors: [(colors.dropFirst().first ?? colors[0]).opacity(0.28), .clear],
                                       center: UnitPoint(x: 0.74 + 0.19 * cos(turn), y: 0.67 + 0.17 * sin(turn)),
                                       startRadius: 10, endRadius: 440)
                    }
                }
            }
        }.ignoresSafeArea().accessibilityHidden(true).allowsHitTesting(false)
    }
}
