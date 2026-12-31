import SwiftUI
import Testing
import UIKit
@testable import CodyncKit
@testable import CodyncUI

/// What stands at the right of a thread's bar, the fewest buttons first.
private enum BarButtons: String, CaseIterable, Sendable {
    /// Its pull request, the usage ring and ⋯.
    case pull
    /// Its plan, the ring and ⋯.
    case plan
    /// Its pull request, Try again, the ring and ⋯.
    case failed
    /// Its pull request, its plan, the ring and ⋯.
    case planWithPull

    /// The thread as its computer says it, called `name`.
    func thread(_ name: String) -> String {
        let pull = #","pr":\#(BarButtons.pullRequest)"#
        let ring = #""plan":{"id":"seven_day","label":"Weekly","percent":47,"level":"low","resetsAt":1782031260000}"#
        let plan = #","kind":"plan","planOpen":true,"planDoc":{"version":3,"title":"A plan","savedAt":1781688240000}"#
        let extra = switch self {
        case .pull: pull
        case .plan: plan
        case .failed: pull
        case .planWithPull: pull + plan
        }
        let status = self == .failed ? "failed" : "done"
        return #"{"id":"t","title":"\#(name)","status":"\#(status)","thread":"th","talk":true,"startedAt":1781688180000,"endedAt":1781688420000,\#(ring)\#(extra)}"#
    }

    static let pullRequest = #"{"number":1204,"url":"https://example.com/pace/pull/1204","state":"open","checks":"passing","review":"approved"}"#
}

/// The pages a phone has open over its list of threads.
@MainActor @Observable private final class Way {
    /// The thread's.
    var thread = false
    /// Another one over it.
    var another = false

    var count: Int { (thread ? 1 : 0) + (another ? 1 : 0) }
}

/// The Threads tab as the app has it: a thread's page takes the place of the list's bar and of the tabs.
private struct Pages: View {
    @Bindable var way: Way
    let task: WorkTask

    var body: some View {
        TabView {
            Tab("Threads", systemImage: "checklist") {
                NavigationStack {
                    Color.clear
                        .navigationDestination(isPresented: $way.thread) {
                            ThreadChatView(botId: "b1", task: task)
                                .toolbar(.hidden, for: .tabBar)
                                .navigationDestination(isPresented: $way.another) { Color.clear }
                        }
                        .navigationBarTitleDisplayMode(.inline)
                        .toolbar {
                            ToolbarItem(placement: .topBarLeading) { Button("Account", systemImage: "person.crop.circle") {} }
                            ToolbarItem(placement: .principal) { Text(verbatim: "Threads").font(.body.weight(.semibold)) }
                            ToolbarItemGroup(placement: .topBarTrailing) {
                                Button("Filter", systemImage: "line.3.horizontal.decrease") {}
                                Button("Search", systemImage: "magnifyingglass") {}
                                Button("New thread", systemImage: "plus") {}
                            }
                        }
                }
            }
        }
    }
}

/// A thread's page in a phone's window, opened from a list and read from what it draws.
@MainActor private final class ThreadPage {
    private let remote = FakeRemote(.ready(.direct))
    private let window: UIWindow
    private let store: BotStore
    private let suite: String
    private let way = Way()
    private var buttons: BarButtons
    private var rev: Int64 = 0

    init(_ buttons: BarButtons, width: CGFloat, textSize: UIContentSizeCategory = .large, name: String = "A thread") async throws {
        self.buttons = buttons
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: width, height: 700))
        window.traitOverrides.preferredContentSizeCategory = textSize
        let (storage, suite) = context()
        self.suite = suite
        store = BotStore(computer: randomComputer("Mac"), storage: storage) { [remote] _ in remote }
        await remote.setAnswer("threadEntries", #"{"entries":[]}"#)
        store.setActive(true)
        #expect(await until { await self.remote.subscribed })
        try await call(name)
        let task = try #require(store.bot("b1")?.work.first)
        window.rootViewController = UIHostingController(rootView: Pages(way: way, task: task).environment(store))
        window.makeKeyAndVisible()
        await arrive()
    }

    func close() {
        window.isHidden = true
        store.retire()
        UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
    }

    /// The computer gives the thread another set of buttons.
    func show(_ buttons: BarButtons) async throws {
        self.buttons = buttons
        try await call("A thread")
    }

    /// The computer calls the thread something else.
    func call(_ name: String) async throws {
        await remote.setAnswer("refreshThreadPr", buttons == .plan ? "{}" : #"{"pr":\#(BarButtons.pullRequest)}"#)
        rev += 1
        await remote.emit(#"{"type":"bot","bot":{"id":"b1","name":"Scout","rev":\#(rev),"work":[\#(buttons.thread(name))]}}"#)
        let sent = rev
        let arrived = await until { self.store.bot("b1")?.rev == sent }
        #expect(arrived)
    }

    /// The system bar with Back and the buttons.
    var bar: CGRect {
        guard let bar = window.first(UINavigationBar.self) else { return .null }
        return bar.convert(bar.bounds, to: nil)
    }

    /// Opens the thread from the list, or shows it again.
    func open() async { await turn { ($0.thread, $0.another) = (true, false) } }

    /// Another page over the thread's.
    func openAnother() async { await turn { $0.another = true } }

    private static let names = ["Offline sync for two devices", "Keyboard focus in the editor"]

    /// Where the name stands: all that changes in the picture as the thread is called something else, nil where that
    /// is nothing.
    func name() async throws -> CGRect? {
        var pictures: [Picture] = []
        for name in Self.names {
            try await call(name)
            pictures.append(await settled())
        }
        return pictures[0].difference(from: pictures[1])
    }

    /// Where the name stands in a thread just opened from the list, and the bar over it.
    static func name(beside buttons: BarButtons, width: CGFloat, textSize: UIContentSizeCategory) async throws -> (name: CGRect?, bar: CGRect) {
        let one = try await ThreadPage(buttons, width: width, textSize: textSize, name: names[0])
        let other = try await ThreadPage(buttons, width: width, textSize: textSize, name: names[1])
        defer { one.close(); other.close() }
        (one.way.thread, other.way.thread) = (true, true)
        await one.arrive()
        await other.arrive()
        let pictures = (await one.settled(), await other.settled())
        return (pictures.0.difference(from: pictures.1), one.bar)
    }

    private func turn(_ change: (Way) -> Void) async {
        change(way)
        try? await Task.sleep(for: .milliseconds(50))
        await arrive()
    }

    /// The page in front has come, or the one over it has gone.
    private func arrive() async {
        let arrived = await until {
            guard let pages = self.window.rootViewController?.first(UINavigationController.self) else { return false }
            return pages.viewControllers.count == self.way.count + 1 && pages.transitionCoordinator == nil
        }
        #expect(arrived)
    }

    /// The page once it stopped changing.
    private func settled() async -> Picture {
        var last = Picture(of: window)
        var same = 0
        for _ in 0..<60 where same < 3 {
            try? await Task.sleep(for: .milliseconds(50))
            let next = Picture(of: window)
            same = next.pixels == last.pixels ? same + 1 : 0
            last = next
        }
        return last
    }
}

private extension UIViewController {
    func first<Found: UIViewController>(_ kind: Found.Type) -> Found? {
        self as? Found ?? children.lazy.compactMap { $0.first(kind) }.first
    }
}

private extension UIView {
    func first<Found: UIView>(_ kind: Found.Type) -> Found? {
        self as? Found ?? subviews.lazy.compactMap { $0.first(kind) }.first
    }
}

/// A window's pixels in greys, one a point. The words are in its layers; the glass is not, and has no part in this.
@MainActor private struct Picture {
    let width: Int
    let pixels: [UInt8]

    init(of window: UIWindow) {
        let size = window.bounds.size
        var pixels = [UInt8](repeating: 255, count: Int(size.width) * Int(size.height))
        pixels.withUnsafeMutableBytes { bytes in
            guard let context = CGContext(data: bytes.baseAddress, width: Int(size.width), height: Int(size.height), bitsPerComponent: 8,
                                          bytesPerRow: Int(size.width), space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
            else { return }
            context.translateBy(x: 0, y: size.height)
            context.scaleBy(x: 1, y: -1)
            window.layer.render(in: context)
        }
        width = Int(size.width)
        self.pixels = pixels
    }

    /// The smallest frame around the rows of points that differ, nil where none does. A few points alone are a button that
    /// lies half a point elsewhere.
    func difference(from other: Picture) -> CGRect? {
        var found = CGRect.null
        for row in stride(from: 0, to: pixels.count, by: width) {
            let differing = (0..<width).filter { abs(Int(pixels[row + $0]) - Int(other.pixels[row + $0])) > 24 }
            guard differing.count > 8, let first = differing.first, let last = differing.last else { continue }
            found = found.union(CGRect(x: first, y: row / width, width: last - first + 1, height: 1))
        }
        return found.isNull ? nil : found
    }
}

/// A thread is told by its name, on every phone and beside every set of buttons its bar can have.
@MainActor @Suite(.serialized) struct ThreadNameTests {
    @Test(arguments: [
        (BarButtons.failed, 375.0, UIContentSizeCategory.large),
        (.planWithPull, 375, .large),
        (.planWithPull, 402, .large),
        (.failed, 375, .accessibilityExtraExtraExtraLarge),
        (.planWithPull, 375, .accessibilityExtraExtraExtraLarge),
        (.planWithPull, 402, .accessibilityExtraExtraExtraLarge),
        // The narrowest: a small phone with its display zoomed.
        (.pull, 320, .large),
        (.planWithPull, 320, .accessibilityExtraExtraExtraLarge),
    ])
    private func standsUnderABarWithoutRoomForIt(_ buttons: BarButtons, width: CGFloat, textSize: UIContentSizeCategory) async throws {
        let page = try await ThreadPage.name(beside: buttons, width: width, textSize: textSize)
        let name = try #require(page.name, "the name is nowhere")
        #expect(name.minY >= page.bar.maxY)
        #expect(name.width > 180, "whole, or nearly")
        #expect(name.maxX <= width)
    }

    @Test(arguments: [
        (BarButtons.pull, 375.0, UIContentSizeCategory.large),
        (.plan, 375, .large),
        (.failed, 402, .large),
        (.planWithPull, 440, .large),
        (.pull, 375, .accessibilityExtraExtraExtraLarge),
        (.plan, 375, .accessibilityExtraExtraExtraLarge),
        (.failed, 402, .accessibilityExtraExtraExtraLarge),
        (.planWithPull, 440, .accessibilityExtraExtraExtraLarge),
    ])
    private func staysInABarWithRoomForIt(_ buttons: BarButtons, width: CGFloat, textSize: UIContentSizeCategory) async throws {
        let page = try await ThreadPage.name(beside: buttons, width: width, textSize: textSize)
        let name = try #require(page.name, "the name is nowhere")
        #expect(page.bar.contains(name))
    }

    @Test func staysAsAPullRequestArrivesBesideIt() async throws {
        let page = try await ThreadPage(.plan, width: 440)
        defer { page.close() }
        await page.open()
        try await page.show(.planWithPull)
        #expect(page.bar.contains(try #require(try await page.name())))
    }

    @Test func movesAsAPullRequestTakesItsRoomAndGivesItBack() async throws {
        let page = try await ThreadPage(.plan, width: 402)
        defer { page.close() }
        await page.open()
        #expect(page.bar.contains(try #require(try await page.name())))
        try await page.show(.planWithPull)
        let under = try #require(try await page.name(), "the name is nowhere")
        #expect(under.minY >= page.bar.maxY)
        try await page.show(.plan)
        #expect(page.bar.contains(try #require(try await page.name())))
    }

    @Test func isInItsPlaceAfterItsRoomChangedUnderAnotherPage() async throws {
        let page = try await ThreadPage(.plan, width: 402)
        defer { page.close() }
        await page.open()
        await page.openAnother()
        try await page.show(.planWithPull)
        await page.open()
        let under = try #require(try await page.name(), "the name is nowhere")
        #expect(under.minY >= page.bar.maxY)
        await page.openAnother()
        try await page.show(.plan)
        await page.open()
        #expect(page.bar.contains(try #require(try await page.name())))
    }
}
