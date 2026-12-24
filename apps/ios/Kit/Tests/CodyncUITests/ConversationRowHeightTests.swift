import SwiftUI
import Testing
import UIKit
@testable import CodyncKit
@testable import CodyncUI

@MainActor @Observable private final class ShownRows {
    /// How high each row's words are drawn, by the row's id.
    var heights: [String: CGFloat] = [:]
    var following = true
}

private struct WordsList: View {
    @Bindable var shown: ShownRows
    let texts: [String: String]

    var body: some View {
        ConversationList(rows: texts.keys.sorted().map { id in
            ConversationRow(id) {
                MarkdownText(texts[id] ?? "")
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { shown.heights[id] = $0 }
            }
        }, following: $shown.following)
    }
}

/// The list gives a row the height its words take, but for a rounding error: they must not give up a line for it.
@MainActor @Test func aRowDrawsEveryLineOfItsWords() async throws {
    var texts: [String: String] = [:]
    for lines in 2...9 {
        let code = (1...lines).map { "line \($0)" }.joined(separator: "\n")
        for items in 1...3 {
            // Each kind of block has its own height, so the rows end at many fractions of a pixel.
            texts["\(lines) lines, \(items) items"] = """
            # Title

            A paragraph with **bold words** that is long enough to take more than one line of a phone's screen.

            ## Table

            | Field | Unit |
            | --- | --- |
            | `distance` | km |
            | `time` | seconds |

            ### Code

            ```
            \(code)
            ```

            \(String(repeating: "1. An item.\n", count: items))
            > A quote that is also long enough to take more than one line of a phone's screen.

            ---

            The end.
            """
        }
    }
    let shown = ShownRows()
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 14000))
    window.rootViewController = UIHostingController(rootView: WordsList(shown: shown, texts: texts))
    window.makeKeyAndVisible()
    defer { window.isHidden = true }
    #expect(await until {
        window.layoutIfNeeded()
        return shown.heights.count == texts.count
    })
    for (id, text) in texts {
        let whole = UIHostingController(rootView: MarkdownText(text)).sizeThatFits(in: CGSize(width: 402 - 2 * Space.s16, height: CGFloat.greatestFiniteMagnitude)).height
        let height = try #require(shown.heights[id])
        #expect(abs(height - whole) < 1, "\(id): \(height) of \(whole)")
    }
}
