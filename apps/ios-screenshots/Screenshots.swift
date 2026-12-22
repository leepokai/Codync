import XCTest

final class Screenshots: XCTestCase {
    override func setUp() { continueAfterFailure = false }

    @MainActor func testBots() throws {
        for theme in StoryApp.Theme.allCases { try bots(StoryApp(theme)) }
    }

    @MainActor private func bots(_ story: StoryApp) throws {
        let app = story.app
        XCTAssertTrue(app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Quill'")).firstMatch.waitForExistence(timeout: 20))
        try story.page("bots")
        for (name, bot) in [("chat-bot", "Relay"), ("chat-files", "Atlas"), ("chat-cards", "Quill"), ("chat-working", "Pilot"), ("chat-work", "Scout"), ("chat-approval", "Pacer"), ("chat-group", "Ship room"), ("chat-notice", "Reviewer")] {
            let start = ContinuousClock.now
            app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", bot)).firstMatch.tap()
            print("LAP \(name) opened \(ContinuousClock.now - start)")
            try story.page(name)
            print("LAP \(name) taken \(ContinuousClock.now - start)")
            app.navigationBars.buttons.element(boundBy: 0).tap()
            print("LAP \(name) back \(ContinuousClock.now - start)")
        }
    }
}
