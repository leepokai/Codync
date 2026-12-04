import Foundation
import ImageIO
import SwiftUI
import Testing
import UniformTypeIdentifiers
@testable import CodyncUI

/// An opt-in, synthetic component render. No account, host, or conversation data is needed.
@MainActor @Test func renderMarkdownStrongExamples() throws {
    guard let directory = ProcessInfo.processInfo.environment["CODYNC_MARKDOWN_RENDER_DIR"] else { return }
    let lines = [
        "**失败可恢复： **暂时繁忙时保留任务，稍后重试。",
        "**异常不重复：**超时后先查询状态。",
        "**边界保留： **`202 Accepted` 仅表示受理。",
        "**建议先验证三个场景。**这三项通过后继续。",
        "`**代码保持原样： **`",
        #"\*\*转义标记保持原样\*\*"#,
    ]
    let source = lines.prefix(3).map { "- " + $0 }.joined(separator: "\n") + "\n\n"
        + lines.dropFirst(3).joined(separator: "\n\n")
    let content = VStack(alignment: .leading, spacing: 16) {
        Text("Markdown strong · synthetic example").font(.title3.bold())
        HStack(alignment: .top, spacing: 24) {
            VStack(alignment: .leading, spacing: 12) {
                Text("Before · Foundation inline").font(.headline)
                ForEach(Array(lines.enumerated()), id: \.offset) { index, line in
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        if index < 3 { Text("•").foregroundStyle(.secondary) }
                        Text((try? AttributedString(markdown: line, options: .init(
                            interpretedSyntax: .inlineOnlyPreservingWhitespace
                        ))) ?? AttributedString(line))
                    }
                }
            }.frame(width: 330, alignment: .leading)
            VStack(alignment: .leading, spacing: 12) {
                Text("After · MarkdownText").font(.headline)
                MarkdownText(source)
            }.frame(width: 330, alignment: .leading)
        }
    }
    .font(.body)
    .foregroundStyle(.black)
    .padding(24)
    .background(.white)
    .environment(\.colorScheme, .light)
    let renderer = ImageRenderer(content: content)
    renderer.scale = 2
    let image = try #require(renderer.cgImage)
    let url = URL(fileURLWithPath: directory).appendingPathComponent("markdown-strong-synthetic.png")
    let destination = try #require(CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil))
    CGImageDestinationAddImage(destination, image, nil)
    #expect(CGImageDestinationFinalize(destination))
}
