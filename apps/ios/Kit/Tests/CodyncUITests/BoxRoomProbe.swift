import SwiftUI
import Testing
import UIKit
@testable import CodyncUI

/// A probe: where a message box, its text and the lists over it stand, step by step. Never committed.
@MainActor struct BoxRoomProbe {
    private let eightLines = (1...8).map { "Line \($0) of what it should do" }.joined(separator: "\n")

    @Test func lists() async throws {
        for height in [330.0, 290.0] {
            let box = try await ShownBox(bot: "idle", screen: CGSize(width: 375, height: height))
            await box.becomesRoom(of: ["Scout", "Pacer", "Reviewer"])
            box.draft = eightLines
            box.showChat()
            guard let field = await box.field() else { print("PROBE no field"); continue }
            field.becomeFirstResponder()
            field.selectedRange = NSRange(location: eightLines.utf16.count, length: 0)
            try await Task.sleep(for: .milliseconds(600))
            box.tell("lists \(height) before", picture: "lists-\(Int(height))-1")
            field.insertText(" @")
            for step in 1...6 { try await Task.sleep(for: .milliseconds(100)); box.line("lists \(height) +\(step)00") }
            try await Task.sleep(for: .milliseconds(600))
            box.tell("lists \(height) after", picture: "lists-\(Int(height))-2")
            // Scrolled by a finger it stays there.
            field.setContentOffset(.zero, animated: false)
            try await Task.sleep(for: .milliseconds(400))
            box.line("lists \(height) scrolled to its start")
            field.deleteBackward()
            field.deleteBackward()
            for step in 1...6 { try await Task.sleep(for: .milliseconds(100)); box.line("lists \(height) closed +\(step)00") }
        }
    }

    @Test func grows() async throws {
        let box = try await ShownBox(bot: "idle")
        box.showChat()
        guard let field = await box.field() else { print("PROBE no field"); return }
        field.becomeFirstResponder()
        try await Task.sleep(for: .milliseconds(400))
        for line in 1...10 {
            field.insertText(line == 1 ? "One" : "\nLine \(line)")
            for step in 1...4 { try await Task.sleep(for: .milliseconds(60)); box.line("grows \(line) +\(step * 60)") }
        }
    }

    @Test func waiting() async throws {
        for height in [230.0, 250.0, 300.0] {
            for count in [0, 7] {
                let box = try await ShownBox(bot: "working", screen: CGSize(width: 375, height: height))
                box.draft = eightLines
                box.showChat(waiting: count, text: .accessibility5)
                _ = await box.field()
                try await Task.sleep(for: .milliseconds(600))
                box.tell("waiting \(count) \(height)", picture: "waiting-\(count)-\(Int(height))")
            }
        }
    }
}

@MainActor private extension ShownBox {
    func say(_ rect: CGRect) -> String { String(format: "%.1f…%.1f (%.1f)", rect.minY, rect.maxY, rect.height) }

    func line(_ what: String) {
        guard let field = window.firstTextView else { return print("PROBE \(what): no field") }
        let caret = field.selectedTextRange.map { say(field.convert(field.caretRect(for: $0.end), to: nil)) } ?? "-"
        let keepers = field.subviews.map { "\(type(of: $0))" }.filter { $0.contains("Caret") }.count
        print("PROBE \(what): field \(say(field.convert(field.bounds, to: nil))) content \(field.contentSize.height) at \(field.contentOffset.y) caret \(caret) keepers \(keepers) first \(field.isFirstResponder)")
    }

    func tell(_ what: String, picture: String) {
        line(what)
        print("PROBE    buttons", buttons.map(say).joined(separator: " | "))
        let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in window.drawHierarchy(in: window.bounds, afterScreenUpdates: true) }
        try? FileManager.default.createDirectory(atPath: "/tmp/kit-pictures", withIntermediateDirectories: true)
        try? image.pngData()?.write(to: URL(fileURLWithPath: "/tmp/kit-pictures/\(picture).png"))
    }
}
