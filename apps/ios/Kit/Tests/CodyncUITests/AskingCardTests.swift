import SwiftUI
import Testing
import UIKit
@testable import CodyncKit
@testable import CodyncUI

/// The cards that ask in the chat read as one family: a choice, an approval and another computer's request are equally
/// wide.
@MainActor @Suite struct AskingCardTests {
    /// How wide each comes out where the chat has `room`, with what it leaves free at its far edge.
    private func widths(in room: CGFloat, text: DynamicTypeSize = .large) throws -> [CGFloat] {
        func entry(_ data: String) throws -> Entry {
            let data = try JSONDecoder().decode(EntryData.self, from: Data(data.utf8))
            return Entry(id: "e", seq: 1, botId: "b1", rev: 1, kind: "permission", turn: 1, data: data, createdAt: 0, updatedAt: 0)
        }
        func width(_ card: some View) -> CGFloat {
            UIHostingController(rootView: card.dynamicTypeSize(text)).sizeThatFits(in: CGSize(width: room, height: 2000)).width
        }
        let choice = try entry(#"{"decision": true, "status": "pending", "question": "Which way?", "choices": ["Left", "Right"]}"#)
        let approval = try entry(#"""
        {"status": "pending", "title": "npm test", "options": [{"optionId": "yes", "name": "Yes", "kind": "allow_once"}]}
        """#)
        let grant = try entry(#"""
        {"status": "pending", "title": "lead asks to use this computer", "actionKind": "remoteGrant",
         "options": [{"optionId": "yes", "name": "Allow", "kind": "allow_once"}]}
        """#)
        return [
            width(DecisionCard(entry: choice, respond: { _ in }, reply: { _ in }, sendNow: {})),
            width(PermissionCard(entry: approval, hostName: "Mac", respond: { _ in })),
            width(PermissionCard(entry: grant, hostName: "Mac", respond: { _ in })),
        ]
    }

    @Test func theyTakeAPhonesWholeChat() throws {
        #expect(try widths(in: 370) == [370, 370, 370])
    }

    @Test func onAnIPadTheyEndAtOneWidthThatGrowsWithTheText() throws {
        #expect(try widths(in: 1000) == [600, 600, 600])
        let larger = try widths(in: 1000, text: .xxxLarge)
        #expect(Set(larger).count == 1 && larger[0] > 700)
    }
}
