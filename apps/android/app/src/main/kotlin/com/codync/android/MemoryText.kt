package com.codync.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import com.codync.android.core.memoryPointer
import com.codync.android.design.*

/**
 * A memory file as it is, headings bold (iOS `MemoryText`). The `→ note.md` ending a line opens that note when it's one
 * of [notes]; a tap anywhere else edits ([edit] null: the host takes no edits).
 */
@Composable internal fun MemoryText(content: String, notes: Set<String> = emptySet(), openNote: (String) -> Unit = {}, edit: (() -> Unit)?) {
    val link = TextLinkStyles(SpanStyle(color = Palette.secondary, textDecoration = TextDecoration.Underline))
    val text = buildAnnotatedString {
        content.trim('\n').lines().forEachIndexed { index, line ->
            if (index > 0) append('\n')
            val path = memoryPointer(line)?.takeIf { it in notes }
            when {
                line.startsWith("#") -> withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { append(line) }
                path != null -> {
                    val at = line.lastIndexOf(path)
                    append(line.substring(0, at))
                    withLink(LinkAnnotation.Clickable(path, link) { openNote(path) }) { append(path) }
                    append(line.substring(at + path.length))
                }
                else -> append(line)
            }
        }
    }
    Text(text, Modifier.fillMaxWidth().clickable(interactionSource = null, indication = null, enabled = edit != null,
        onClickLabel = tr("Edit")) { edit?.invoke() },
        style = Type.footnote.copy(fontFamily = FontFamily.Monospace), color = Palette.text)
}
