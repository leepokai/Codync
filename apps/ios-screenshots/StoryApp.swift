import notify
import XCTest

/// The iPhone app on the made-up story, and its pictures (docs/guides/ui-screenshots.md). `tools/ui-screenshots/ios.mjs`
/// runs the tests and says where everything is.
@MainActor
struct StoryApp {
    enum Theme: String, CaseIterable { case light, dark }

    let app = XCUIApplication()
    /// This theme's pictures.
    private let pictures: URL
    /// What the app draws into, and what it says went wrong.
    private let drawn: URL

    /// Starts the app as a phone that has paired the story's computers, or, on the welcome, as a new one.
    init(_ theme: Theme, welcome: Bool = false) throws {
        let given = ProcessInfo.processInfo.environment
        func path(_ name: String) throws -> URL { URL(filePath: try XCTUnwrap(given[name], "\(name) isn't set: run tools/ui-screenshots/ios.mjs")) }
        pictures = try path("CODYNC_SCREENSHOTS_DIR").appending(path: theme.rawValue)
        try FileManager.default.createDirectory(at: pictures, withIntermediateDirectories: true)
        drawn = FileManager.default.temporaryDirectory.appending(path: "drawn")
        try? FileManager.default.removeItem(at: drawn)
        try FileManager.default.createDirectory(at: drawn, withIntermediateDirectories: true)

        struct Story: Decodable { let now: Int }
        var story = try path("CODYNC_UI_STORY")
        let now = try JSONDecoder().decode(Story.self, from: Data(contentsOf: story)).now
        if welcome {
            story = drawn.appending(path: "nobody.json")
            try Data(#"{"computers": []}"#.utf8).write(to: story)
        }
        app.launchEnvironment = [
            "CODYNC_UI_STORY": story.path(),
            "CODYNC_UI_STORY_PICTURES": drawn.path(),
            "CODYNC_CLERK_PUBLISHABLE_KEY": "none",
            // The clock stands still at the story's now, in UTC (tools/ui-screenshots/story-clock.c).
            "DYLD_INSERT_LIBRARIES": try path("CODYNC_STORY_CLOCK").path(),
            "CODYNC_STORY_NOW": String(now),
            "TZ": "UTC",
            // Small drawings share a texture otherwise, and where each lands in it, which changes with every start,
            // moves the edges of the avatars' dots by a shade.
            "RB_DISABLE_SUBSURFACE": "1",
        ]
        // The theme is the app's own setting: the simulator's doesn't always reach the apps.
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US", "-appearance", theme.rawValue, "-whatsNewSeen", "9.0.0"]
            + (welcome ? [] : ["-onboardingCompleted", "<true/>", "-withoutAccount", "<true/>"])
        app.launch()
    }

    /// Takes the picture of the page in front, as tall as it is long.
    func page(_ name: String) throws { try take(name, "page") }

    /// Takes the picture of the screen as it is, with the menu or dialog that is open.
    func screen(_ name: String) throws { try take(name, "screen") }

    private func take(_ name: String, _ what: String) throws {
        let taken = XCTDarwinNotificationExpectation(notificationName: "com.pokai.Codync.story.taken")
        notify_post("com.pokai.Codync.story.\(what)")
        guard XCTWaiter.wait(for: [taken], timeout: 60) == .completed else { throw StoryProblem("\(name) never stands still") }
        if let problems = try? String(contentsOf: drawn.appending(path: "problems.txt"), encoding: .utf8) { throw StoryProblem("\(name): \(problems)") }
        try FileManager.default.moveItem(at: drawn.appending(path: "picture.png"), to: pictures.appending(path: "\(name).png"))
    }
}

struct StoryProblem: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}
