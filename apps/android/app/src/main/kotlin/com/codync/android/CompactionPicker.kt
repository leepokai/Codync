package com.codync.android

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.BotDraft
import com.codync.android.core.CacheSetting
import com.codync.android.core.CacheSwitch
import com.codync.android.core.Compaction
import com.codync.android.core.CompactionText
import com.codync.android.core.CompactionTokens
import com.codync.android.core.fill
import com.codync.android.design.*
import com.kyant.shapes.Capsule

/**
 * When the bot's chat is summarized, as a model panel can change it: its [choice] (null where Codync doesn't summarize it,
 * only its [switches] shown), the [bot] for its sizes, and [select]; the bot's cache switches ([switches], [toggle]) and
 * Compact while idle's time and size ([idle], null from a host without them).
 */
internal class CompactionControl(val choice: Compaction?, val bot: Bot?, val switches: List<CacheSwitch> = emptyList(),
    val toggle: (CacheSetting, Boolean) -> Unit = { _, _ -> }, val agent: String = "", val idle: IdleControl? = null, val select: (Compaction) -> Unit)

/** A bot's own summarizing menu from its [draft]: none where Codync doesn't summarize it and it has no cache switch.
 *  [agent]: the bot's agent's name, which Compact while idle's row says it runs the own command of. */
internal fun compactionControl(draft: BotDraft, bot: Bot?, agent: String, change: (BotDraft) -> Unit): CompactionControl? {
    val switches = draft.cacheSwitches(bot)
    if (draft.compaction == null && switches.isEmpty()) return null
    val idle = bot?.idleCompactionAdvice?.let { advice ->
        IdleControl(advice, draft.idleCompactionAfter, draft.idleCompactionSize,
            setAfter = { change(draft.copy(idleCompactionAfter = it)) }, setSize = { change(draft.copy(idleCompactionSize = it)) })
    }
    return CompactionControl(draft.compaction, bot, switches, { setting, on -> change(draft.withCacheSetting(setting, on)) }, agent, idle) {
        change(draft.copy(compaction = it))
    }
}

/**
 * "Summarize long chats", in the middle of a model panel's bottom row ([PanelMenus]): its short value (a size, Auto as
 * the size the agent compacts at by the user's settings, else "Auto"; another preset's name) and its menu: the three
 * choices, then the sizes the menu lists and one the user types, then the cache switches ([CacheSetting]), with Compact
 * while idle's time and size below it while it is on ([IdleControl.rows]). The menu opens with the setting's name and what
 * the choices do; its description names the full choice ("Default · 400K").
 */
@Composable internal fun CompactionPicker(control: CompactionControl) {
    val choice = control.choice ?: Compaction.Off
    val own = control.bot?.agentCompactSize
    val tokens = control.bot?.compactionTokens
    val translate = translator()
    var asked by remember { mutableStateOf(Asked.Size) }
    var typing by remember { mutableStateOf(false) }
    val current = shown(choice.fullLabel(own))
    DropdownMenu({ compactionRows(control, tokens, translate) { asked = it; typing = true } }, Modifier.clip(Capsule()),
        label = "${tr("Summarize long chats")}: $current") {
        PanelChip("arrow.down.right.and.arrow.up.left", shown(choice.shortValue(own)))
    }
    question(asked, control, tokens)?.let { CustomValueDialog(it, typing) { typing = false } }
}

/** The setting's short value shown, not chosen (a fallback runs: the bot's own). Where Codync doesn't summarize, the
 *  agent does, as under Auto. */
@Composable internal fun CompactionValue(control: CompactionControl) {
    val value = shown((control.choice ?: Compaction.Off).shortValue(control.bot?.agentCompactSize))
    val name = tr("Summarize long chats")
    Box(Modifier.clearAndSetSemantics { contentDescription = "$name: $value" }) { PanelChip("arrow.down.right.and.arrow.up.left", value, chevron = false) }
}

/** What the choices do. */
private const val EXPLANATION = "Auto leaves it to the agent, which summarizes once the chat fills up. The others have Codync do it sooner."

/** A [CompactionText] in the app's language. */
@Composable private fun shown(text: CompactionText): String = when {
    text.verbatim -> text.title
    text.own != null -> "${tr(text.title)} · ${text.own}"
    else -> tr(text.title)
}

/** The menu: its header, the choices where Codync summarizes ([thresholdRows]), then the cache switches, Compact while
 *  idle's time and size below it while it is on. [ask]: has the user type one. */
private fun compactionRows(control: CompactionControl, tokens: CompactionTokens?, translate: (String) -> String, ask: (Asked) -> Unit): List<MenuItem> {
    val choice = control.choice
    // The setting's name and what its choices do, above them: nothing else on a phone says it.
    val header = MenuItem("Summarize long chats", detail = EXPLANATION.takeIf { choice != null }, enabled = false)
    val rows = listOf(header) + choice?.let { thresholdRows(it, tokens, control.select) { ask(Asked.Size) } }.orEmpty()
    return rows + control.switches.flatMapIndexed { index, switch ->
        val row = MenuItem(switch.setting.title, selected = switch.on, divider = index == 0, enabled = !switch.fromAgent, detail = switch.detail(control.agent)) {
            control.toggle(switch.setting, !switch.on)
        }
        val idle = control.idle?.takeIf { switch.setting == CacheSetting.IdleCompaction && switch.on }
        listOf(row) + idle?.rows(tokens, translate, ask).orEmpty()
    }
}

private fun thresholdRows(choice: Compaction, tokens: CompactionTokens?, select: (Compaction) -> Unit, custom: () -> Unit): List<MenuItem> {
    val presets = listOf(Compaction.Off, Compaction.Early, Compaction.NearLimit).mapIndexed { index, preset ->
        MenuItem(preset.label, selected = choice == preset, divider = index == 0) { select(preset) }
    }
    if (tokens == null) return presets + MenuItem("Sizes show after the bot's next reply", divider = true, enabled = false)
    val picked = (choice as? Compaction.Tokens)?.tokens
    val sizes = tokens.presets.map { size ->
        MenuItem(Compaction.sizeLabel(size), selected = size == picked, verbatim = true) { select(Compaction.Tokens(size)) }
    }
    val own = MenuItem("Custom size…", selected = picked != null && picked !in tokens.presets, action = custom)
    return presets + MenuItem("Set a size", divider = true, children = sizes + own)
}

/** What the menu asks the user to type: its [title] and [message], the [bounds] it shows, the value in use as text
 *  ([current]), how a text [read]s (null while it isn't a value) and what saves one. */
private class Question(val title: String, val message: String, val bounds: String, val current: String, val read: (String) -> Long?, val save: (Long) -> Unit)

private fun question(asked: Asked, control: CompactionControl, tokens: CompactionTokens?): Question? {
    val idle = control.idle
    if (asked == Asked.IdleTime) {
        val minutes = idle?.advice?.minutes ?: return null
        return Question("Custom time", fill("Minutes the chat is idle first, from {min} to {max}.", "min" to "${minutes.min}", "max" to "${minutes.max}"),
            "${minutes.min}–${minutes.max}", idle.after?.toString().orEmpty(), read = { minutes.typed(it)?.toLong() }, save = { idle.setAfter(it.toInt()) })
    }
    if (tokens == null) return null
    fun size(current: Long?, save: (Long) -> Unit) = Question("Custom size", "Thousands of tokens, rounded to 10K, up to what the model holds.",
        "${tokens.min / 1000}–${tokens.max / 1000}", current?.let { "${it / 1000}" }.orEmpty(), read = { text -> Compaction.typed(text)?.let(tokens::fit) }, save = save)
    return if (asked == Asked.IdleSize) idle?.let { size(it.size, it.setSize) }
    else size((control.choice as? Compaction.Tokens)?.tokens) { control.select(Compaction.Tokens(it)) }
}

/** A [question] on a card, over the panel; Save waits for a value. */
@Composable private fun CustomValueDialog(question: Question, shown: Boolean, dismiss: () -> Unit) {
    var text by remember { mutableStateOf(TextFieldValue()) }
    // Set when it opens, with the cursor after the value; kept while it fades away.
    LaunchedEffect(shown) { if (shown) text = TextFieldValue(question.current, TextRange(question.current.length)) }
    val typed = question.read(text.text)
    val submit: () -> Unit = { typed?.let(question.save) }
    TextPrompt(question.title, shown, dismiss, message = question.message, field = {
        val focus = remember { FocusRequester() }
        LaunchedEffect(Unit) { focus.requestFocus() }
        PlainTextField(text, { text = it }, Modifier.fillMaxWidth().focusRequester(focus).pill(Palette.background),
            question.bounds, singleLine = true,
            keyboard = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done),
            actions = KeyboardActions(onDone = { if (typed != null) { dismiss(); submit() } }))
    }) { listOf(DialogAction("Save", enabled = typed != null, action = submit)) }
}
