import XCTest
import SwiftUI
import UIKit

@MainActor final class LibraryNavigationUITests: XCTestCase {
    private var application: XCUIApplication?

    override func tearDownWithError() throws {
        if let application {
            attach(application, phase: "final")
            application.terminate()
        }
        XCUIDevice.shared.orientation = .portrait
        try super.tearDownWithError()
    }

    func testOverflowAndExpandedMoreKeepTheProductionFallbackPlayer() throws {
        continueAfterFailure = false
        XCUIDevice.shared.orientation = .portrait
        let app = XCUIApplication()
        application = app
        // The argument domain is process-local; the test does not rewrite the
        // user's saved tab order or any account/credential vault.
        app.launchArguments = ["--bluefin-ui-library-navigation",
                               "-bluefin.tabOrder", "1,2,3,4,5,0"]
        app.launch()

        let status = app.staticTexts["navigation-fixture-state"]
        XCTAssertTrue(status.waitForExistence(timeout: 10))
        let initial = try fixtureState(status)
        XCTAssertTrue(initial.preview)
        XCTAssertTrue(initial.samePlayback)
        XCTAssertFalse(initial.playbackID.isEmpty)
        XCTAssertEqual(initial.failure, "")
        XCTAssertEqual(initial.horizontalSizeClass, UIUserInterfaceSizeClass.compact.rawValue)
        XCTAssertEqual(initial.contentSizeCategory, UIContentSizeCategory(DynamicTypeSize.accessibility3).rawValue)

        let player = app.buttons["Now playing, Original audio check"]
        XCTAssertTrue(player.waitForExistence(timeout: 10))
        assertPlayer(player, in: app, clearOf: app.tabBars.firstMatch)
        attach(app, phase: "initial-overflow")

        let back = app.buttons["backToMore"]
        XCTAssertTrue(back.waitForExistence(timeout: 10))
        XCTAssertTrue(back.isHittable)
        back.tap()
        let edit = app.buttons["editTabs"]
        XCTAssertTrue(edit.waitForExistence(timeout: 10))
        XCTAssertTrue(edit.isHittable)

        // Use the real on-screen window. Production selects its sidebar when
        // width exceeds height; an oversized off-screen window is unnecessary.
        XCUIDevice.shared.orientation = .landscapeLeft
        let expanded = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            let frame = app.windows.firstMatch.frame
            return frame.width > frame.height
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [expanded], timeout: 10), .completed)

        let sidebar = app.descendants(matching: .any).matching(identifier: "navigationSidebar").firstMatch
        XCTAssertTrue(sidebar.waitForExistence(timeout: 10))
        let home = app.buttons["sidebar-category-0"]
        XCTAssertTrue(home.waitForExistence(timeout: 10))
        XCTAssertTrue(home.isHittable)
        home.tap()
        let category = app.descendants(matching: .any).matching(identifier: "category-0").firstMatch
        XCTAssertTrue(category.waitForExistence(timeout: 10))
        let leftMore = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in !edit.exists }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [leftMore], timeout: 10), .completed)
        XCTAssertTrue(player.waitForExistence(timeout: 10))
        assertPlayer(player, in: app, clearOf: sidebar)
        XCTAssertFalse(app.tabBars.firstMatch.isHittable, "Wide navigation must use the visible sidebar")
        attach(app, phase: "expanded-home")

        let final = try fixtureState(status)
        XCTAssertEqual(final.failure, "")
        XCTAssertGreaterThan(final.width, final.height)
        XCTAssertEqual(final.horizontalSizeClass, UIUserInterfaceSizeClass.regular.rawValue)
        XCTAssertEqual(final.contentSizeCategory, initial.contentSizeCategory)
        XCTAssertEqual(final.playbackID, initial.playbackID)
        XCTAssertTrue(final.samePlayback, "Rotation and navigation must retain the original playback object")
    }

    private struct FixtureState: Decodable {
        let preview: Bool
        let samePlayback: Bool
        let playbackID: String
        let contentSizeCategory: String
        let horizontalSizeClass: Int
        let width: Double
        let height: Double
        let failure: String
    }

    private func fixtureState(_ element: XCUIElement) throws -> FixtureState {
        let value = try XCTUnwrap(element.value as? String)
        return try JSONDecoder().decode(FixtureState.self, from: Data(value.utf8))
    }

    private func assertPlayer(_ player: XCUIElement, in app: XCUIApplication, clearOf navigation: XCUIElement,
                              file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(player.isHittable, file: file, line: line)
        XCTAssertGreaterThanOrEqual(player.frame.height, 44, file: file, line: line)
        let window = app.windows.firstMatch.frame
        XCTAssertTrue(window.insetBy(dx: -1, dy: -1).contains(player.frame), file: file, line: line)
        XCTAssertTrue(navigation.exists, file: file, line: line)
        XCTAssertGreaterThan(navigation.frame.height, 0, file: file, line: line)
        XCTAssertTrue(window.intersects(navigation.frame), file: file, line: line)
        let playerFrame = player.frame, navigationFrame = navigation.frame
        XCTAssertTrue(playerFrame.maxX <= navigationFrame.minX || navigationFrame.maxX <= playerFrame.minX ||
                      playerFrame.maxY <= navigationFrame.minY || navigationFrame.maxY <= playerFrame.minY,
                      "The production player must not overlap visible native navigation", file: file, line: line)
    }

    private func attach(_ app: XCUIApplication, phase: String) {
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = "LibraryTabs \(phase) actual screen"
        screenshot.lifetime = .keepAlways
        add(screenshot)
        let hierarchy = XCTAttachment(string: app.debugDescription)
        hierarchy.name = "LibraryTabs \(phase) XCUI hierarchy"
        hierarchy.lifetime = .keepAlways
        add(hierarchy)
    }
}
