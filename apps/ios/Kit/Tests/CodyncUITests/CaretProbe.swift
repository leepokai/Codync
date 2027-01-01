import SwiftUI
import Testing
import UIKit
@testable import CodyncUI

/// A probe: who scrolls the text of a message box back, in a test and not in the app. Never committed.
@MainActor struct CaretProbe {
    private let eightLines = (1...8).map { "Line \($0) of what it should do" }.joined(separator: "\n")

    /// A plain field with the keeper, as in the one-file app.
    @Test func plain() async throws {
        let box = PlainBox()
        box.text = eightLines
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 375, height: 500))
        window.rootViewController = UIHostingController(rootView: PlainStage(box: box))
        window.makeKeyAndVisible()
        try await Task.sleep(for: .milliseconds(600))
        guard let field = window.firstTextView else { print("PROBE plain: no field"); return }
        print("PROBE plain became first", field.becomeFirstResponder(), "scene", window.windowScene as Any, "scrolls", field.isScrollEnabled)
        field.selectedRange = NSRange(location: eightLines.utf16.count, length: 0)
        try await Task.sleep(for: .milliseconds(400))
        let watch = Watch(field, "plain")
        say("plain before", field)
        withAnimation(.spring(duration: 0.3, bounce: 0)) { box.height = 90 }
        for step in 1...6 { try await Task.sleep(for: .milliseconds(100)); say("plain +\(step)00", field) }
        field.insertText("x")
        try await Task.sleep(for: .milliseconds(300))
        say("plain a letter typed", field)
        _ = watch
        window.isHidden = true
    }

    @Test func composer() async throws {
        let box = try await ShownBox(bot: "idle", screen: CGSize(width: 375, height: 330))
        await box.becomesRoom(of: ["Scout", "Pacer", "Reviewer"])
        box.draft = eightLines
        box.showChat()
        guard let field = await box.field() else { print("PROBE composer: no field"); return }
        field.becomeFirstResponder()
        field.selectedRange = NSRange(location: eightLines.utf16.count, length: 0)
        try await Task.sleep(for: .milliseconds(600))
        print("PROBE composer scrolls", field.isScrollEnabled, "delegate", type(of: field.delegate as Any), "scene", box.window.windowScene as Any)
        let watch = Watch(field, "composer")
        say("composer before", field)
        field.insertText(" @")
        for step in 1...6 { try await Task.sleep(for: .milliseconds(100)); say("composer +\(step)00", field) }
        print("PROBE composer by hand")
        field.scrollRectToVisible(field.caretRect(for: field.selectedTextRange!.end), animated: false)
        say("composer by hand", field)
        try await Task.sleep(for: .milliseconds(300))
        say("composer after by hand", field)
        field.setContentOffset(CGPoint(x: 0, y: 40), animated: false)
        say("composer offset 40", field)
        try await Task.sleep(for: .milliseconds(300))
        say("composer after offset 40", field)
        field.insertText("x")
        try await Task.sleep(for: .milliseconds(300))
        say("composer a letter typed", field)
        _ = watch
    }

    private func say(_ what: String, _ field: UITextView) {
        let caret = field.caretRect(for: field.selectedTextRange!.end)
        print(String(format: "PROBE %@: height %.1f content %.1f at %.1f caret %.1f…%.1f first %@ scrolls %@", what, field.bounds.height, field.contentSize.height,
                     field.contentOffset.y, caret.minY, caret.maxY, field.isFirstResponder ? "yes" : "no", field.isScrollEnabled ? "yes" : "no"))
    }
}

/// Prints each new place the text is scrolled to, and who asked for it.
@MainActor private final class Watch {
    private var seen: NSKeyValueObservation?
    private var count = 0
    init(_ field: UITextView, _ name: String) {
        seen = field.observe(\.contentOffset, options: [.old, .new]) { [weak self] _, change in
            guard let old = change.oldValue, let new = change.newValue, old != new else { return }
            MainActor.assumeIsolated {
                guard let self, self.count < 14 else { return }
                self.count += 1
                let who = Thread.callStackSymbols.dropFirst(2).prefix(26).map { line in
                    line.split(separator: " ", omittingEmptySubsequences: true).dropFirst(3).prefix(6).joined(separator: " ").prefix(90)
                }.filter { !$0.contains("NSKeyValue") && !$0.contains("$s10Foundation") }
                print("PROBE WHO \(name) \(old.y) -> \(new.y):", who.joined(separator: " | "))
            }
        }
    }
}

@Observable @MainActor private final class PlainBox {
    var height: CGFloat = 220
    var text = ""
}

private struct PlainStage: View {
    @Bindable var box: PlainBox

    var body: some View {
        Color.clear.safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(spacing: 4) {
                TextField("Ask", text: $box.text, axis: .vertical).lineLimit(1...8).font(.body).textFieldStyle(.plain).keepsCaretInView()
                Color.blue.frame(height: 34)
            }
            .frame(maxHeight: box.height)
        }
    }
}
