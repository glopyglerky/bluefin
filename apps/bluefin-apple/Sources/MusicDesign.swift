import SwiftUI
#if os(iOS)
import UIKit
#endif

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
    var freeLibrary: FreeLibraryItem? = nil
    var body: some View {
        HStack(spacing: 14) {
            if let trackNumber {
                Text(String(trackNumber)).font(.subheadline.monospacedDigit()).foregroundStyle(.secondary).frame(minWidth: 24)
            } else if let freeLibrary {
                FreeLibraryArtwork(item: freeLibrary).frame(width: 52, height: 52)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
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

struct MusicCollectionFeature<Cover: View, Actions: View>: View {
    let title: String
    let subtitle: String
    @ViewBuilder var cover: (CGFloat) -> Cover
    @ViewBuilder var actions: () -> Actions
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Group {
            if #available(iOS 16.0, tvOS 16.0, *) {
                ViewThatFits(in: .horizontal) {
                    if !typeSize.isAccessibilitySize {
                        HStack(alignment: .center, spacing: 24) {
                            cover(192).accessibilityHidden(true)
                            details.frame(width: 280, alignment: .leading)
                        }.fixedSize(horizontal: true, vertical: false)
                    }
                    stacked
                }
            } else { stacked }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 18)
    }

    private var stacked: some View {
        VStack(alignment: .center, spacing: 18) {
            cover(224).accessibilityHidden(true)
            details
        }.frame(maxWidth: 480)
    }

    private var details: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(title).font(.title2.bold()).accessibilityAddTraits(.isHeader)
            if !subtitle.isEmpty { Text(subtitle).font(.subheadline).foregroundStyle(.secondary) }
            actions().padding(.top, 4)
        }.frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct MusicPlayActions: View {
    var pageOnly: Bool
    var songCount: Int
    var disabled: Bool
    let play: (Bool) -> Void
    @Environment(\.dynamicTypeSize) private var typeSize

    private var songLabel: String { "\(songCount) \(songCount == 1 ? "song" : "songs")" }

    var body: some View {
        Group {
            if typeSize.isAccessibilitySize {
                VStack(spacing: 8) { playButton; shuffleButton }
            } else {
                HStack(spacing: 12) { playButton; shuffleButton }
            }
        }.disabled(disabled)
    }

    @ViewBuilder private var playButton: some View {
        let button = Button { play(false) } label: {
            Label(pageOnly ? "Play \(songLabel)" : "Play", systemImage: "play.fill")
                .frame(maxWidth: .infinity, minHeight: 44)
        }
        #if os(visionOS)
        button.buttonStyle(.borderedProminent).tint(BluefinStyle.primaryFill)
        #else
        if #available(iOS 26, tvOS 26, macCatalyst 26, macOS 26, watchOS 26, *) {
            button.buttonStyle(.glassProminent).tint(BluefinStyle.primaryFill)
        } else {
            button.buttonStyle(.borderedProminent).tint(BluefinStyle.primaryFill)
        }
        #endif
    }

    @ViewBuilder private var shuffleButton: some View {
        let button = Button { play(true) } label: {
            Label("Shuffle", systemImage: "shuffle")
                .frame(minHeight: 44)
        }
        Group {
            #if os(visionOS)
            button.buttonStyle(.bordered).tint(BluefinStyle.accent)
            #else
            if #available(iOS 26, tvOS 26, macCatalyst 26, macOS 26, watchOS 26, *) {
                button.buttonStyle(.glass).tint(BluefinStyle.accent)
            } else {
                button.buttonStyle(.bordered).tint(BluefinStyle.accent)
            }
            #endif
        }.accessibilityHint(pageOnly ? "Shuffles the \(songLabel) currently loaded" : "")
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

extension View {
    @ViewBuilder func collapseNowPlayingOnSwipe(perform collapse: @escaping () -> Void) -> some View {
        #if os(iOS)
        background(NowPlayingCollapsePan(collapse: collapse))
        #else
        self
        #endif
    }
}

#if os(iOS)
enum NowPlayingSwipe {
    static func shouldCollapse(_ displacement: CGSize) -> Bool {
        displacement.height >= max(48, 1.5 * abs(displacement.width))
    }
}

private struct NowPlayingCollapsePan: UIViewRepresentable {
    let collapse: () -> Void

    func makeCoordinator() -> Coordinator { Coordinator(collapse: collapse) }

    func makeUIView(context: Context) -> Marker {
        let marker = Marker()
        marker.isUserInteractionEnabled = false
        marker.backgroundColor = .clear
        marker.attach = { [weak coordinator = context.coordinator] marker in
            coordinator?.attach(to: marker)
        }
        return marker
    }

    func updateUIView(_ marker: Marker, context: Context) {
        context.coordinator.collapse = collapse
        context.coordinator.attach(to: marker)
    }

    static func dismantleUIView(_ marker: Marker, coordinator: Coordinator) {
        marker.attach = nil
        coordinator.detach()
    }

    final class Marker: UIView {
        var attach: ((Marker) -> Void)?

        override func didMoveToWindow() {
            super.didMoveToWindow()
            attach?(self)
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            attach?(self)
        }
    }

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        var collapse: () -> Void
        private weak var marker: Marker?
        private let pan = UIPanGestureRecognizer()
        private var collapsed = false

        init(collapse: @escaping () -> Void) {
            self.collapse = collapse
            super.init()
            pan.maximumNumberOfTouches = 1
            pan.cancelsTouchesInView = false
            pan.delegate = self
            pan.addTarget(self, action: #selector(dragged))
        }

        func attach(to marker: Marker) {
            self.marker = marker
            guard marker.window != nil else { detach(); return }
            var responder: UIResponder? = marker
            while let current = responder {
                if let controller = current as? UIViewController {
                    // An ancestor recognizer sees artwork, SwiftUI controls and
                    // scroll content throughout this player presentation.
                    if pan.view !== controller.view { controller.view.addGestureRecognizer(pan) }
                    return
                }
                responder = current.next
            }
        }

        func detach() {
            pan.view?.removeGestureRecognizer(pan)
            marker = nil
        }

        @objc private func dragged() {
            if pan.state == .began { collapsed = false }
            guard !collapsed, pan.state == .changed || pan.state == .ended else { return }
            let offset = pan.translation(in: pan.view)
            if NowPlayingSwipe.shouldCollapse(CGSize(width: offset.x, height: offset.y)) {
                collapsed = true
                collapse()
            }
        }

        func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            guard let marker, marker.window != nil else { return false }
            return marker.bounds.contains(touch.location(in: marker))
        }

        func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            guard let pan = recognizer as? UIPanGestureRecognizer else { return false }
            let velocity = pan.velocity(in: pan.view)
            return velocity.y > 1.5 * abs(velocity.x)
        }

        func gestureRecognizer(_ recognizer: UIGestureRecognizer,
                               shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
            true
        }
    }
}

#endif

/// Only a displayed cover may supply atmosphere. No image loading or sampling occurs here.
struct DisplayedMusicArtwork {
    let identity: String
    let image: Image
}

struct DisplayedMusicArtworkKey: PreferenceKey {
    static var defaultValue: DisplayedMusicArtwork? { nil }
    static func reduce(value: inout DisplayedMusicArtwork?, nextValue: () -> DisplayedMusicArtwork?) {
        if let next = nextValue() { value = next }
    }
}

/// Keep the artwork itself in full color while the player uses the Bluefin palette.
struct NowPlayingAtmosphere: View {
    let playing: Bool
    var artwork: Image? = nil
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        ZStack {
            BluefinStyle.background
            if !reduceTransparency {
                TimelineView(.animation(minimumInterval: 1 / 24, paused: reduceMotion || !playing || scenePhase != .active)) { frame in
                    let time = reduceMotion ? 0 : frame.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 96)
                    let turn = time * .pi / 48
                    ZStack {
                        RadialGradient(colors: [BluefinStyle.brand.opacity(0.30), .clear],
                                       center: UnitPoint(x: 0.29 + 0.23 * sin(turn), y: 0.24 + 0.21 * cos(turn)),
                                       startRadius: 0, endRadius: 520)
                        RadialGradient(colors: [BluefinStyle.brand.opacity(0.15), .clear],
                                       center: UnitPoint(x: 0.74 + 0.19 * cos(turn), y: 0.67 + 0.17 * sin(turn)),
                                       startRadius: 10, endRadius: 440)
                        if playing, !reduceMotion, scenePhase == .active, let artwork {
                            GeometryReader { geometry in
                                artwork.resizable().scaledToFill()
                                    .frame(width: 160, height: 160).clipped()
                                    .blur(radius: 24)
                                    .scaleEffect(max(geometry.size.width, geometry.size.height) / 130)
                                    .position(x: geometry.size.width * (0.5 + 0.06 * sin(turn)),
                                              y: geometry.size.height * (0.42 + 0.06 * cos(turn)))
                                    .opacity(0.12)
                            }.clipped()
                            LinearGradient(colors: [.clear, BluefinStyle.background.opacity(0.65)],
                                           startPoint: .top, endPoint: .bottom)
                        }
                    }
                }
            }
        }.ignoresSafeArea().accessibilityHidden(true).allowsHitTesting(false)
    }
}
