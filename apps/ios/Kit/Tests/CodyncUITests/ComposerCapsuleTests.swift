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
    field.deleteBackward()
    #expect(await until { field.text.isEmpty && store.composerDraft(for: "b1").isEmpty }, "the second takes the command whole")
}
