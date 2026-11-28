import SwiftUI

/// Semantic colors shared by the native library and playback views.
enum BluefinStyle {
    static let background = adaptive(light: 0xA3ACB1, dark: 0x061727, increasedLight: 0xFFFFFF, increasedDark: 0x000000)
    static let secondaryBackground = adaptive(light: 0xCCD0D3, dark: 0x102435, increasedLight: 0xF2F2F7, increasedDark: 0x1C1C1E)
    static let hover = adaptive(light: 0xBDC5C9, dark: 0x182D3D, increasedLight: 0xDDDDDD, increasedDark: 0x333333)
    static let text = adaptive(light: 0x061727, dark: 0xCCD0D3, increasedLight: 0x000000, increasedDark: 0xFFFFFF)
    static let secondaryText = adaptive(light: 0x2B4050, dark: 0xA3ACB1, increasedLight: 0x1C1C1E, increasedDark: 0xEBEBF5)
    static let accent = adaptive(light: 0x333B5A, dark: 0xADB5D1, increasedLight: 0x172247, increasedDark: 0xDCE2FF)
    static let brand = Color(red: 130.0 / 255, green: 137.0 / 255, blue: 165.0 / 255)
    static let controlBorder = adaptive(light: 0x465966, dark: 0x637889, increasedLight: 0x000000, increasedDark: 0xFFFFFF)
    static let decorativeLine = adaptive(light: 0x8A989F, dark: 0x2D4354, increasedLight: 0x465966, increasedDark: 0xA3ACB1)
    static let primaryFill = adaptive(light: 0x061727, dark: 0x8289A5, increasedLight: 0x000000, increasedDark: 0xFFFFFF)
    static let onPrimary = adaptive(light: 0xCCD0D3, dark: 0x061727, increasedLight: 0xFFFFFF, increasedDark: 0x000000)
    static let artworkRadius: CGFloat = 12
    static let contentWidth: CGFloat = 1200

    private static func uiColor(_ hex: UInt32) -> UIColor {
        UIColor(red: CGFloat((hex >> 16) & 255) / 255,
                green: CGFloat((hex >> 8) & 255) / 255,
                blue: CGFloat(hex & 255) / 255, alpha: 1)
    }

    private static func adaptiveUIColor(light: UInt32, dark: UInt32,
                                        increasedLight: UInt32? = nil, increasedDark: UInt32? = nil) -> UIColor {
        UIColor { traits in
            let isDark = traits.userInterfaceStyle == .dark
            let normal = isDark ? dark : light
            let increased = isDark ? increasedDark : increasedLight
            return uiColor(traits.accessibilityContrast == .high ? increased ?? normal : normal)
        }
    }

    private static func adaptive(light: UInt32, dark: UInt32,
                                 increasedLight: UInt32? = nil, increasedDark: UInt32? = nil) -> Color {
        Color(uiColor: adaptiveUIColor(light: light, dark: dark,
                                       increasedLight: increasedLight, increasedDark: increasedDark))
    }

    /// Keep system list containers in the same palette as custom library views.
    @MainActor static func configureChrome() {
        let background = adaptiveUIColor(light: 0xA3ACB1, dark: 0x061727,
                                         increasedLight: 0xFFFFFF, increasedDark: 0x000000)
        UITableView.appearance().backgroundColor = background
        UITableViewCell.appearance().backgroundColor = .clear
        UICollectionView.appearance().backgroundColor = background
    }
}

struct BluefinBackground: View {
    var body: some View { BluefinStyle.background.ignoresSafeArea() }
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
                content.glassEffect(.regular, in: shape)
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
            content.background(.regularMaterial, in: shape)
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
