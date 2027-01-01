import SwiftUI
import Testing
import UIKit
@testable import CodyncUI

/// A probe: where a message box and what lies over it stand in a few rooms. Never committed.
@MainActor struct BoxRoomProbe {
    private let eightLines = (1...8).map { "Line \($0) of what it should do" }.joined(separator: "\n")

    @Test func lists() async throws {
        for arranged in ShownBox.Arranged.allCases {
            for height in [330.0, 290.0] {
                let box = try await ShownBox(bot: "idle", screen: CGSize(width: 375, height: height))
                box.arranged = arranged
                await box.becomesRoom(of: ["Scout", "Pacer", "Reviewer"])
                box.draft = eightLines
                box.showChat()
                let found = await box.field()
                guard let field = found else { print("PROBE no field"); continue }
                let first = field.becomeFirstResponder()
                field.selectedRange = NSRange(location: eightLines.utf16.count, length: 0)
                try await Task.sleep(for: .milliseconds(600))
                box.tell("lists \(arranged) \(height) before, first responder \(first) \(field.isFirstResponder)", picture: "lists-\(arranged)-\(Int(height))-1")
                field.insertText(" @")
                try await Task.sleep(for: .milliseconds(1200))
                box.tell("lists \(arranged) \(height) after, draft ends \(box.draft.suffix(4))", picture: "lists-\(arranged)-\(Int(height))-2")
            }
        }
    }

    @Test func waiting() async throws {
        for arranged in ShownBox.Arranged.allCases {
            for height in [250.0, 300.0, 331.0] {
                for count in [0, 7] {
                    let box = try await ShownBox(bot: "working", screen: CGSize(width: 375, height: height))
                    box.arranged = arranged
                    box.draft = eightLines
                    box.showChat(waiting: count, text: .accessibility5)
                    _ = await box.field()
                    try await Task.sleep(for: .milliseconds(600))
                    box.tell("waiting \(count) \(arranged) \(height)", picture: "waiting-\(count)-\(arranged)-\(Int(height))")
                }
            }
        }
    }
}
