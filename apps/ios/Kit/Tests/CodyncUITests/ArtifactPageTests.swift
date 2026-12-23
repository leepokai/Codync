import SwiftUI
import Testing
import UIKit
import WebKit
@testable import CodyncKit
@testable import CodyncUI

/// An artifact's page in a phone's window, under the viewer's bar and message box.
@MainActor private final class Viewer {
    let page: ArtifactPage
    private let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))

    init(_ body: String, style: String = "", doctype: String = "<!doctype html>", covered: UIEdgeInsets?) async {
        page = ArtifactPage(covered: covered != nil)
        page.covered = covered
        let controller = UIViewController()
        controller.view = page
        window.rootViewController = controller
        window.makeKeyAndVisible()
        let base = "*{box-sizing:border-box}body{margin:0;font:16px sans-serif}button{height:40px}p{height:50px;margin:0}"
        page.loadHTMLString("\(doctype)<html><head><style>\(base)\(style)</style></head><body>\(body)</body></html>",
                            baseURL: ArtifactWebView.origin("test"))
        #expect(await until { await self.number("document.readyState === 'complete' ? innerHeight : 0") == self.shown })
    }

    deinit { MainActor.assumeIsolated { window.isHidden = true } }

    /// How much of the page's window shows between what covers it.
    var shown: Double { 844 - Double((page.covered?.top ?? 0) + (page.covered?.bottom ?? 0)) }

    func number(_ script: String) async -> Double? {
        (try? await page.evaluateJavaScript(script)) as? Double
    }

    /// Where an element ends, in what shows of the page: at most `shown`, or it is under the box.
    func end(of id: String) async -> Double? {
        await number("document.getElementById('\(id)').getBoundingClientRect().bottom")
    }

    func scrollToEnd() async { _ = try? await page.evaluateJavaScript("scrollTo(0, 1e6); 1") }
}

private let folded = UIEdgeInsets(top: 116, left: 0, bottom: 100, right: 0)
private let open = UIEdgeInsets(top: 116, left: 0, bottom: 144, right: 0)
private let rows = String(repeating: "<p>Row</p>", count: 40)

@MainActor @Test(arguments: [
    "",
    // Its content overflows a root as tall as the window.
    "html, body { height: 100% }",
    "body { min-height: 100vh; background: linear-gradient(#ffecd2, #fcb69f) }",
])
func aPagesLastButtonScrollsClearOfTheMessageBox(style: String) async {
    for doctype in ["<!doctype html>", ""] {
        let viewer = await Viewer("\(rows)<button id=last>Last</button>", style: style, doctype: doctype, covered: folded)
        for covered in [folded, open, folded] {
            viewer.page.covered = covered
            #expect(await until {
                await viewer.scrollToEnd()
                return await viewer.end(of: "last") == viewer.shown
            }, "\(doctype)\(style) under \(covered.bottom)")
        }
    }
}

@MainActor @Test(arguments: ["100vh", "100svh", "100dvh", "calc(100vh - 0px)", "100%"])
func aPageAsTallAsItsWindowKeepsItsLastRowInView(height: String) async {
    let viewer = await Viewer("<div id=app><main>\(rows)</main><footer id=foot><button>Save</button></footer></div>",
                              style: "html, body { height: 100%; overflow: hidden } #app { height: \(height); display: flex; flex-direction: column } main { flex: 1; overflow: auto }",
                              covered: folded)
    #expect(await until { await viewer.end(of: "foot") == viewer.shown })
    viewer.page.covered = open
    #expect(await until { await viewer.end(of: "foot") == viewer.shown })
}

@MainActor @Test func whatAPagePinsToItsWindowStaysAboveTheMessageBox() async {
    let viewer = await Viewer("\(rows)<button id=pinned>Save</button>", style: "#pinned { position: fixed; bottom: 0; right: 0 }", covered: folded)
    for covered in [folded, open, folded] {
        viewer.page.covered = covered
        #expect(await until { await viewer.end(of: "pinned") == viewer.shown }, "under \(covered.bottom)")
    }
}

@MainActor @Test func aCardsPreviewLeavesItsPageAsItIs() async {
    let viewer = await Viewer("<div id=app></div>", style: "#app { height: 100vh }", covered: nil)
    #expect(await viewer.end(of: "app") == 844)
    #expect(await viewer.number("document.documentElement.getBoundingClientRect().height") == 844)
}

/// A viewer opens with the page to itself, unless a message about the artifact was left unsent.
@MainActor @Test func aMessageLeftUnsentOpensTheBoxOverItsArtifact() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(botEvent("b1", name: "Bot", rev: 1))
    #expect(await until { store.bots["b1"] != nil })
    let artifact = Artifact(id: "a1", botId: "b1", title: "Weekly report", size: 1, sha256: "", createdAt: 1, updatedAt: 1, entryId: "e9")

    func shownDraft() async throws -> String? {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 640))
        window.rootViewController = UIHostingController(rootView: ArtifactMessage(botId: "b1", artifact: artifact, drafted: store.hasArtifactDraft(artifact))
            .environment(store))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        window.layoutIfNeeded()
        return window.firstTextView?.text
    }
    #expect(try await shownDraft() == nil, "the button")
    store.setComposerDraft("Add a chart", for: BotStore.artifactDraftKey(artifact))
    #expect(try await shownDraft() == "Add a chart")
    store.setComposerDraft(" \n", for: BotStore.artifactDraftKey(artifact))
    #expect(try await shownDraft() == nil, "blank is no message")
}
