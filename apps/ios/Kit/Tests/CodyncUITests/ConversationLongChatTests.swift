import SwiftUI
import Testing
import UIKit
@testable import CodyncUI

@MainActor @Observable private final class LongChat {
    var count = 500
    var height: CGFloat = 700
}

private struct LongChatView: View {
    let chat: LongChat
    @State private var following = true

    var body: some View {
        let rows = (0..<chat.count).map { i in
            ConversationRow("row-\(i)") { Text("Message \(i): " + String(repeating: "word ", count: i % 40)) }
        }
        ConversationList(rows: rows, following: $following)
            .frame(height: chat.height)
    }
}

/// A long chat as the keyboard goes up and down while replies arrive: each update, carried by an animation, resizes
/// the list and adds a row. It used to trap in UIKit's layout or hang (PostHog AppHang under `Coordinator.update`).
@MainActor @Test func aLongChatTakesAnimatedResizesAndNewRowsQuickly() throws {
    let chat = LongChat()
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    window.rootViewController = UIHostingController(rootView: LongChatView(chat: chat))
    window.makeKeyAndVisible()
    defer { window.isHidden = true }
    window.layoutIfNeeded()
    let container = try #require(conversationContainer(in: window))

    var slowest: Duration = .zero
    for step in 0..<20 {
        let start = ContinuousClock.now
        withAnimation(.easeOut(duration: 0.25)) {
            chat.height = step.isMultiple(of: 2) ? 400 : 700
            chat.count += 1
        }
        window.rootViewController?.view.setNeedsLayout()
        window.layoutIfNeeded()
        slowest = max(slowest, ContinuousClock.now - start)
        // Each step must have reached the list, or the loop times nothing.
        #expect(container.size.height == chat.height, "step \(step)")
        #expect(container.list.numberOfItems(inSection: 0) == chat.count, "step \(step)")
    }
    #expect(slowest < .milliseconds(500), "slowest update took \(slowest)")
}

@MainActor private func conversationContainer(in view: UIView) -> ConversationContainer? {
    if let container = view as? ConversationContainer { return container }
    return view.subviews.lazy.compactMap { conversationContainer(in: $0) }.first
}
