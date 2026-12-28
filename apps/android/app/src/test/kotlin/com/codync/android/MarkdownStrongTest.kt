package com.codync.android

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class MarkdownStrongTest {
    @Test fun chineseLabelsKeepTheirStrongStyle() {
        for ((source, expected, bold) in listOf(
            Triple("**失败能恢复：**忙、拒接", "失败能恢复：忙、拒接", "失败能恢复："),
            Triple("**异常不重复拨号： **只回 `202 Accepted`", "异常不重复拨号： 只回 202 Accepted", "异常不重复拨号： "),
            Triple("**建议先联调。**这三项通过后继续。", "建议先联调。这三项通过后继续。", "建议先联调。"),
            Triple("**标签 *重点*：**正文", "标签 重点：正文", "标签 重点："),
            Triple("[**标签：**正文](https://example.com)", "标签：正文", "标签："),
            Triple("**标签：**正文，**结论： **结束", "标签：正文，结论： 结束", "标签：结论： "),
            Triple("**Status: **ready", "Status: ready", "Status: "),
            Triple("**标签:**正文", "标签:正文", "标签:"),
            Triple("**word **tail", "word tail", "word "),
            Triple("**`code` 标签：**正文", "code 标签：正文", "code 标签："),
            Triple("**`.env` 裡的 key 逐一判斷**", ".env 裡的 key 逐一判斷", ".env 裡的 key 逐一判斷"),
            Triple("第一行\n**标签：**正文", "第一行\n标签：正文", "标签："),
            Triple("**运行 `npm test`**即可", "运行 npm test即可", "运行 npm test"),
            Triple("**C++**是语言", "C++是语言", "C++"),
        )) {
            val text = inline(source, Color.Gray, null)
            assertEquals(expected, text.text)
            val emphasized = text.spanStyles.filter { it.item.fontWeight == FontWeight.SemiBold }
                .joinToString("") { text.text.substring(it.start, it.end) }
            assertEquals(bold, emphasized)
        }
    }

    @Test fun validStrongKeepsItsFontAndNestedStyles() {
        val text = inline("**粗体** and **bold *italic* `code`**", Color.Gray, null)
        assertEquals("粗体 and bold italic code", text.text)
        assertTrue(text.spanStyles.any { it.start == 0 && it.end == 2 && it.item.fontWeight == FontWeight.SemiBold })
        assertTrue(text.spanStyles.any { it.item.fontStyle == FontStyle.Italic })
        assertTrue(text.spanStyles.any { it.item.fontFamily == FontFamily.Monospace })
    }

    @Test fun codeEscapesLinksAndUnfinishedDelimitersStayLiteral() {
        for ((source, expected) in listOf(
            "`**代码： **`" to "**代码： **",
            "``**代码： ** `内层` ``" to "**代码： ** `内层` ",
            "\\*\\*保留： \\*\\*" to "**保留： **",
            "**未闭合：" to "**未闭合：",
            "**空行：\n**下一行" to "**空行：\n**下一行",
            "2 ** 3 ** 4" to "2 ** 3 ** 4",
            "[链接](https://example.com/**path:**tail)" to "链接",
            "[**开始：](https://example.com)[结束：**](https://example.com)" to "**开始：结束：**",
            "\\**保留： **" to "**保留： **",
            "***嵌套***" to "嵌套",
            "{**a, **b}" to "{**a, **b}",
            "call f(**kwargs) and g(**opts)" to "call f(**kwargs) and g(**opts)",
            "x = a**(b)**c" to "x = a**(b)**c",
        )) assertEquals(expected, inline(source, Color.Gray, null).text)
    }

    @Test fun onlyWebAndMailLinksStayLinks() {
        // #779: a path on the computer can't open on the phone, so its label is plain text.
        val text = inline("[web](HTTPS://codync.dev) [mail](mailto:a@b.c) [report](/Users/me/report.md) [rel](report.md)", Color.Gray, null)
        val links = text.getLinkAnnotations(0, text.length).map { text.text.substring(it.start, it.end) to (it.item as LinkAnnotation.Url).url }
        assertEquals(listOf("web" to "HTTPS://codync.dev", "mail" to "mailto:a@b.c"), links)
    }
}
