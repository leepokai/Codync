import Foundation
import SwiftUI
import Testing
@testable import CodyncUI

@MainActor @Test func markdownStrongKeepsItsFontAndNestedStyles() throws {
    let text = MarkdownText.inline("**粗体** and **bold *italic* `code`**")
    #expect(String(text.characters) == "粗体 and bold italic code")
    #expect(text.runs.contains { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true })
    #expect(text.runs.contains { $0.inlinePresentationIntent?.contains([.stronglyEmphasized, .emphasized]) == true })
    #expect(text.runs.contains { $0.inlinePresentationIntent?.contains([.stronglyEmphasized, .code]) == true })
    // Check SwiftUI actually selects the bold font, rather than only removing markers.
    func pixels(_ label: Text) throws -> Data {
        let image = try #require(ImageRenderer(content: label.font(.body)).cgImage)
        return try #require(image.dataProvider?.data) as Data
    }
    for (source, label) in [("**粗体**", "粗体"), ("**粗体 **", "粗体 ")] {
        let expected = try pixels(Text(label).bold())
        let regular = try pixels(Text(label))
        let image = try pixels(Text(MarkdownText.inline(source)))
        #expect(image == expected)
        #expect(image != regular)
    }
}

@MainActor @Test(arguments: [
    ("**失败能恢复：**忙、拒接", "失败能恢复：忙、拒接", "失败能恢复："),
    ("**异常不重复拨号： **超时、只回 `202 Accepted`", "异常不重复拨号： 超时、只回 202 Accepted", "异常不重复拨号： "),
    ("**建议先联调三个场景。**这三项通过后继续。", "建议先联调三个场景。这三项通过后继续。", "建议先联调三个场景。"),
    ("**标签:**正文", "标签:正文", "标签:"),
    ("**word **tail", "word tail", "word "),
    ("**标签 *重点*：**正文", "标签 重点：正文", "标签 重点："),
    ("[**标签：**正文](https://example.com)", "标签：正文", "标签："),
    ("**`code` 标签：**正文", "code 标签：正文", "code 标签："),
    ("**`.env` 裡的 key 逐一判斷**", ".env 裡的 key 逐一判斷", ".env 裡的 key 逐一判斷"),
    ("第一行\n**标签：**正文", "第一行\n标签：正文", "标签："),
    ("**运行 `npm test`**即可", "运行 npm test即可", "运行 npm test"),
    ("**C++**是语言", "C++是语言", "C++"),
])
func markdownStrongRecoversReplyBoundaries(example: (String, String, String)) {
    let (source, expected, bold) = example
    let text = MarkdownText.inline(source)
    #expect(String(text.characters) == expected)
    let emphasized = text.runs.filter { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true }
        .map { String(text[$0.range].characters) }.joined()
    #expect(emphasized == bold)
}

@MainActor @Test func markdownStrongRecoversListsHeadingsQuotesAndTables() {
    let blocks = MarkdownBlocks.parse("""
    # **标题：**检查
    - **失败能恢复： **忙、拒接
      - **路由正确：**不回环
    > **结果：**成功
    | **字段：**名称 | 状态 |
    |---|---|
    | **值：**结果 | 完成 |
    ```text
    **保留： **代码
    ```
    """)
    #expect(blocks.contains(.code("**保留： **代码", language: "text")))
    for block in blocks {
        let source: String
        switch block {
        case let .heading(text, _), let .bullet(text, _, _), let .quote(text): source = text
        case let .table(header, rows): source = (header + rows.flatMap { $0 }).joined(separator: " ")
        default: continue
        }
        let text = MarkdownText.inline(source)
        #expect(!String(text.characters).contains("**"))
        #expect(text.runs.contains { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true })
    }
}

@Test(arguments: [
    #"`**代码： **`"#, #"``**代码： ** `内层` ``"#,
    #"\*\*保留： \*\*"#, #"\**保留： **"#,
    "** incomplete", "**未闭合：", "**空行：\n**下一行", "***嵌套***", "2 ** 3 ** 4",
    "[链接](https://example.com/**path:**tail)",
    "[**开始：](https://example.com)[结束：**](https://example.com)",
    "{**a, **b}", "call f(**kwargs) and g(**opts)", "x = a**(b)**c",
])
func markdownStrongPreservesCodeEscapesAndUnrelatedSyntax(source: String) throws {
    let expected = try AttributedString(markdown: source, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))
    let actual = MarkdownInline.parse(source)
    #expect(actual == expected)
}

@MainActor @Test func markdownStrongDoesNotLeakIntoFollowingTextOrReuseEarlierResults() {
    let first = MarkdownText.inline("**标签：**正文，**结论： **结束")
    #expect(String(first.characters) == "标签：正文，结论： 结束")
    #expect(first.runs.filter { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true }
        .map { String(first[$0.range].characters) }.joined() == "标签：结论： ")
    #expect(String(MarkdownText.inline("**标签：").characters) == "**标签：")
    #expect(String(MarkdownText.inline("**标签：**正文").characters) == "标签：正文")
}

@MainActor @Test func onlyWebAndMailLinksStayLinks() {
    // #779: a path on the computer can't open on the phone, so its label is plain text.
    let text = MarkdownText.inline("[web](https://codync.dev) [mail](mailto:a@b.c) [report](/Users/me/report.md) [rel](report.md)")
    let links = text.runs.compactMap { run in run.link.map { (String(text[run.range].characters), $0.absoluteString) } }
    #expect(links.map(\.0) == ["web", "mail"])
    #expect(text.runs.filter { $0.underlineStyle != nil }.map { String(text[$0.range].characters) } == ["web", "mail"])
}

/// Android's commonmark-java: a link reference definition counts only with balanced parentheses in its destination.
@MainActor @Test(arguments: [
    ("[a]: https://x.dev/p()\n[a]", "a", ["https://x.dev/p()"]),
    ("[a]: https://x.dev/p(\n[a]", "[a]: https://x.dev/p(\n[a]", []),
    ("[a]: https://x.dev/p)\n[a]", "[a]: https://x.dev/p)\n[a]", []),
    ("[a]: https://x.dev/p\\(\n[a]", "a", ["https://x.dev/p("]),
    ("[a]: <https://x.dev/p(>\n[a]", "a", ["https://x.dev/p("]),
    ("[a]: https://x.dev/p(\n[b]: https://x.dev/q\n[b]", "[a]: https://x.dev/p(\n[b]: https://x.dev/q\n[b]", []),
    ("[b]: https://x.dev/q\n[a]: https://x.dev/p(\n[b]", "[a]: https://x.dev/p(\nb", ["https://x.dev/q"]),
])
func linkReferencesNeedBalancedParentheses(example: (String, String, [String])) {
    let text = MarkdownText.inline(example.0)
    #expect(String(text.characters) == example.1)
    // A bare URL left as text is still autolinked; only labels count here.
    let labelled = text.runs.compactMap { run in run.link.map { (String(text[run.range].characters), $0.absoluteString) } }
        .filter { $0.0 != $0.1 }.map(\.1)
    #expect(labelled == example.2)
}
