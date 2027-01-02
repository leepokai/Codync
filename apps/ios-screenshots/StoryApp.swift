import notify
import XCTest

/// The iPhone app on the made-up story, and its pictures (docs/guides/ui-screenshots.md). `tools/ui-screenshots/ios.mjs`
/// runs the tests and says where everything is.
@MainActor
struct StoryApp {
    enum Theme: String { case light, dark }
    /// Whose words the story is told in where its texts are measured: its own, or names as long as one could be.
    enum Words: String { case own, long }

    private let app = XCUIApplication()
    /// This run's pictures.
    private let pictures: URL
    /// What the app draws into, and what it says went wrong.
    private let drawn: URL
    /// Whether the app measures its texts instead of drawing its pictures.
    let measures: Bool

    /// Starts the app as a phone that has paired the story's computers, to have its pictures taken or, with `words`, its
    /// texts measured.
    init(_ theme: Theme, measuring words: Words? = nil) throws {
        measures = words != nil
        let given = ProcessInfo.processInfo.environment
        func path(_ name: String) throws -> URL { URL(filePath: try XCTUnwrap(given[name], "\(name) isn't set: run tools/ui-screenshots/ios.mjs")) }
        pictures = try path("CODYNC_SCREENSHOTS_DIR").appending(path: words?.rawValue ?? theme.rawValue)
        drawn = FileManager.default.temporaryDirectory.appending(path: "drawn")
        try? FileManager.default.removeItem(at: drawn)
        for folder in [pictures, drawn] { try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true) }

        struct Story: Decodable { let now: Int }
        let story = try path("CODYNC_UI_STORY")
        app.launchEnvironment = [
            "CODYNC_UI_STORY": story.path(),
            "CODYNC_UI_STORY_PICTURES": drawn.path(),
            "CODYNC_CLERK_PUBLISHABLE_KEY": "none",
            // The clock stands still at the story's now, in UTC (tools/ui-screenshots/story-clock.c).
            "DYLD_INSERT_LIBRARIES": try path("CODYNC_STORY_CLOCK").path(),
            "CODYNC_STORY_NOW": String(try JSONDecoder().decode(Story.self, from: Data(contentsOf: story)).now),
            "TZ": "UTC",
            // Small drawings share a texture otherwise, and where each lands in it, which changes with every start,
            // moves the edges of the avatars' dots by a shade.
            "RB_DISABLE_SUBSURFACE": "1",
            "SWIFT_DETERMINISTIC_HASHING": "1",
        ]
        if let words {
            app.launchEnvironment["CODYNC_UI_TEXT_FIT"] = "1"
            if words == .long { app.launchEnvironment["CODYNC_UI_LONG_WORDS"] = LongWords.file.path() }
        }
        // The theme is the app's own setting: the simulator's doesn't always reach the apps.
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US", "-appearance", theme.rawValue, "-whatsNewSeen", "9.0.0"]
        app.launch()
        // A simulator that has just booted leaves the app's question about notifications unanswered for minutes: 96 s on
        // an M-series Mac, 400 s on GitHub's (2026-12-24). A picture's own time starts only after that.
        if !measures { try ask("ready", within: 900, orSay: "iOS never answered the app") }
    }

    /// Takes a screen's picture from where the app is: `steps` lead there, ending at something only it shows. `whole`
    /// takes the page in front as tall as it is long (`name-2` and so on hold the rest of a very long one), else what
    /// the phone shows.
    func picture(_ name: String, _ steps: [Step], shows: String, whole: Bool) throws {
        for step in steps { try take(step) }
        _ = try find(shows, 0)
        // Measured, a screen is laid out once for each look.
        try ask(whole ? "page" : "screen", within: measures ? 300 : 60)
        for file in try FileManager.default.contentsOfDirectory(at: drawn, includingPropertiesForKeys: nil) {
            let rest = file.lastPathComponent.dropFirst("picture".count)
            try FileManager.default.moveItem(at: file, to: pictures.appending(path: "\(name)\(rest)"))
        }
    }

    /// What is wrong with the texts of the screen `name`, which was measured; nothing when all fit.
    func problems(with name: String) throws -> [Substring] {
        try String(contentsOf: pictures.appending(path: "\(name).txt"), encoding: .utf8).split(separator: "\n")
    }

    /// Brings the app back to how it opens.
    func reopen() throws { try ask("reopen") }

    private func take(_ step: Step) throws {
        switch step {
        case let .tap(label, number): try find(label, number).tap()
        case let .below(label):
            // One under the sheet, in the bot list, is there all along.
            for _ in 0..<10 where !named(label).allElementsBoundByIndex.contains(where: \.isHittable) { app.swipeUp() }
            try find(label).tap()
            // The status bar, which takes the page back to its top.
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.01)).tap()
        // A little over what iOS takes for a long press.
        case let .hold(label): try find(label).press(forDuration: 0.8)
        case let .type(text): app.typeText(text)
        case .newPhone: try ask("new")
        case .then: break
        }
    }

    /// What is called `label` (`*` stands for anything), by its accessibility label or identifier or, a field, by its
    /// placeholder. All of them.
    private func named(_ label: String) -> XCUIElementQuery {
        let pattern = LongWords.pattern(label)
        let named = NSPredicate(format: "label MATCHES %@ OR identifier MATCHES %@ OR placeholderValue MATCHES %@", pattern, pattern, pattern)
        return app.descendants(matching: .any).matching(named)
    }

    /// The one that is called that, once it is there. When more are, the `number`th, or else the first a finger can reach:
    /// the closed bot list has its own Search beside the screen, and a page lies under the sheet over it.
    private func find(_ label: String, _ number: Int? = nil) throws -> XCUIElement {
        let all = named(label)
        let element = all.element(boundBy: number ?? 0)
        // Waiting takes a second even for what is there; a busy computer may need many.
        guard element.exists || element.waitForExistence(timeout: 20) else { throw StoryProblem("nothing is called “\(label)”") }
        guard number == nil else { return element }
        // None can be reached before it is scrolled to, which a tap does.
        return all.allElementsBoundByIndex.first(where: \.isHittable) ?? element
    }

    /// Has the app do one thing (`StoryCamera` in CodyncUI) and waits until it has.
    private func ask(_ request: String, within patience: TimeInterval = 60, orSay problem: String = "it never stands still") throws {
        let done = XCTDarwinNotificationExpectation(notificationName: "com.pokai.Codync.story.done")
        notify_post("com.pokai.Codync.story.\(request)")
        guard XCTWaiter.wait(for: [done], timeout: patience) == .completed else {
            throw StoryProblem(app.state == .runningForeground ? problem : "the app is gone")
        }
        let problems = drawn.appending(path: "problems.txt")
        guard let said = try? String(contentsOf: problems, encoding: .utf8) else { return }
        try FileManager.default.removeItem(at: problems)
        throw StoryProblem(said)
    }
}

/// What the story's names go on into where it is told in long words (docs/reference/fixtures/long-words.json).
private enum LongWords {
    private struct Kind: Decodable { let more: String }

    static let file = URL(filePath: ProcessInfo.processInfo.environment["CODYNC_UI_STORY"] ?? "").deletingLastPathComponent().appending(path: "long-words.json")
    private static let more = (try? JSONDecoder().decode([String: Kind].self, from: Data(contentsOf: file)))?.values
        .map { NSRegularExpression.escapedPattern(for: $0.more) }.joined(separator: "|") ?? ""

    /// `label` as a regular expression: its `*` stands for anything, and any of its words may go on.
    static func pattern(_ label: String) -> String {
        label.replacing(/\*|(\w)(?!\w)|./) { match in
            let said = String(match.output.0)
            if said == "*" { return "[\\s\\S]*" }
            return NSRegularExpression.escapedPattern(for: said) + (match.output.1 == nil ? "" : "(?:\(more))?")
        }
    }
}

/// One thing a person does on the way to a screen.
enum Step: ExpressibleByStringLiteral, Equatable {
    /// The `at`th of that name, for a name several things have.
    case tap(String, at: Int? = nil)
    /// Further down a system list, which has its rows only while they are in sight.
    case below(String)
    case hold(String)
    case type(String)
    /// The first step on a phone that never had the app.
    case newPhone
    /// The first step on from the screen in the line above.
    case then

    init(stringLiteral label: String) { self = .tap(label) }
}

struct StoryProblem: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}
