import SwiftUI
import Testing
import UIKit
@testable import CodyncUI

@MainActor @Observable private final class PagedChat {
    var messages: Int
    var mayHaveEarlier = true
    var following = true
    var asked = 0

    init(messages: Int) { self.messages = messages }
}

private struct PagedChatView: View {
    @Bindable var chat: PagedChat

    var body: some View {
        let earlier = chat.mayHaveEarlier ? [ConversationRow("earlier") {
            EarlierRow(scrolledTo: !chat.following).onAppear { chat.asked += 1 }
        }] : []
        ConversationList(rows: earlier + (0..<chat.messages).map { i in
            ConversationRow("message-\(i)") { Text("Message \(i)").frame(height: 60) }
        }, following: $chat.following)
    }
}

/// A chat as it opens, its computer not having said yet whether there are earlier messages.
@MainActor private struct Opened {
    let chat: PagedChat
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let list: ConversationCollectionView

    init(messages: Int) async throws {
        chat = PagedChat(messages: messages)
        window.rootViewController = UIHostingController(rootView: PagedChatView(chat: chat))
        window.makeKeyAndVisible()
        window.layoutIfNeeded()
        list = try #require(Self.list(in: window))
        try await rests { true }
    }

    /// Where the newest `count` messages are on screen, oldest first.
    func places(newest count: Int) -> [CGFloat] {
        let rows = list.numberOfItems(inSection: 0)
        return (rows - count..<rows).compactMap { list.cellForItem(at: IndexPath(item: $0, section: 0)) }.map { $0.convert(CGPoint.zero, to: nil).y }
    }

    var earlier: UICollectionViewCell? { list.cellForItem(at: IndexPath(item: 0, section: 0)) }

    /// Lays out until `done` holds and the list has stood still for ten looks in a row.
    func rests(_ done: () -> Bool) async throws {
        var (last, still) = ([CGFloat](), 0)
        for _ in 0..<300 where still < 10 {
            try await Task.sleep(for: .milliseconds(20))
            window.layoutIfNeeded()
            let now = [list.contentOffset.y, list.contentSize.height]
            still = done() && now == last ? still + 1 : 0
            last = now
        }
        #expect(still == 10)
    }

    private static func list(in view: UIView) -> ConversationCollectionView? {
        if let list = view as? ConversationCollectionView { return list }
        return view.subviews.lazy.compactMap { Self.list(in: $0) }.first
    }
}

/// The answer that there are none took the row out, and everything under it went up by its height.
@MainActor @Test func aShortChatStandsStillWhenThereIsNothingEarlier() async throws {
    let opened = try await Opened(messages: 4)
    defer { opened.window.isHidden = true }
    #expect(opened.chat.asked == 1)
    let before = opened.places(newest: 4)
    #expect(before.count == 4)

    opened.chat.mayHaveEarlier = false
    try await opened.rests { opened.list.numberOfItems(inSection: 0) == 4 }
    #expect(opened.places(newest: 4) == before)
}

/// Scrolled up to, it shows that messages load, a chat only just longer than the screen's too.
@MainActor @Test(arguments: [15, 60]) func aReaderWhoScrollsUpSeesThatMessagesLoad(messages: Int) async throws {
    let opened = try await Opened(messages: messages)
    defer { opened.window.isHidden = true }
    opened.chat.following = false
    try await opened.rests { !opened.list.following }
    // Rows are measured as they come into sight, which moves the top.
    for _ in 0..<5 {
        opened.list.contentOffset.y = -opened.list.adjustedContentInset.top
        try await opened.rests { true }
    }
    #expect(try #require(opened.earlier).frame.height == 42)
    #expect(opened.chat.asked >= 1)
}
