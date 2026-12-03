#if DEBUG && os(iOS) && targetEnvironment(simulator)
import SwiftUI
import UIKit

/// Only the explicit UI-test launch uses this fixture. Release and device builds
/// retain the normal application entry point and cannot enter this screen.
@available(iOS 17, *)
struct LibraryNavigationUITestFixture: UIViewControllerRepresentable {
    static let launchArgument = "--bluefin-ui-library-navigation"
    static var requested: Bool { ProcessInfo.processInfo.arguments.contains(launchArgument) }

    let store: LibraryStore

    @MainActor static func makeStore() -> LibraryStore {
        let store = LibraryStore(loadSession: { nil })
        store.explore()
        return store
    }

    func makeUIViewController(context: Context) -> LibraryNavigationFixtureController {
        LibraryNavigationFixtureController(store: store)
    }

    func updateUIViewController(_ controller: LibraryNavigationFixtureController, context: Context) {}

    static func dismantleUIViewController(_ controller: LibraryNavigationFixtureController, coordinator: ()) {
        controller.stop()
    }
}

@available(iOS 17, *)
@MainActor final class LibraryNavigationFixtureController: UIViewController {
    private let store: LibraryStore
    private let status = LibraryNavigationFixtureStatus()
    private var host: UIHostingController<AnyView>?
    private var playback: PlaybackController?
    private var failure: String?

    init(store: LibraryStore) {
        self.store = store
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("This fixture requires its explicit test store") }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        status.text = "Navigation UI test"
        status.font = .systemFont(ofSize: 11)
        status.textColor = .white
        status.isAccessibilityElement = true
        status.accessibilityIdentifier = "navigation-fixture-state"
        status.snapshot = { [weak self] in self?.snapshot() }
        status.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(status)

        do {
            guard store.preview, store.session == nil else {
                throw BluefinError.message("The fixture requires an eligible guest lifetime")
            }
            guard let url = MediaItem.previewAudio.previewURL else {
                throw BluefinError.message("The bundled preview audio is unavailable")
            }
            let playback = try PlaybackController(item: .previewAudio, url: url, plan: nil, session: nil)
            self.playback = playback
            store.playback = playback
        } catch {
            failure = error.localizedDescription
        }

        let host = UIHostingController(rootView: AnyView(
            LibraryTabs().environmentObject(store)
                .dynamicTypeSize(.accessibility3).preferredColorScheme(.dark)
        ))
        self.host = host
        host.traitOverrides.preferredContentSizeCategory = UIContentSizeCategory(DynamicTypeSize.accessibility3)
        host.traitOverrides.userInterfaceStyle = .dark
        addChild(host)
        host.view.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(host.view)
        NSLayoutConstraint.activate([
            status.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            status.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 8),
            status.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -8),
            status.heightAnchor.constraint(equalToConstant: 24),
            host.view.topAnchor.constraint(equalTo: status.bottomAnchor),
            host.view.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            host.view.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            host.view.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])
        host.didMove(toParent: self)
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        guard let host else { return }
        let wide = host.view.bounds.width > host.view.bounds.height
        host.traitOverrides.horizontalSizeClass = wide ? .regular : .compact
    }

    private func snapshot() -> String? {
        guard let host else { return nil }
        let snapshot: [String: Any] = [
            "preview": store.preview,
            "samePlayback": playback != nil && store.playback === playback,
            "playbackID": store.playback?.id.uuidString ?? "",
            "contentSizeCategory": host.traitCollection.preferredContentSizeCategory.rawValue,
            "horizontalSizeClass": host.traitCollection.horizontalSizeClass.rawValue,
            "width": Double(host.view.bounds.width),
            "height": Double(host.view.bounds.height),
            "failure": failure ?? "",
        ]
        if let data = try? JSONSerialization.data(withJSONObject: snapshot, options: [.sortedKeys]) {
            return String(data: data, encoding: .utf8)
        }
        return nil
    }

    func stop() { playback?.stop() }
}

@available(iOS 17, *)
@MainActor private final class LibraryNavigationFixtureStatus: UILabel {
    var snapshot: (() -> String?)?

    override var accessibilityValue: String? {
        get { snapshot?() ?? super.accessibilityValue }
        set { super.accessibilityValue = newValue }
    }
}
#endif
