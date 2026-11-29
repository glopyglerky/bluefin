import SwiftUI

/// Semantic colors shared by the native library and playback views.
enum BluefinStyle {
    static let navy: UInt32 = 0x061727
    static let silver: UInt32 = 0xCCD0D3
    static let lavender: UInt32 = 0x8289A5

    static let deepNavy = Color(uiColor: uiColor(navy))
    static let moonSilver = Color(uiColor: uiColor(silver))
    static let background = adaptive(light: silver, dark: navy)
    static let secondaryBackground = background
    static let hover = background
    static let text = adaptive(light: navy, dark: silver)
    static let secondaryText = text
    static let accent = adaptive(light: navy, dark: lavender)
    static let brand = adaptive(light: lavender, dark: lavender)
    static let controlBorder = adaptive(light: navy, dark: silver)
    static let decorativeLine = adaptive(light: lavender, dark: lavender)
    static let primaryFill = adaptive(light: navy, dark: lavender)
    static let onPrimary = adaptive(light: silver, dark: navy)
    static let artworkRadius: CGFloat = 12
    static let contentWidth: CGFloat = 1200

    private static func uiColor(_ hex: UInt32) -> UIColor {
        UIColor(red: CGFloat((hex >> 16) & 255) / 255,
                green: CGFloat((hex >> 8) & 255) / 255,
                blue: CGFloat(hex & 255) / 255, alpha: 1)
    }

    private static func adaptiveUIColor(light: UInt32, dark: UInt32) -> UIColor {
        UIColor { traits in
            uiColor(traits.userInterfaceStyle == .dark ? dark : light)
        }
    }

    private static func adaptive(light: UInt32, dark: UInt32) -> Color {
        Color(uiColor: adaptiveUIColor(light: light, dark: dark))
    }

    @MainActor static func configureChrome() {
        let background = adaptiveUIColor(light: silver, dark: navy)
        let foreground = adaptiveUIColor(light: navy, dark: silver)
        UITableView.appearance().backgroundColor = background
        UITableViewCell.appearance().backgroundColor = background
        UICollectionView.appearance().backgroundColor = background
        #if os(iOS)
        UINavigationBar.appearance().titleTextAttributes = [.foregroundColor: foreground]
        UINavigationBar.appearance().largeTitleTextAttributes = [.foregroundColor: foreground]
        #endif
    }

}

struct BluefinBackground: View {
    var body: some View { BluefinStyle.background.ignoresSafeArea() }
}

extension View {
    @ViewBuilder func bluefinScreenSurface() -> some View {
        if #available(iOS 16.0, tvOS 16.0, macCatalyst 16.0, *) {
            scrollContentBackground(.hidden).background(BluefinBackground())
        } else {
            background(BluefinBackground())
        }
    }
}

/// The system material owns Clear/Tinted, contrast, transparency, and motion preferences.
struct BluefinGlassSurface: ViewModifier {
    var enabled = true
    var cornerRadius: CGFloat = 24
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorSchemeContrast) private var contrast

    @ViewBuilder func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        if !enabled { content }
        else {
            #if !os(visionOS)
            if #available(iOS 26.0, tvOS 26.0, macOS 26.0, watchOS 26.0, *) {
                // Native glass adapts to all supported system settings. Reduce Motion
                // must not be interpreted as a request to turn transparency off.
                content.glassEffect(.regular.tint(BluefinStyle.background), in: shape)
            } else {
                fallback(content, shape: shape)
            }
            #else
            fallback(content, shape: shape)
            #endif
        }
    }

    @ViewBuilder private func fallback(_ content: Content, shape: RoundedRectangle) -> some View {
        if reduceTransparency {
            content.background(BluefinStyle.secondaryBackground, in: shape)
                .overlay(shape.strokeBorder(BluefinStyle.controlBorder,
                                            lineWidth: contrast == .increased ? 2 : 0.5))
        } else {
            content.background(BluefinStyle.secondaryBackground, in: shape)
                .overlay(shape.strokeBorder(contrast == .increased ? BluefinStyle.controlBorder : .clear,
                                            lineWidth: 2))
        }
    }
}

/// Allocate the actual bar height before laying out every navigation destination.
/// This also accounts for Dynamic Type and a second row of playback controls.
struct BluefinBottomChromeLayout<Content: View, Chrome: View>: View {
    private let content: Content
    private let chrome: Chrome
    private let spacing: CGFloat

    init(spacing: CGFloat = 12, @ViewBuilder content: () -> Content,
         @ViewBuilder chrome: () -> Chrome) {
        self.spacing = spacing
        self.content = content()
        self.chrome = chrome()
    }

    var body: some View {
        VStack(spacing: spacing) {
            content.frame(maxWidth: .infinity, maxHeight: .infinity).clipped()
            chrome.fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

struct BluefinMark: View {
    var body: some View {
        Canvas { context, size in
            context.translateBy(x: 0, y: size.height)
            context.scaleBy(x: size.width / 1024, y: -size.height / 1024)
            var fin = Path()
            fin.move(to: CGPoint(x: 225, y: 420))
            fin.addCurve(to: CGPoint(x: 620, y: 785),
                         control1: CGPoint(x: 388, y: 490), control2: CGPoint(x: 410, y: 680))
            fin.addCurve(to: CGPoint(x: 790, y: 420),
                         control1: CGPoint(x: 580, y: 625), control2: CGPoint(x: 670, y: 470))
            fin.addCurve(to: CGPoint(x: 225, y: 420),
                         control1: CGPoint(x: 560, y: 470), control2: CGPoint(x: 420, y: 337))
            fin.closeSubpath()
            context.fill(fin, with: .color(BluefinStyle.text))
            var waves = Path()
            for baseline in [300.0, 240.0] {
                waves.move(to: CGPoint(x: 235, y: baseline))
                waves.addCurve(to: CGPoint(x: 790, y: baseline + 12),
                               control1: CGPoint(x: 430, y: baseline - 65),
                               control2: CGPoint(x: 575, y: baseline + 80))
            }
            context.stroke(waves, with: .color(BluefinStyle.brand),
                           style: StrokeStyle(lineWidth: 20, lineCap: .round))
        }
        .aspectRatio(1, contentMode: .fit)
        .accessibilityHidden(true)
    }
}


private struct BluefinCategoryActiveKey: EnvironmentKey { static let defaultValue = true }
extension EnvironmentValues {
    var bluefinCategoryIsActive: Bool {
        get { self[BluefinCategoryActiveKey.self] }
        set { self[BluefinCategoryActiveKey.self] = newValue }
    }
}
