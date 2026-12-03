package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.BotDraft
import com.codync.android.core.Compaction
import com.codync.android.core.CompactionTokens
import com.codync.android.design.*
import com.kyant.shapes.Capsule

/** "Summarize long chats": only where Codync summarizes the bot's chat (the host sends a choice). */
internal fun CardRows.compactionRow(bot: Bot?, draft: BotDraft, change: (BotDraft) -> Unit) {
    val choice = draft.compaction ?: return
    row {
        ValueRow("Summarize long chats", detail = "Auto leaves it to the agent, which summarizes once the chat fills up. The others have Codync do it sooner.") {
            CompactionPicker(choice, bot?.compactionTokens, bot?.agentCompactSize) { change(draft.copy(compaction = it)) }
        }
    }
}

/** Where the picker sits: a settings row's pill, or a control at the bottom right of the model panel's card, beside the permissions ([ModeMenu]). */
internal enum class CompactionPlacement { SettingsRow, Panel }

/**
 * The pill and its menu (a bot's settings, the model panel): the three choices, then the sizes the menu lists and one the user types.
 * [own]: the size the agent compacts at by the user's settings, shown as "Default · 400K".
 */
@Composable internal fun CompactionPicker(choice: Compaction, tokens: CompactionTokens?, own: Long?,
    placement: CompactionPlacement = CompactionPlacement.SettingsRow, select: (Compaction) -> Unit) {
    var typing by remember { mutableStateOf(false) }
    val current = when {
        choice is Compaction.Tokens -> choice.label
        choice == Compaction.Off && own != null -> "${tr("Default")} · ${Compaction.sizeLabel(own)}"
        else -> tr(choice.label)
    }
    DropdownMenu({ compactionRows(choice, tokens, select) { typing = true } },
        if (placement == CompactionPlacement.Panel) Modifier.clip(Capsule()) else Modifier, label = "${tr("Summarize long chats")}: $current") {
        when (placement) {
            CompactionPlacement.SettingsRow -> Row(Modifier.outline().pill(Color.Transparent), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(current, Modifier.weight(1f, fill = false), style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Symbol("chevron.down", size = 13.dp, tint = Palette.secondary)
            }
            CompactionPlacement.Panel -> PanelChip("arrow.down.right.and.arrow.up.left", current)
        }
    }
    if (tokens != null) CustomSizeDialog(typing, (choice as? Compaction.Tokens)?.tokens, tokens, { typing = false }) { select(Compaction.Tokens(it)) }
}

private fun compactionRows(choice: Compaction, tokens: CompactionTokens?, select: (Compaction) -> Unit, custom: () -> Unit): List<MenuItem> {
    val presets = listOf(Compaction.Off, Compaction.Early, Compaction.NearLimit).map { preset ->
        MenuItem(preset.label, selected = choice == preset) { select(preset) }
    }
    if (tokens == null) return presets + MenuItem("Sizes show after the bot's next reply", divider = true, enabled = false)
    val picked = (choice as? Compaction.Tokens)?.tokens
    val sizes = tokens.presets.map { size ->
        MenuItem(Compaction.sizeLabel(size), selected = size == picked, verbatim = true) { select(Compaction.Tokens(size)) }
    }
    val own = MenuItem("Custom size…", selected = picked != null && picked !in tokens.presets, action = custom)
    return presets + MenuItem("Set a size", divider = true, children = sizes + own)
}

/** "Custom size": thousands of tokens, saved as the nearest size the window takes; Save waits for a number. */
@Composable private fun CustomSizeDialog(shown: Boolean, current: Long?, tokens: CompactionTokens, dismiss: () -> Unit, save: (Long) -> Unit) {
    var text by remember { mutableStateOf(TextFieldValue()) }
    // Set when it opens, with the cursor after the size; kept while it fades away.
    LaunchedEffect(shown) { if (shown) text = current?.let { (it / 1000).toString() }.orEmpty().let { TextFieldValue(it, TextRange(it.length)) } }
    val typed = Compaction.typed(text.text)
    val submit: () -> Unit = { typed?.let { save(tokens.fit(it)) } }
    CodyncDialog("Custom size", shown, dismiss, message = "Thousands of tokens, rounded to 10K, up to what the model holds.", field = {
        val focus = remember { FocusRequester() }
        LaunchedEffect(Unit) { focus.requestFocus() }
        PlainTextField(text, { text = it }, Modifier.fillMaxWidth().focusRequester(focus).pill(Palette.background),
            "${tokens.min / 1000}–${tokens.max / 1000}", singleLine = true,
            keyboard = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done),
            actions = KeyboardActions(onDone = { if (typed != null) { dismiss(); submit() } }))
    }) { listOf(DialogAction("Save", enabled = typed != null, action = submit)) }
}
