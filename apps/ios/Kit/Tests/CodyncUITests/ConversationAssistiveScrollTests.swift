import SwiftUI
import Testing
import UIKit
@testable import CodyncUI

@MainActor @Observable private final class ScrolledChat {
    var count = 40
    /// How tall the newest message is, as a reply that is still being written.
    var newest: CGFloat = 60
    var sent = false
    var following = true
    /// The row of tabs gave way to it.
    var readsBack = false
    /// How often the list took a scroll back.
    var undone = 0
}

private struct ScrolledChatView: View {
    @Bindable var chat: ScrolledChat

    var body: some View {
        ConversationList(rows: (0..<chat.count).map { i in
            ConversationRow("message-\(i)", isUserMessage: chat.sent && i == chat.count - 1) {
                Text("Message \(i)").frame(height: i == chat.count - 1 ? chat.newest : 60)
            }
        }, following: $chat.following, readsBack: $chat.readsBack)
            .environment(\.tabRowRoom, 38)
    }
}

/// How iOS moves the list for VoiceOver, Switch Control or Voice Control, with no finger on it: to a message out of
/// sight with `setContentOffset`, or by a page, which it asks the list about and then animates itself.
private enum AssistiveMove: CaseIterable { case atOnce, animated, page }

/// A chat at its newest message, and the list in it.
@MainActor private struct Shown {
    let chat = ScrolledChat()
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let list: ConversationCollectionView

    init() async throws {
        window.rootViewController = UIHostingController(rootView: ScrolledChatView(chat: chat))
        window.makeKeyAndVisible()
        window.layoutIfNeeded()
        list = try #require(Self.list(in: window))
        list.scrollUndone = { [chat] in chat.undone += 1 }
        try await rests { list.contentOffset.y > 0 && isAtEnd }
    }

    var isAtEnd: Bool { abs(list.contentOffset.y - list.endOffset) < 1 }

    /// iOS moves the list `up` points towards older messages, and it comes to rest.
    func moves(up: CGFloat, by move: AssistiveMove) async throws {
        if move == .page {
            #expect(!list.accessibilityScroll(up > 0 ? .up : .down))
        } else {
            list.setContentOffset(CGPoint(x: 0, y: list.contentOffset.y - up), animated: move == .animated)
        }
        if move != .atOnce {
            // UIKit runs no scroll animation in a test process, which has no window scene: its steps, and its end.
            for _ in 0..<10 {
                list.contentOffset.y -= up / 10
                window.layoutIfNeeded()
            }
            list.delegate?.scrollViewDidEndScrollingAnimation?(list)
        }
        try await rests { chat.following == list.following }
    }

    /// Where the row at the middle of the screen is on it: a reader's place.
    func place() throws -> (row: IndexPath, y: CGFloat) {
        let row = try #require(list.indexPathForItem(at: CGPoint(x: list.bounds.midX, y: list.bounds.midY)))
        return try (row, #require(y(of: row)))
    }

    func y(of row: IndexPath) -> CGFloat? { list.cellForItem(at: row).map { $0.frame.minY - list.contentOffset.y } }

    /// Lays out until `done` holds and the list has stood still for ten looks in a row.
    func rests(_ done: () -> Bool) async throws {
        var (last, still) = (CGFloat.nan, 0)
        for _ in 0..<300 where still < 10 {
            try await Task.sleep(for: .milliseconds(20))
            window.layoutIfNeeded()
            still = done() && list.contentOffset.y == last ? still + 1 : 0
            last = list.contentOffset.y
        }
        #expect(still == 10)
    }

    private static func list(in view: UIView) -> ConversationCollectionView? {
        if let list = view as? ConversationCollectionView { return list }
        return view.subviews.lazy.compactMap { Self.list(in: $0) }.first
    }
}

/// A chat at its newest message took every such move back at the next layout, so older messages were out of reach.
@MainActor @Test(arguments: AssistiveMove.allCases) private func assistiveScrollingUpStaysThereAsMessagesArrive(by move: AssistiveMove) async throws {
    let shown = try await Shown()
    defer { shown.window.isHidden = true }
    try await shown.moves(up: 500, by: move)
    // Less than it moved: rows out of sight are counted taller than they are until they are laid out.
    #expect(shown.list.endOffset - shown.list.contentOffset.y > 300)
    #expect(!shown.chat.following)
    #expect(!shown.chat.readsBack, "the tabs stay where they were heard")

    let place = try shown.place()
    for change in [{ shown.chat.count += 1 }, { shown.chat.newest = 300 }] {
        change()
        try await shown.rests { true }
        #expect(abs(try #require(shown.y(of: place.row)) - place.y) < 1)
    }
    #expect(shown.chat.undone == 0)
}

@MainActor @Test(arguments: AssistiveMove.allCases) private func assistiveScrollingBackDownFollowsAgain(by move: AssistiveMove) async throws {
    let shown = try await Shown()
    defer { shown.window.isHidden = true }
    try await shown.moves(up: 500, by: move)
    try await shown.moves(up: shown.list.contentOffset.y - shown.list.endOffset, by: move)
    #expect(shown.chat.following)
    shown.chat.count += 1
    try await shown.rests { shown.isAtEnd }
    #expect(shown.chat.undone == 0)
}

/// Nothing else about following changed: what the reader sends and Jump to latest bring the chat down, and one never
/// scrolled away stays at its end.
@MainActor @Test(arguments: ["sent", "jump", "untouched"]) func theChatStillGoesToItsNewestMessage(by way: String) async throws {
    let shown = try await Shown()
    defer { shown.window.isHidden = true }
    if way != "untouched" { try await shown.moves(up: 500, by: .animated) }
    switch way {
    case "sent": (shown.chat.sent, shown.chat.count) = (true, 41)
    case "jump": shown.chat.following = true
    default: (shown.chat.count, shown.chat.newest) = (41, 300)
    }
    try await shown.rests { shown.isAtEnd && shown.chat.following }
    #expect(shown.chat.undone == 0)
}

/// A scroll that comes in no way the list knows is still taken back; `chat_scroll_undone` counts it.
@MainActor @Test func aScrollTheChatTakesBackIsCounted() async throws {
    let shown = try await Shown()
    defer { shown.window.isHidden = true }
    shown.list.contentOffset.y -= 500
    try await shown.rests { shown.isAtEnd }
    #expect(shown.chat.undone == 1)
}
