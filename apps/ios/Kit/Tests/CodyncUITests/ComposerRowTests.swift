import SwiftUI
import Testing
import UIKit
@testable import CodyncKit
@testable import CodyncUI

/// The row under a message box's text: the microphone with its engine menu, and the one button that stops, calls and sends.
@MainActor struct ComposerRowTests {
    /// A finger on its way to the menu lands on the button beside it if that grows as the reply ends, and starts a call.
    @Test func theDictationKeysStayWhicheverButtonEndsTheRow() async throws {
        let box = try await ShownBox(bot: "working")
        box.showChat()
        let keys = try #require(await box.row(endingIn: .circle)).keys
        func stay(beside button: Row.Button, _ state: Comment) async {
            let row = await box.row(endingIn: button)
            #expect(row?.keys == keys, state)
        }

        await box.bot(is: "idle")
        await stay(beside: .call, "Call, once the reply ended")
        box.draft = "And the tests"
        await stay(beside: .circle, "Send")
        box.draft = ""
        await stay(beside: .call, "Call, the box empty again")
        box.showChat(inCall: true)
        await stay(beside: .circle, "Send, as none can start while a call is on")
    }

    /// The box over an artifact never calls: its Send lies as near the menu as the chat's Call does.
    @Test func aBoxThatNeverCallsKeepsNoRoomForTheCallButton() async throws {
        let box = try await ShownBox(bot: "idle")
        box.showChat()
        let chat = try #require(await box.row(endingIn: .call))
        box.showArtifact(draft: "Add a chart")
        let artifact = try #require(await box.row(endingIn: .circle))
        #expect(artifact.gap == chat.gap)
    }
}

/// A row as it is drawn, in points from the screen's left: the microphone's shape with its menu, and the button's.
private struct Row {
    /// How wide the button is: a circle, or the longer shape that calls.
    enum Button: CGFloat {
        case circle = 34, call = 46
    }

    let keys, button: ClosedRange<CGFloat>

    var gap: CGFloat { button.lowerBound - keys.upperBound }
    var buttonWidth: CGFloat { (button.upperBound - button.lowerBound).rounded() }
}

/// A bot's message box on a phone's screen.
@MainActor private final class ShownBox {
    private let remote = FakeRemote(.ready(.relay))
    private let store: BotStore
    private let suite: String
    private let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 640))
    private var rev: Int64 = 0

    init(bot status: String) async throws {
        let (storage, suite) = context()
        self.suite = suite
        store = BotStore(computer: randomComputer("Mac"), storage: storage) { [remote] _ in remote }
        store.setActive(true)
        #expect(await until { await remote.subscribed })
        await bot(is: status)
    }

    deinit {
        MainActor.assumeIsolated {
            window.isHidden = true
            store.retire()
            UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
        }
    }

    var draft: String {
        get { store.composerDraft(for: "b1") }
        set { store.setComposerDraft(newValue, for: "b1") }
    }

    func bot(is status: String) async {
        rev += 1
        await remote.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":\#(rev),"lastAt":\#(rev),"status":"\#(status)"}}"#)
        #expect(await until { self.store.bots["b1"]?.rev == self.rev })
    }

    func showChat(inCall: Bool = false) {
        show(Composer(botId: "b1", replyingTo: .constant(nil), onCall: inCall ? nil : {}))
    }

    func showArtifact(draft: String) {
        let artifact = Artifact(id: "a1", botId: "b1", title: "Weekly report", size: 1, sha256: "", createdAt: 1, updatedAt: 1, entryId: "e9")
        store.setComposerDraft(draft, for: BotStore.artifactDraftKey(artifact))
        show(ArtifactMessage(botId: "b1", artifact: artifact, drafted: true))
    }

    /// In the same place each time, so a box shown again is the one that was there, changed.
    private func show(_ box: some View) {
        let view = AnyView(box.environment(store))
        if let shown = window.rootViewController as? UIHostingController<AnyView> {
            shown.rootView = view
        } else {
            window.rootViewController = UIHostingController(rootView: view)
            window.makeKeyAndVisible()
        }
    }

    /// The row once `button` ends it, or nil when that never comes.
    func row(endingIn button: Row.Button) async -> Row? {
        await until { self.row?.buttonWidth == button.rawValue } ? row : nil
    }

    private var row: Row? {
        window.layoutIfNeeded()
        // The + is a circle of the same size, at the row's other end.
        let shapes = window.layer.roundShapes(in: window.layer).sorted { $0.lowerBound < $1.lowerBound }.suffix(2)
        return shapes.count == 2 ? Row(keys: shapes.first!, button: shapes.last!) : nil
    }
}

private extension CALayer {
    /// From where to where each shape as round as the row's lies in `window`.
    func roundShapes(in window: CALayer) -> [ClosedRange<CGFloat>] {
        let place = convert(bounds, to: window)
        return (cornerRadius == 17 ? [place.minX...place.maxX] : []) + (sublayers ?? []).flatMap { $0.roundShapes(in: window) }
    }
}
