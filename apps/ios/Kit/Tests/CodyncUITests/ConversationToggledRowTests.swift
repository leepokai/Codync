import SwiftUI
import Testing
import UIKit
@testable import CodyncUI

/// A conversation whose newest row opens and closes under the reader's finger, as a conclusion shown in place does.
@MainActor @Observable private final class ToggledChat {
    var height: CGFloat = 40
    var following = true
    @ObservationIgnored var willToggle: @MainActor () -> Void = {}

    func toggle(to height: CGFloat) {
        willToggle()
        self.height = height
    }
}

private struct ToggledChatView: View {
    @Bindable var chat: ToggledChat

    var body: some View {
        let messages = (0..<40).map { i in ConversationRow("message-\(i)") { Text("Message \(i)").frame(height: 40) } }
        ConversationList(rows: messages + [ConversationRow("toggled") { ToggledRow(chat: chat) }], following: $chat.following)
    }
}

private struct ToggledRow: View {
    let chat: ToggledChat
    @Environment(\.rowWillToggle) private var rowWillToggle

    var body: some View {
        Color.clear.frame(height: chat.height).onAppear { chat.willToggle = rowWillToggle }
    }
}

@MainActor private struct Shown {
    let chat = ToggledChat()
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let list: ConversationCollectionView

    init() throws {
        window.rootViewController = UIHostingController(rootView: ToggledChatView(chat: chat))
        window.makeKeyAndVisible()
        window.layoutIfNeeded()
        list = try #require(Self.list(in: window))
    }

    var row: CGRect? { list.cellForItem(at: IndexPath(item: 40, section: 0))?.frame }
    var top: CGFloat { list.contentOffset.y + list.adjustedContentInset.top }
    /// How tall a row can be and still show whole.
    var room: CGFloat { (list.bounds.height - list.adjustedContentInset.top - list.adjustedContentInset.bottom).rounded() }

    /// The row is `height` tall, and what follows from it has reached the screen's state.
    func settled(at height: CGFloat) async throws {
        for _ in 0..<100 where row?.height != height || chat.following != list.following {
            try await Task.sleep(for: .milliseconds(20))
            window.layoutIfNeeded()
        }
        #expect(row?.height == height)
    }

    private static func list(in view: UIView) -> ConversationCollectionView? {
        if let list = view as? ConversationCollectionView { return list }
        return view.subviews.lazy.compactMap { Self.list(in: $0) }.first
    }
}

/// Opened at the end of the chat, a long conclusion used to push its own title and capsule off the top, also when it was
/// longer than the room by a line only.
@MainActor @Test(arguments: [12, 700] as [CGFloat]) func whatTheReaderOpensAtTheEndIsReadFromItsStart(longerBy past: CGFloat) async throws {
    let shown = try Shown()
    defer { shown.window.isHidden = true }
    try await shown.settled(at: 40)
    #expect(abs(shown.list.contentOffset.y - shown.list.endOffset) < 1)

    let height = shown.room + past
    shown.chat.toggle(to: height)
    try await shown.settled(at: height)
    #expect(abs(try #require(shown.row).minY - shown.top) < 1)
    #expect(!shown.chat.following)

    // Closed again, the list is back at its end and follows it.
    shown.chat.toggle(to: 40)
    try await shown.settled(at: 40)
    #expect(abs(shown.list.contentOffset.y - shown.list.endOffset) < 1)
    #expect(shown.chat.following)
}

@MainActor @Test func aShortOneOpensWithTheListStillAtItsEnd() async throws {
    let shown = try Shown()
    defer { shown.window.isHidden = true }
    try await shown.settled(at: 40)
    shown.chat.toggle(to: 200)
    try await shown.settled(at: 200)
    #expect(abs(shown.list.contentOffset.y - shown.list.endOffset) < 1)
    #expect(shown.chat.following)
}
