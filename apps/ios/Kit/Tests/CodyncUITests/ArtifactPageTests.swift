import SwiftUI
import Testing
import UIKit
import WebKit
@testable import CodyncKit
@testable import CodyncUI

/// docs/reference/fixtures/artifact-pages.json (linked beside this file): the ways a page can be built, each with a
/// `#last` at its end, `gap` points above the message box: in view, or in a `long` page once it is scrolled there.
private struct PageFixture: Decodable {
    struct Page: Decodable {
        let name: String
        var style: String?
        let body: String
        var gap: Double?
        var long: Bool?
        var quirks: Bool?
    }
    let style: String
    let pages: [Page]

    static func read() throws -> PageFixture {
        let url = try #require(Bundle.module.url(forResource: "artifact-pages", withExtension: "json"))
        return try JSONDecoder().decode(PageFixture.self, from: Data(contentsOf: url))
    }
}

/// An artifact's page in a phone's window, under the viewer's bar and message box.
@MainActor private final class Viewer {
    static let height = 844.0
    let page = ArtifactPage()
    private let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: height))

    init(covered: UIEdgeInsets?) {
        page.covered = covered
        let controller = UIViewController()
        controller.view = page
        window.rootViewController = controller
        window.makeKeyAndVisible()
    }

    deinit { MainActor.assumeIsolated { window.isHidden = true } }

    /// Shows `body` and waits for it, however long the web process takes to start on a busy computer.
    func load(_ body: String, style: String, quirks: Bool = false) async throws {
        let id = UUID().uuidString
        page.load("\(quirks ? "" : "<!doctype html>")<html><head><title>\(id)</title><style>\(style)</style></head><body>\(body)</body></html>",
                  at: ArtifactWebView.origin("test"))
        var loaded = false
        for _ in 0..<10 where !loaded {
            loaded = await until { await self.number("document.title === '\(id)' && document.readyState === 'complete' ? 1 : 0") == 1 }
        }
        try #require(loaded, "the page didn't load")
    }

    func number(_ script: String) async -> Double? {
        (try? await page.evaluateJavaScript(script)) as? Double
    }

    /// How far above the end of the screen the element shows, in whole points.
    func room(under id: String) async -> Double? {
        guard let end = await number("document.getElementById('\(id)').getBoundingClientRect().bottom + scrollY") else { return nil }
        return (page.bounds.height - (end - page.scrollView.contentOffset.y)).rounded()
    }

    /// Whether the element comes to show `room` above the end of the screen, the page first scrolled to `y`, if anywhere.
    func shows(_ id: String, _ room: Double, scrolledTo y: Int? = nil) async -> Bool {
        await until {
            if let y { _ = try? await self.page.evaluateJavaScript("scrollTo(0, \(y)); 1") }
            return await self.room(under: id) == room
        }
    }
}

private let folded = UIEdgeInsets(top: 116, left: 0, bottom: 100, right: 0)
private let open = UIEdgeInsets(top: 116, left: 0, bottom: 144, right: 0)

@MainActor @Test(.timeLimit(.minutes(5))) func everyKindOfPageKeepsItsEndClearOfTheMessageBox() async throws {
    let fixture = try PageFixture.read()
    let viewer = Viewer(covered: folded)
    for kind in fixture.pages {
        viewer.page.covered = folded
        try await viewer.load(kind.body, style: fixture.style + (kind.style ?? ""), quirks: kind.quirks == true)
        let gap = kind.gap ?? 0
        if kind.long != true { #expect(await viewer.shows("last", 100 + gap), "\(kind.name), as it opens") }
        #expect(await viewer.shows("last", 100 + gap, scrolledTo: 1_000_000), "\(kind.name), under the button")
        viewer.page.covered = open
        #expect(await viewer.shows("last", 144 + gap, scrolledTo: 1_000_000), "\(kind.name), under the open box")
        // Without scrolling: a page at its end stays there while the box folds away.
        viewer.page.covered = folded
        #expect(await viewer.shows("last", 100 + gap), "\(kind.name), folded again")
        #expect(await until {
            _ = try? await viewer.page.evaluateJavaScript("scrollTo(0, 0); 1")
            return await viewer.number("document.body.firstElementChild.getBoundingClientRect().top") ?? -1 >= 0
        }, "\(kind.name): it starts below the bar")
    }
}

/// `innerHeight` shrinks as someone zooms in, so the page isn't measured by it.
@MainActor @Test(.timeLimit(.minutes(1))) func aPageZoomedIntoKeepsItsHeight() async throws {
    let viewer = Viewer(covered: folded)
    try await viewer.load("<div id=app></div>", style: "html { height: 100vh } body, #app { height: 100%; margin: 0 }")
    let height = "document.getElementById('app').offsetHeight"
    let whole = Viewer.height - folded.top - folded.bottom
    #expect(await until { await viewer.number(height) == whole })
    #expect(await until {
        viewer.page.scrollView.setZoomScale(2, animated: false)
        return await viewer.number("innerHeight") ?? whole < whole
    })
    // What the page changes has the script measure it again.
    _ = try await viewer.page.evaluateJavaScript("document.documentElement.className = 'later'; 1")
    _ = try await viewer.page.callAsyncJavaScript("await new Promise((next) => requestAnimationFrame(() => requestAnimationFrame(next)))", contentWorld: .page)
    #expect(await viewer.number(height) == whole)
}

/// Beside the button the page shows, so what it has there takes taps; WebKit finds nothing where it knows the page covered.
@MainActor @Test(.timeLimit(.minutes(1))) func thePageIsInReachBesideTheButton() async throws {
    let viewer = Viewer(covered: folded)
    try await viewer.load("<div id=rows></div>", style: "#rows { height: 1600px }")
    #expect(await viewer.number("document.elementFromPoint(20, innerHeight - 50)?.id === 'rows' ? 1 : 0") == 1)
}

@MainActor @Test(.timeLimit(.minutes(1))) func aCardsPreviewLeavesItsPageAsItIs() async throws {
    let viewer = Viewer(covered: nil)
    try await viewer.load("<div id=app></div>", style: "body { margin: 0 } #app { height: 100vh }")
    #expect(await viewer.number("document.getElementById('app').offsetHeight") == Viewer.height)
    #expect(await viewer.number("document.documentElement.offsetHeight") == Viewer.height)
}

/// The message over an artifact's page, on a store that knows the artifact's bot.
@MainActor private final class MessageOverPage {
    let artifact = Artifact(id: "a1", botId: "b1", title: "Weekly report", size: 1, sha256: "", createdAt: 1, updatedAt: 1, entryId: "e9")
    let store: BotStore
    private let suite: String

    init() async throws {
        let (storage, suite) = context()
        self.suite = suite
        let fake = FakeRemote(.ready(.relay))
        store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
        store.setActive(true)
        #expect(await until { await fake.subscribed })
        await fake.emit(botEvent("b1", name: "Bot", rev: 1))
        #expect(await until { store.bots["b1"] != nil })
    }

    deinit {
        MainActor.assumeIsolated {
            store.retire()
            UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
        }
    }

    var draft: String {
        get { store.composerDraft(for: BotStore.artifactDraftKey(artifact)) }
        set { store.setComposerDraft(newValue, for: BotStore.artifactDraftKey(artifact)) }
    }

    /// What `look` finds in a phone's window with the message as it opens over `page`.
    func shown<Value>(over page: UIView = UIView(), _ look: (UIWindow) throws -> Value) rethrows -> Value {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 640))
        window.rootViewController = UIHostingController(rootView: Page(view: page).overlay(alignment: .bottom) {
            ArtifactMessage(botId: "b1", artifact: artifact, drafted: store.hasArtifactDraft(artifact))
        }.environment(store))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        window.layoutIfNeeded()
        return try look(window)
    }

    private struct Page: UIViewRepresentable {
        let view: UIView
        func makeUIView(context _: Context) -> UIView { view }
        func updateUIView(_: UIView, context _: Context) {}
    }
}

/// A viewer opens with the page to itself, unless a message about the artifact was left unsent.
@MainActor @Test func aMessageLeftUnsentOpensTheBoxOverItsArtifact() async throws {
    let message = try await MessageOverPage()
    #expect(message.shown { $0.firstTextView?.text } == nil, "the button")
    message.draft = "Add a chart"
    #expect(message.shown { $0.firstTextView?.text } == "Add a chart")
    message.draft = " \n"
    #expect(message.shown { $0.firstTextView?.text } == nil, "blank is no message")
}

/// The page shows through the box, but a touch between two of the box's buttons isn't one on what the page has there.
@MainActor @Test func theBoxKeepsItsTouchesOffThePage() async throws {
    let message = try await MessageOverPage()
    message.draft = "Add a chart"
    let page = UIView()
    try message.shown(over: page) { window in
        let text = try #require(window.firstTextView)
        let buttons = text.convert(text.bounds, to: window).maxY + 20
        let through = stride(from: 20.0, through: 370, by: 5).filter { window.hitTest(CGPoint(x: $0, y: buttons), with: nil) === page }
        #expect(through.isEmpty, "the page is touched there")
        #expect(window.hitTest(CGPoint(x: 8, y: buttons), with: nil) === page, "beside the box")
    }
}
