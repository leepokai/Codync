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

private let homeIndicator: CGFloat = 34

/// An artifact's page in a phone's window, under the viewer's bar and message box.
@MainActor private final class Viewer {
    static let height = 844.0
    let page = ArtifactPage()
    private let coordinator = ArtifactWebView.Coordinator()
    private let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: height))

    init(under cover: ArtifactPage.Cover?) {
        page.cover = cover
        page.navigationDelegate = coordinator
        coordinator.origin = ArtifactWebView.origin("test")?.host
        let controller = UIViewController()
        controller.view = page
        controller.additionalSafeAreaInsets.bottom = homeIndicator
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

    /// Waits until the page has drawn what it was told.
    func drawn() async throws {
        _ = try await page.callAsyncJavaScript("await new Promise((next) => requestAnimationFrame(() => requestAnimationFrame(next)))", contentWorld: .page)
    }

    /// How far above the end of the screen the element shows, in whole points.
    func room(under id: String) async -> Double? {
        guard let end = await number("document.getElementById('\(id)').getBoundingClientRect().bottom + scrollY") else { return nil }
        return (page.bounds.height - (end - page.scrollView.contentOffset.y)).rounded()
    }

    /// Whether the page, scrolled back to its top, comes to start below the viewer's bar. By the scroll view: a page loaded
    /// while that is still on its way there would open where the one before it was.
    func startsBelowTheBar() async -> Bool {
        await until {
            _ = try? await self.page.evaluateJavaScript("scrollTo(0, 0); 1")
            guard let start = await self.number("document.body.firstElementChild.getBoundingClientRect().top + scrollY"),
                  let bar = self.page.cover?.edges.top else { return false }
            return start - self.page.scrollView.contentOffset.y >= bar
        }
    }

    /// Whether the element comes to show `room` above the end of the screen, the page first scrolled to `y`, if anywhere.
    func shows(_ id: String, _ room: Double, scrolledTo y: Int? = nil) async -> Bool {
        await until {
            if let y { _ = try? await self.page.evaluateJavaScript("scrollTo(0, \(y)); 1") }
            return await self.room(under: id) == room
        }
    }
}

private extension ArtifactPage.Cover {
    static let folded = Self(bottom: 100)
    static let open = Self(bottom: 144)

    init(bottom: CGFloat, keyboard: CGFloat = 0) {
        self.init(edges: UIEdgeInsets(top: 116, left: 0, bottom: bottom + keyboard, right: 0), ground: max(keyboard, homeIndicator))
    }
}

@MainActor @Test(.timeLimit(.minutes(5))) func everyKindOfPageKeepsItsEndClearOfTheMessageBox() async throws {
    let fixture = try PageFixture.read()
    let viewer = Viewer(under: .folded)
    for kind in fixture.pages {
        viewer.page.cover = .folded
        try await viewer.load(kind.body, style: fixture.style + (kind.style ?? ""), quirks: kind.quirks == true)
        let gap = kind.gap ?? 0
        if kind.long != true { #expect(await viewer.shows("last", 100 + gap), "\(kind.name), as it opens") }
        #expect(await viewer.shows("last", 100 + gap, scrolledTo: 1_000_000), "\(kind.name), under the button")
        viewer.page.cover = .open
        #expect(await viewer.shows("last", 144 + gap, scrolledTo: 1_000_000), "\(kind.name), under the open box")
        // Without scrolling: a page at its end stays there while the box folds away.
        viewer.page.cover = .folded
        #expect(await viewer.shows("last", 100 + gap), "\(kind.name), folded again")
        #expect(await viewer.startsBelowTheBar(), "\(kind.name), back at its top")
    }
}

/// `innerHeight` shrinks as someone zooms in, so the page isn't measured by it.
@MainActor @Test(.timeLimit(.minutes(1))) func aPageZoomedIntoKeepsItsHeight() async throws {
    let viewer = Viewer(under: .folded)
    try await viewer.load("<div id=app></div>", style: "html { height: 100vh } body, #app { height: 100%; margin: 0 }")
    let height = "document.getElementById('app').offsetHeight"
    let whole = Viewer.height - 116 - 100
    #expect(await until { await viewer.number(height) == whole })
    #expect(await until {
        viewer.page.scrollView.setZoomScale(2, animated: false)
        return await viewer.number("innerHeight") ?? whole < whole
    })
    // What the page changes has the script measure it again.
    _ = try await viewer.page.evaluateJavaScript("document.documentElement.className = 'later'; 1")
    try await viewer.drawn()
    #expect(await viewer.number(height) == whole)
}

/// WebKit scrolls to a field by where it was as it was tapped, so its keyboard leaves the page's layout alone: what is as
/// tall as the window would shrink and take the field below it out of view. The message box's keyboard doesn't.
@MainActor @Test(.timeLimit(.minutes(1))) func aFieldOfThePagesOwnStaysWhereItIsAsItsKeyboardComes() async throws {
    let viewer = Viewer(under: .folded)
    try await viewer.load("<div id=window></div><input id=field>", style: "html, body, #window { height: 100%; margin: 0 } #field { display: block; margin: 0 }")
    let place = "document.getElementById('field').offsetTop"
    let whole = Viewer.height - 116 - 100
    #expect(await until { await viewer.number(place) == whole })

    try #require(viewer.page.becomeFirstResponder())
    viewer.page.cover = .init(bottom: 100, keyboard: 300)
    try await viewer.drawn()
    #expect(await viewer.number(place) == whole)
    #expect(viewer.page.scrollView.adjustedContentInset.bottom == 300, "room to scroll the field over it")

    viewer.page.resignFirstResponder()
    viewer.page.cover = .init(bottom: 144, keyboard: 280)
    #expect(await until { await viewer.number(place) == whole - 44 - 280 })
    #expect(viewer.page.scrollView.adjustedContentInset.bottom == 0, "no room left of the field's")
}

/// A picture that is slow to come holds up a page's load, and the page is told of the box all the same.
@MainActor @Test(.timeLimit(.minutes(1))) func aPageStillLoadingKeepsClearOfTheMessageBox() async throws {
    let viewer = Viewer(under: .folded)
    try await viewer.load("", style: "")
    viewer.page.load("<!doctype html><style>#last { position: fixed; bottom: 0 }</style><button id=last>Last</button><img src='https://192.0.2.1/'>",
                     at: ArtifactWebView.origin("test"))
    viewer.page.cover = .open
    #expect(await viewer.shows("last", 144))
}

/// By `env()` a page that asks for the whole screen (`viewport-fit=cover`) keeps clear of its Home indicator, which the
/// viewer has done already.
@MainActor @Test(.timeLimit(.minutes(1))) func aPageClearsTheHomeIndicatorOnce() async throws {
    let viewer = Viewer(under: .folded)
    try await viewer.load("<meta name=viewport content='width=device-width, viewport-fit=cover'><footer></footer>",
                          style: "footer { padding-bottom: env(safe-area-inset-bottom) }")
    // WebKit works out what to say a few frames after the page has loaded.
    for _ in 0..<10 { try await viewer.drawn() }
    #expect(await viewer.number("document.querySelector('footer').offsetHeight") == 0)
}

/// Beside the button the page shows, so what it has there takes taps; WebKit finds nothing where it knows the page covered.
@MainActor @Test(.timeLimit(.minutes(1))) func thePageIsInReachBesideTheButton() async throws {
    let viewer = Viewer(under: .folded)
    try await viewer.load("<div id=rows></div>", style: "#rows { height: 1600px }")
    #expect(await viewer.number("document.elementFromPoint(20, innerHeight - 50)?.id === 'rows' ? 1 : 0") == 1)
}

@MainActor @Test(.timeLimit(.minutes(1))) func aCardsPreviewLeavesItsPageAsItIs() async throws {
    let viewer = Viewer(under: nil)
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
        try inPhoneWindow(ViewBehind(view: page).overlay(alignment: .bottom) {
            ArtifactMessage(botId: "b1", artifact: artifact, drafted: store.hasArtifactDraft(artifact))
        }, on: store, look)
    }

    /// How much of its page's end the whole viewer covers, for the artifact with `card`.
    func covered(card: String?) throws -> CGFloat {
        try inPhoneWindow(viewer(card: card), on: store) { try #require($0.firstArtifactPage?.cover).edges.bottom }
    }

    /// What `look` finds in a phone's window with the whole viewer in `theme`, under a bar as its sheet gives it.
    func shownUnderItsBar<Value>(_ theme: UIUserInterfaceStyle, _ look: (UIWindow) throws -> Value) throws -> Value {
        try inPhoneWindow(NavigationStack { viewer(card: nil) }, on: store, in: theme, look)
    }

    private func viewer(card: String?) -> some View {
        var artifact = artifact
        artifact.entryId = card
        store.artifacts.store(artifact, html: "<p>Report</p>")
        return ArtifactView(target: ArtifactTarget(botId: "b1", id: artifact.id, title: artifact.title))
    }
}

/// What `look` finds in a phone's window with `root` in it.
@MainActor func inPhoneWindow<Value>(_ root: some View, on store: BotStore, in theme: UIUserInterfaceStyle = .unspecified,
                                     _ look: (UIWindow) throws -> Value) rethrows -> Value {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 640))
    window.overrideUserInterfaceStyle = theme
    window.rootViewController = UIHostingController(rootView: root.environment(store))
    window.makeKeyAndVisible()
    defer { window.isHidden = true }
    window.layoutIfNeeded()
    return try look(window)
}

/// A UIKit view for SwiftUI's to lie over, as an artifact's page and a chat's messages are.
struct ViewBehind: UIViewRepresentable {
    let view: UIView
    func makeUIView(context _: Context) -> UIView { view }
    func updateUIView(_: UIView, context _: Context) {}
}

/// A tap beside the folded message button still reaches the page, including at the button's height.
@MainActor @Test func onlyTheMessageButtonTakesTapsAtTheFootOfThePage() async throws {
    let message = try await MessageOverPage()
    let page = UIView()
    message.shown(over: page) { window in
        let center = CGPoint(x: window.bounds.maxX - 38, y: window.bounds.maxY - window.safeAreaInsets.bottom - 38)
        #expect(window.hitTest(center, with: nil) !== page)
        #expect(window.hitTest(CGPoint(x: window.bounds.midX, y: center.y), with: nil) === page)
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

/// One published without a card has nothing a message could reply to: neither the button nor, with a message left unsent,
/// the box lies over its page.
@MainActor @Test func anArtifactWithoutACardTakesNoMessages() async throws {
    let message = try await MessageOverPage()
    #expect(try message.covered(card: "e9") > 0, "the button")
    #expect(try message.covered(card: nil) == 0)
    message.draft = "Add a chart"
    #expect(try message.covered(card: nil) == 0, "a message left unsent")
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

/// An artifact brings its own colors: a white page under the dark theme's white title, a black one under the light theme's
/// black title. The bar's own scroll edge doesn't help there: it only blurs, in the page's color, and at rest shows nothing.
@MainActor @Test(arguments: [UIUserInterfaceStyle.light, .dark], [UIColor.white, .black])
func theTitleReadsOverAPageOfEitherShade(theme: UIUserInterfaceStyle, ground: UIColor) async throws {
    let message = try await MessageOverPage()
    try message.shownUnderItsBar(theme) { window in
        let page = try #require(window.firstArtifactPage)
        for scrolled in [0.0, 300] {
            page.scrollView.contentOffset.y = scrolled - page.scrollView.adjustedContentInset.top
            window.layoutIfNeeded()
            #expect(try window.titleContrast(over: page, in: ground) >= 4.5, "\(scrolled) points down the page")
        }
    }
}

private extension UIWindow {
    /// The least contrast (WCAG's, 1 to 21) the bar's title has with what lies under it: what the viewer has in front of its
    /// page, on `color` in place of the page, which another process draws. The buttons' glass is drawn by yet another, so
    /// they can't be judged here.
    func titleContrast(over page: UIView, in color: UIColor) throws -> Double {
        let bar = try #require(first(UINavigationBar.self)).layer
        let front = page.layer.inFront
        let under = Array(front[..<(try #require(front.firstIndex { $0 === bar }))])
        let (ground, whole) = (luminances(of: under, on: color), luminances(of: under + [bar], on: color))
        func contrast(_ one: Double, _ other: Double) -> Double { (max(one, other) + 0.05) / (min(one, other) + 0.05) }
        // Its core is the ink: the soft edges of its strokes are part ground.
        let title = zip(ground, whole).filter { $0 != $1 }
        let ink = title.flatMap { under, row in zip(under, row).map { (ink: $1, contrast: contrast($0, $1)) } }.max { $0.contrast < $1.contrast }?.ink
        return ink.flatMap { ink in title.map { under, _ in contrast(ink, under[0]) }.min() } ?? 1
    }

    /// What `layers` draw on `color` at the window's top, between the bar's two buttons: the luminance of each pixel, by rows.
    private func luminances(of layers: [CALayer], on color: UIColor) -> [[Double]] {
        let (scale, button) = (2.0, 72.0)
        let (width, height) = (Int((bounds.width - 2 * button) * scale), Int(200 * scale))
        let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
        context.setFillColor(color.cgColor)
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        // UIKit counts from the top.
        context.concatenate(CGAffineTransform(a: scale, b: 0, c: 0, d: -scale, tx: -button * scale, ty: CGFloat(height)))
        for layer in layers {
            context.saveGState()
            let origin = layer.convert(CGPoint.zero, to: self.layer)
            context.translateBy(x: origin.x, y: origin.y)
            layer.render(in: context)
            context.restoreGState()
        }
        let pixels = UnsafeRawBufferPointer(start: context.data, count: width * height * 4)
        func light(_ byte: Int) -> Double {
            let part = Double(pixels[byte]) / 255
            return part <= 0.04045 ? part / 12.92 : pow((part + 0.055) / 1.055, 2.4)
        }
        return (0..<height).map { row in
            (0..<width).map { column in
                let at = (row * width + column) * 4
                return 0.2126 * light(at) + 0.7152 * light(at + 1) + 0.0722 * light(at + 2)
            }
        }
    }
}

private extension CALayer {
    /// What lies in front of it in its window, back to front.
    var inFront: [CALayer] {
        guard let superlayer else { return [] }
        return (superlayer.sublayers ?? []).drop { $0 !== self }.dropFirst() + superlayer.inFront
    }
}

private extension UIView {
    var firstArtifactPage: ArtifactPage? { first(ArtifactPage.self) }
}

extension UIView {
    func first<Kind: UIView>(_ kind: Kind.Type) -> Kind? {
        (self as? Kind) ?? subviews.lazy.compactMap { $0.first(kind) }.first
    }
}
