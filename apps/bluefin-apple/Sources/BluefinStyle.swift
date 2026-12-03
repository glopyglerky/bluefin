import SwiftUI

/// Semantic colors shared by the native library and playback views.
enum BluefinStyle {
    static let navy: UInt32 = 0x061727
    static let silver: UInt32 = 0xCCD0D3
    static let periwinkle: UInt32 = 0x8289A5

    static let deepNavy = Color(uiColor: uiColor(navy))
    static let moonSilver = Color(uiColor: uiColor(silver))
    static let background = adaptive(light: silver, dark: navy)
    static let secondaryBackground = background
    static let hover = background
    static let text = adaptive(light: navy, dark: silver)
    static let secondaryText = text.opacity(0.75)
    static let brand = Color(uiColor: uiColor(periwinkle))
    static let accent = brand
    static let controlBorder = text.opacity(0.38)
    static let decorativeLine = brand.opacity(0.40)
    static let primaryFill = accent
    static let onPrimary = deepNavy
    static let artworkRadius: CGFloat = 12
    static let contentWidth: CGFloat = 1200

    static func uiColor(_ hex: UInt32) -> UIColor {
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
        let foreground = adaptiveUIColor(light: navy, dark: silver)
        UIView.appearance(whenContainedInInstancesOf: [UIAlertController.self]).tintColor = foreground
        #if os(tvOS)
        let navigation = UITabBarAppearance()
        let label = uiColor(navy)
        navigation.selectionIndicatorTintColor = uiColor(periwinkle)
        for item in [navigation.stackedLayoutAppearance, navigation.inlineLayoutAppearance,
                     navigation.compactInlineLayoutAppearance] {
            for state in [item.normal, item.selected, item.disabled] {
                state.titleTextAttributes = [.foregroundColor: foreground]
                state.iconColor = foreground
            }
            item.focused.titleTextAttributes = [.foregroundColor: label]
            item.focused.iconColor = label
        }
        UITabBar.appearance().standardAppearance = navigation
        let segmented = UISegmentedControl.appearance()
        segmented.selectedSegmentTintColor = uiColor(periwinkle)
        segmented.setTitleTextAttributes([.foregroundColor: foreground], for: .normal)
        segmented.setTitleTextAttributes([.foregroundColor: label], for: .selected)
        #endif
        #if os(iOS)
        let background = adaptiveUIColor(light: silver, dark: navy)
        let accent = uiColor(periwinkle)
        UITableView.appearance().backgroundColor = background
        UITableViewCell.appearance().backgroundColor = background
        UICollectionView.appearance().backgroundColor = background
        UISwitch.appearance().thumbTintColor = foreground
        UISwitch.appearance().onTintColor = accent
        UITabBar.appearance().unselectedItemTintColor = foreground
        UISlider.appearance().thumbTintColor = accent
        UISlider.appearance().minimumTrackTintColor = accent
        UISlider.appearance().maximumTrackTintColor = foreground.withAlphaComponent(0.22)
        UINavigationBar.appearance().titleTextAttributes = [.foregroundColor: foreground]
        UINavigationBar.appearance().largeTitleTextAttributes = [.foregroundColor: foreground]
        #endif
    }

}

struct BluefinBackground: View {
    var body: some View { BluefinStyle.background.ignoresSafeArea() }
}

struct BluefinForm<Content: View>: View {
    @ViewBuilder let content: () -> Content

    var body: some View {
        Form {
            Group(content: content)
                .listRowBackground(BluefinStyle.secondaryBackground)
        }
        .bluefinScreenSurface()
    }
}

enum BluefinNavigationLayout {
    static func usesSidebar(width: CGFloat, height: CGFloat, television: Bool = false) -> Bool {
        television || (height > 0 && width > height)
    }
}

extension View {
    @ViewBuilder func bluefinScreenSurface() -> some View {
        #if os(tvOS)
        background(BluefinBackground())
        #else
        if #available(iOS 16.0, macCatalyst 16.0, *) {
            scrollContentBackground(.hidden).background(BluefinBackground())
        } else {
            background(BluefinBackground())
        }
        #endif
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

#if os(tvOS)
enum BluefinTVLayout {
    static let contentInset: CGFloat = 36
    static let sectionSpacing: CGFloat = 38
    static let controlSpacing: CGFloat = 20
}

struct BluefinTVBrandHeading: View {
    var body: some View {
        HStack(spacing: 14) {
            BluefinMark().frame(width: 56, height: 56)
            Text("Bluefin")
                .font(.title2.weight(.semibold))
                .accessibilityAddTraits(.isHeader)
                .accessibilityIdentifier("homeHeading")
        }
        .padding(.horizontal, BluefinTVLayout.contentInset)
    }
}

extension View {
    func bluefinTVChoice(selected: Bool) -> some View {
        bluefinActionStyle(primary: selected)
            .accessibilityAddTraits(selected ? .isSelected : [])
    }
}
#endif

extension View {
    @ViewBuilder func bluefinActionStyle(primary: Bool = false) -> some View {
        #if os(tvOS)
        if #available(tvOS 26.0, *) {
            if primary {
                buttonStyle(.glassProminent).tint(BluefinStyle.brand).foregroundStyle(BluefinStyle.onPrimary)
            } else {
                buttonStyle(.glass(.regular.tint(BluefinStyle.background))).foregroundStyle(BluefinStyle.text)
            }
        } else if primary {
            buttonStyle(.borderedProminent).tint(BluefinStyle.brand).foregroundStyle(BluefinStyle.onPrimary)
        } else { buttonStyle(.bordered).tint(BluefinStyle.background).foregroundStyle(BluefinStyle.text) }
        #else
        if primary { buttonStyle(.borderedProminent).tint(BluefinStyle.primaryFill).foregroundStyle(BluefinStyle.onPrimary) }
        else { buttonStyle(.bordered) }
        #endif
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
        BluefinVectorArtwork()
    }
}


private struct BluefinCategoryActiveKey: EnvironmentKey { static let defaultValue = true }
extension EnvironmentValues {
    var bluefinCategoryIsActive: Bool {
        get { self[BluefinCategoryActiveKey.self] }
        set { self[BluefinCategoryActiveKey.self] = newValue }
    }
}
