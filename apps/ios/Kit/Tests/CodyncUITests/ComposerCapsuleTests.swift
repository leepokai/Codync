import Observation
import SwiftUI
import Testing
import UIKit
@testable import CodyncKit
@testable import CodyncUI

/// The real message box, since the box and its saved draft follow each other in its view.
@MainActor @Test func backspaceTakesACapsuleOutOfTheBoxAndItsSavedDraft() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(botEvent("b1", name: "Bot", rev: 1))
    #expect(await until { store.bots["b1"] != nil })
    store.setComposerDraft("/new ", for: "b1")

    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 640))
    window.rootViewController = UIHostingController(rootView: Composer(botId: "b1", replyingTo: .constant(nil)).environment(store))
    window.makeKeyAndVisible()
    defer { window.isHidden = true }
    #expect(await until { window.firstTextView?.text == "/new " })
    let field = try #require(window.firstTextView)
    field.becomeFirstResponder()
    field.selectedRange = NSRange(location: field.text.utf16.count, length: 0)

    field.deleteBackward()
    #expect(await until { store.composerDraft(for: "b1") == "/new" }, "the first takes its space")
    let drafts = DraftHistory(of: "b1", in: store)
    field.deleteBackward()
    #expect(await until { field.text.isEmpty && store.composerDraft(for: "b1").isEmpty }, "the second takes the command whole")
    #expect(!drafts.texts.contains("/ne"), "what the key alone left is never saved")
}

/// Every draft a chat had, oldest first, the one it has now left out. Its last one alone proves little: a box and a
/// saved draft that put each other's text back stop on either.
@MainActor private final class DraftHistory {
    private(set) var texts: [String] = []
    private let chat: String
    private let store: BotStore

    init(of chat: String, in store: BotStore) {
        self.chat = chat
        self.store = store
        follow()
    }

    private func follow() {
        // Called as the draft is about to change, on the main actor like every change of the store's.
        withObservationTracking { texts.append(store.composerDraft(for: chat)) } onChange: { [weak self] in
            MainActor.assumeIsolated { self?.follow() }
        }
    }
}
