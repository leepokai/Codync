import XCTest

/// The pictures of the app's main screens (docs/guides/ui-screenshots.md#adding-a-screen).
@MainActor
final class Screenshots: XCTestCase {
    /// Each opened from the bot list unless it says otherwise (`atHand`), the way a person gets there.
    private static let screens: [Screen] = [
        .page("bots", shows: "Ship room on *"),
        .screen("roster-menu", .hold("Relay, *"), shows: "Make lead agent"),
        .screen("bot-section-menu", .then, "Move to section", shows: "New section…"),
        .screen("bot-section", .then, "New section…", shows: "Section name"),
        .screen("delete-bot", .hold("Relay, *"), "Delete", shows: "Delete Relay?"),
        .page("edit-bot", .hold("Quill, *"), "Edit profile", shows: "Edit Bot avatar"),
        .page("edit-group", .hold("Ship room on *"), "Edit group", shows: "Add Member"),
        .screen("search", "Search", shows: "Search bots"),
        .screen("new-menu", "New", shows: "New group chat"),
        // It opens with an avatar picked at random.
        .screen("new-bot", .then, "New bot", "pebble shape", "Blue", shows: "Name your bot"),
        .page("new-group", "New", "New group chat", shows: "Create"),
        .page("new-group-picked", .then, .below("Pacer"), .below("Tester"), shows: "The group works only while MacBook Pro is on and awake."),
        .page("new-group-offline", "New", "New group chat", .below("Builder"), shows: "Connect build-box to create the group."),
        .screen("computers-menu", "Computers, *", shows: "Manage computers"),
        .page("computers", .then, "Manage computers", shows: "MCP access"),
        .screen("computer-menu", .then, .hold("MacBook Pro"), shows: "Rename…"),
        .screen("computer-rename", .then, "Rename…", shows: "Computer name"),
        .page("computer-voice", "Computers, *", "Manage computers", "Voice chat", shows: "Reading speed"),
        .page("computer-mcp", "Computers, *", "Manage computers", "MCP access*", shows: "Revoke access"),
        .page("pair", "Computers, *", "Manage computers", "Pair a computer", shows: "Step 1 of 2"),
        .page("account", "Account", shows: "Continue with GitHub"),
        .page("welcome", .newPhone, shows: "Continue without an account*"),
        .page("welcome-pair", .then, "Continue without an account*", shows: "Step 1 of 2"),

        .page("chat-group", "Ship room on *", shows: "Message · @ *"),
        .page("chat-group-details", .then, "Ship room, view details", shows: "Add Member"),
        .page("chat-group-answering", "Release room*", shows: "Sums up at the end"),
        .page("chat-asked-several", "Relay, *", .tap("Scout, Answered*", at: 0), shows: "Relay, Scout, Pacer*"),
        .screen("chat-message-menu", "Ship room on *", .hold("Got it, UTC stays. *"), shows: "Select Text"),
        .page("chat-select-text", .then, "Select Text", shows: "select-text"),
        .page("chat-approval", "Pacer, *", shows: "Yes, allow all edits *"),
        .page("chat-model-picker", "Pacer, *", "Model", shows: "effort-slider"),
        .screen("chat-agent-menu", .then, .tap("Claude Code", at: 1), shows: "Add login profile"),
        .screen("compaction-menu", "Pacer, *", "Model", "Summarize long chats*", shows: "Compact while idle, *"),
        .screen("compaction-idle-time", .then, "Idle time, *", shows: "2 hours*"),
        .screen("compaction-idle-time-custom", .then, "Custom time…", shows: "Minutes the chat is idle first, *"),
        .screen("compaction-idle-size", "Pacer, *", "Model", "Summarize long chats*", "Chat size, *", shows: "Custom size…"),
        .page("chat-work", "Scout, *", shows: "Ask Scout"),
        .page("chat-conversation", .then, "Pacer, *Answered*", shows: "*check its pace math against yours*"),
        .screen("chat-find", "Scout, *", "Find in conversation", .type("week"), shows: "1/5"),
        .screen("chat-command-menu", "Scout, *", "Ask Scout", .type("/"), shows: "Side question"),
        .screen("chat-attach-menu", "Scout, *", "Add files", shows: "Photos"),
        .page("chat-quote", "Relay, *", shows: "Ask Relay"),
        .page("chat-thread", .then, "Draft the 1.4 release notes, *", shows: "*draft is ready for review*"),
        .screen("chat-call", "Relay, *", "Call", shows: "End call"),
        .screen("chat-dictation-menu", "Relay, *", "Dictation engine", shows: "On device"),
        .page("chat-notice", "Reviewer, *", shows: "Ask Reviewer"),
        .page("chat-files", "Atlas, *", shows: "Artifact: Weekly pace report"),
        .page("chat-artifact", .then, "Artifact: Weekly pace report", shows: "Share artifact"),
        .screen("artifact-message", .then, "Message about *", shows: "Collapse"),
        .screen("chat-image", "Atlas, *", "weekly-pace.png", shows: "Copy image"),
        .page("chat-cards", "Quill, *", shows: "Add a fallback"),
        .page("chat-working", "Pilot, *", shows: "Queue a message for Pilot"),
        .page("chat-working-details", .then, "Work · *", shows: "Watch the error rate, *"),

        .page("panel-details", "Scout, *", "Scout, view details", shows: "Set up a routine"),
        .page("panel-library", .then, "Library", shows: "weekly-totals.csv, *"),
        .page("panel-memory", .then, "Memory", shows: "projects/, *"),
        .page("memory-note", .then, "projects/, *", "release.md, *", shows: "release.md"),
        .page("panel-settings", "Scout, *", "Scout, view details", "Settings", shows: "Standing instructions"),
        .page("bot-fallbacks", "Quill, *", "Quill, view details", "Settings", shows: "Codex · *"),
        .page("bot-fallback", .then, "Codex · *", shows: "remove-fallback"),
        .page("bot-agent", "Quill, *", "Quill, view details", "Settings", .tap("Claude Code · *", at: 1), shows: "effort-slider"),
        .screen("bot-fallback-menu", "Quill, *", "Quill, view details", "Settings", "Add fallback", shows: "Why another login?"),
        // The first Computer is the chat's own button, under the panel.
        .page("panel-computer", "Scout, *", "Scout, view details", .tap("Computer", at: 1), shows: "Other computers"),
        .page("routine", "Scout, *", "Scout, view details", "Nightly test run, *", shows: "Test run"),
        .screen("routine-time-zone", .then, "Time zone*", shows: "Search time zones"),
        .page("routine-new", "Scout, *", "Scout, view details", "Set up a routine", shows: "Create routine"),
        .page("panel-memory-notes", "Quill, *", "Quill, view details", "Memory", shows: "pace/, *"),
        .page("memory-dreams", .then, "Dreams", shows: "Added to pace/decisions.md"),
        .page("memory-yours", .then, "About you", shows: "health/, *"),
        .page("memory-new", "Quill, *", "Quill, view details", "Memory", "New note", shows: "memory-editor-text"),

        // Nothing was opened before, so the tab starts on a new thread.
        .page("thread-new", "Threads", shows: "What should it work on?"),
        .screen("thread-folder-menu", .then, "thread-folder", shows: "Browse other folders"),
        .page("thread-folder", .then, "Browse other folders", "Browse other folders", shows: "Filter this folder"),
        .page("threads", "Threads", "Thread list", shows: "Plan, Offline sync"),
        .screen("threads-search", .then, "Search", shows: "Close search"),
        .screen("thread-row-menu", "Threads", "Thread list", .hold("Fix the flaky sync test"), shows: "Open pull request"),
        .page("thread", "Threads", "Thread list", "Add a weekly pace chart*", shows: "Done: WeeklyChart *"),
        .screen("thread-menu", .then, "thread-more", shows: "Copy title"),
        .page("thread-told", "Threads", "Thread list", "Add a weekly pace chart*", "What it was told", shows: "Add a small chart *"),
        .page("task-words", "Threads", "Thread list", "Draft the 1.4 release notes*", "thread-title", shows: "Added later"),
        .page("thread-working", "Threads", "Thread list", "Fix the flaky sync test", shows: "Editing sync/queue.js"),
        .page("browser", .then, "browser-capsule", shows: "browser-page"),
        .page("thread-needs-you", "Threads", "Thread list", "Deploy the staging build*", shows: "Needs you, *"),
        .page("thread-plan", "Threads", "Thread list", "Plan, Offline sync", shows: "plan-read-only"),
        .page("plan", .then, "thread-plan", shows: "plan-text"),

        .page("extensions", "tab-more", shows: "card-extensions"),
        .screen("extensions-search", .then, "Search", .type("release"), shows: "Weekly release, *"),
        .page("network", "tab-more", "Network, *", shows: "Who may message bots here"),
        .page("browsers", "tab-more", "Browser, *", shows: "*ci.pace.example.com"),

        .page("workflows", "tab-more", "Workflows, *", shows: "Weekly release, *"),
        .page("workflow", .then, "Weekly release, *", shows: "Run 11, *"),
        .screen("workflow-labels", .then, "Mode", shows: "Dependency display"),
        .page("workflow-run", "tab-more", "Workflows, *", "Weekly release, *", "Run 12, *", shows: "Approve"),
        .screen("workflow-menu", "tab-more", "Workflows, *", .hold("Weekly release, *"), shows: "Pin"),

        .page("marketplace", "tab-more", "card-extensions", shows: "Gemini CLI, *"),
        .page("marketplace-logins", .then, "Login profiles", shows: "Add account, *"),
        .page("marketplace-connectors", .then, "Connectors", shows: "Custom connector*"),
        .page("connector", .then, "Sentry*", shows: "Not connected"),
        .page("connector-custom", "tab-more", "card-extensions", "Connectors", "Custom connector*", shows: "Environment"),
        .page("marketplace-skills", "tab-more", "card-extensions", "Skills", shows: "frontend-design*"),
        .page("skill-new", .then, "Your own skill*", shows: "When to use it"),
        .page("agent", "tab-more", "card-extensions", "Claude Code, *", shows: "Anthropic's coding agent"),
        .page("installed", "tab-more", "card-extensions", "G, P, *", shows: "Remove Postgres"),
        .page("connector-installed", .then, "G, GitHub, *", shows: "Tools (1)"),
        .page("skill", "tab-more", "card-extensions", "G, P, *", "release, *", shows: "Bots read these before using the skill."),
        .page("credentials", "tab-more", "card-extensions", "Credentials", shows: "Save sign-in"),

        .page("settings", "Account", "Settings", shows: "settings-usage"),
        .screen("start-over", .then, "Start over", shows: "Start over?"),
        .page("usage", "Account", "Settings", "settings-usage", shows: "*38% used"),
        .page("usage-arrange", .then, "Choose and arrange", shows: "Reorder Claude"),
        .page("status", "Account", "Settings", "Show status", shows: "Choose your widget"),
        .screen("status-live-activity", .then, "Live Activity", shows: "Lock Screen preview"),
        .screen("status-dynamic-island", .then, "Dynamic Island", shows: "Compact preview"),
    ]

    func testLight() throws { try take(.light) }
    func testDark() throws { try take(.dark) }

    /// No text of these screens lies over another, is cut or sticks out of what it stands on, on a narrow phone and in
    /// large text (docs/guides/ui-screenshots.md#text-that-fits).
    func testTextFits() throws { try take(.light, measuring: .own) }
    /// The same with every name, title and path as long as one could be (docs/reference/fixtures/long-words.json).
    func testLongTextFits() throws { try take(.light, measuring: .long) }

    /// What stands under the chat the app starts on, and a phone without one: a way that starts with neither starts in the bot list.
    private static let atHand: [Step] = ["Threads", "tab-more", .newPhone]
    /// No screen's place: measured in other widths, the app shows none of its menus any more.
    private static let nowhere: [Step] = [.then]

    private func take(_ theme: StoryApp.Theme, measuring words: StoryApp.Words? = nil) throws {
        continueAfterFailure = true
        var story = try StoryApp(theme, measuring: words)
        /// The way to where the app is; nil once it is lost.
        var place: [Step]? = []
        var way: [Step] = []
        var lost = 0
        for screen in Self.screens {
            let above: [Step] = switch screen.steps.first {
            case .then: way
            case let first? where Self.atHand.contains(first): []
            default: ["Bot list"]
            }
            way = above + screen.steps.filter { $0 != .then }
            do {
                do {
                    let isAbove = place == above
                    if place == nil { story = try StoryApp(theme, measuring: words) } else if !isAbove { try story.reopen() }
                    try story.picture(screen.name, isAbove ? Array(way.dropFirst(above.count)) : way, shows: screen.shows, whole: screen.whole)
                } catch {
                    // iOS on a busy computer loses a touch or an answer now and then, on another screen each time.
                    // What is wrong with the screen itself stops a new start of the app too.
                    print("Tried again: \(theme.rawValue) \(screen.name): \(error)")
                    story = try StoryApp(theme, measuring: words)
                    try story.picture(screen.name, way, shows: screen.shows, whole: screen.whole)
                }
                place = story.measures ? Self.nowhere : way
                if story.measures { for problem in try story.problems(with: screen.name) { XCTFail("\(screen.name), \(problem)") } }
            } catch {
                XCTFail("\(screen.name): \(error)")
                place = nil
                lost += 1
                if lost == 5 { return XCTFail("The screens after \(screen.name) weren't tried") }
            }
        }
    }
}

/// One screen of the app: how to get there, and something only it shows.
private struct Screen {
    let name: String
    let steps: [Step]
    let shows: String
    /// The whole page, else only what the phone shows, for what lies over a page where it was opened.
    let whole: Bool

    static func page(_ name: String, _ steps: Step..., shows: String) -> Screen { Screen(name: name, steps: steps, shows: shows, whole: true) }
    static func screen(_ name: String, _ steps: Step..., shows: String) -> Screen { Screen(name: name, steps: steps, shows: shows, whole: false) }
}
