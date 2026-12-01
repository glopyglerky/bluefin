import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class LocalAssistanceLanguageServicesTests: XCTestCase {
    func testDictationNeverAsksForPermissionWhenOnDeviceRecognitionIsUnavailable() async {
        let driver = FakeLocalSpeechInput()
        driver.available = false
        let model = LocalSpeechInputModel(driver: driver)
        model.start()
        await Task.yield()
        XCTAssertEqual(driver.permissionRequests, 0)
        XCTAssertEqual(driver.starts, 0)
        XCTAssertFalse(model.busy)
        XCTAssertNotNil(model.message)
    }

    func testDismissalDuringPermissionCannotStartCaptureLater() async {
        let driver = FakeLocalSpeechInput()
        let model = LocalSpeechInputModel(driver: driver)
        model.start()
        await driver.waitForPermission()
        model.cancel()
        driver.completePermission(true)
        await Task.yield()
        await Task.yield()
        XCTAssertEqual(driver.starts, 0)
        XCTAssertFalse(model.busy)
        XCTAssertEqual(model.draft, "")
    }

    func testPermissionDoesNotAuthorizeARecognizerThatLostLocalSupport() async {
        let driver = FakeLocalSpeechInput()
        let model = LocalSpeechInputModel(driver: driver)
        model.start()
        await driver.waitForPermission()
        driver.available = false
        driver.completePermission(true)
        await Task.yield()
        await Task.yield()
        XCTAssertEqual(driver.starts, 0)
        XCTAssertFalse(model.busy)
    }

    func testStoppedAndSupersededDictationCannotOverwriteCurrentWords() async {
        let driver = FakeLocalSpeechInput()
        let model = LocalSpeechInputModel(driver: driver)
        model.start()
        await driver.waitForPermission()
        driver.completePermission(true)
        await driver.waitForStart()
        let stale = driver.receive
        driver.receive?("first words", false, false)
        XCTAssertEqual(model.draft, "first words")
        model.cancel()

        model.start()
        await driver.waitForPermission()
        driver.completePermission(true)
        await driver.waitForStart()
        driver.receive?("current words", false, false)
        stale?("private words from a previous account", true, false)
        XCTAssertEqual(model.draft, "current words")
        XCTAssertTrue(model.busy)
        driver.receive?("current words complete", true, false)
        XCTAssertEqual(model.draft, "current words complete")
        XCTAssertFalse(model.busy)
        model.cancel()
    }

    func testTextRequestRetainsExactSourceAndRejectsChangedAccounts() {
        let account = UUID()
        let source = "  A supplied description.\n第二句。  "
        let request = LocalLanguageRequest(source: source, context: account)
        XCTAssertEqual(request?.source, source)
        XCTAssertTrue(request?.matches(source: source, context: account) == true)
        XCTAssertFalse(request?.matches(source: source, context: UUID()) == true)
        XCTAssertFalse(request?.matches(source: source + "changed", context: account) == true)
        XCTAssertNil(LocalLanguageRequest(source: " \n", context: account))
        XCTAssertNil(LocalLanguageRequest(source: String(repeating: "é", count: 4_097), context: account))
    }

    func testDictationLimitPreservesCompleteUnicodeCharacters() {
        let words = String(repeating: "👩🏽‍💻", count: 100)
        let result = LocalLanguageRequest.boundedDictation(words)
        XCTAssertLessThanOrEqual(result.utf8.count, 512)
        XCTAssertFalse(result.isEmpty)
        XCTAssertTrue(words.hasPrefix(result))
        XCTAssertEqual(Set(result), Set("👩🏽‍💻"))
    }
}

@MainActor private final class FakeLocalSpeechInput: LocalSpeechInputDriving {
    var available = true
    private(set) var permissionRequests = 0
    private(set) var starts = 0
    var receive: (@MainActor (String?, Bool, Bool) -> Void)?
    private var permission: CheckedContinuation<Bool, Never>?
    private var permissionWaiter: CheckedContinuation<Void, Never>?
    private var startWaiter: CheckedContinuation<Void, Never>?
    private var unconsumedStart = false

    func requestPermission() async -> Bool {
        permissionRequests += 1
        return await withCheckedContinuation { continuation in
            permission = continuation
            permissionWaiter?.resume()
            permissionWaiter = nil
        }
    }

    func completePermission(_ allowed: Bool) {
        permission?.resume(returning: allowed)
        permission = nil
    }

    func waitForPermission() async {
        if permission != nil { return }
        await withCheckedContinuation { permissionWaiter = $0 }
    }

    func start(receive: @escaping @MainActor (String?, Bool, Bool) -> Void) throws {
        starts += 1
        self.receive = receive
        if let waiter = startWaiter {
            startWaiter = nil
            waiter.resume()
        } else { unconsumedStart = true }
    }

    func waitForStart() async {
        if unconsumedStart { unconsumedStart = false; return }
        await withCheckedContinuation { startWaiter = $0 }
    }

    func stop() { receive = nil }
}
