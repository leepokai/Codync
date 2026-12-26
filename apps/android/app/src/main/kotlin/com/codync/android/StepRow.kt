package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Answering
import com.codync.android.core.compactCount
import com.codync.android.core.Entry
import com.codync.android.design.*
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.longOrNull

/** What the running turn has done so far, in order: the steps the working indicator unfolds. A queued message already
 *  holds the next turn. */
internal fun workingSteps(entries: List<Entry>): List<Entry> {
    val turn = entries.filter { it.status != "queued" }.maxOfOrNull { it.turn }
    return entries.filter { it.turn == turn && it.isWorkingStep }
}

/** What the side [one] of a group has done in the turn it is in. */
internal fun stepsOf(one: Answering, entries: List<Entry>): List<Entry> {
    val since = one.startedAt ?: return emptyList()
    return entries.filter { it.author == one.id && it.createdAt >= since && it.isWorkingStep }
}

/** What led to each answer of a group's or a page's [entries], by the answer's id. Several work at once, so what lies
 *  between two answers may be anyone's; the steps of a turn that ended without an answer are left out. A message that asks
 *  somebody on the way is in no turn of its side's, and leaves that turn's steps for its answer. */
internal fun stepsByAnswer(entries: List<Entry>): Map<String, List<Entry>> {
    val led = mutableMapOf<Pair<String, Long>, MutableList<Entry>>()
    val out = mutableMapOf<String, List<Entry>>()
    for (entry in entries) {
        val turn = (entry.author ?: continue) to entry.turn
        if (entry.isWorkingStep) led.getOrPut(turn) { mutableListOf() } += entry
        else if (entry.kind == "agent" && entry.isChat) led.remove(turn)?.let { out[entry.id] = it }
    }
    return out
}

private val Entry.author: String? get() = data.text("author")

/** Steps with each subagent's steps right under the call that launched it (`parent`, in the same turn), `depth`
 *  deeper. A step whose launch isn't among them stays where it is. */
internal fun nestedSteps(steps: List<Entry>): List<Pair<Entry, Int>> {
    fun Entry.callRef(key: String) = (data[key] as? JsonPrimitive)?.contentOrNull?.let { "$turn:$it" }
    // A call is known by its turn and id: a launch is looked for in its own turn only.
    val ids = steps.mapNotNull { it.callRef("toolCallId") }.toSet()
    fun launch(e: Entry) = e.callRef("parent")?.takeIf { it != e.callRef("toolCallId") && it in ids }
    val children = steps.filter { launch(it) != null }.groupBy { launch(it) }
    val out = mutableListOf<Pair<Entry, Int>>()
    fun visit(e: Entry, depth: Int) {
        out += e to depth
        children[e.callRef("toolCallId")].orEmpty().forEach { visit(it, depth + 1) }
    }
    steps.filter { launch(it) == null }.forEach { visit(it, 0) }
    return out
}

/** A step a subagent took, indented under the call that launched it. ponytail: one indent for any depth; Claude's
 *  subagents launch none of their own. */
internal fun Modifier.nested(depth: Int) = padding(start = if (depth > 0) 24.dp else 0.dp)

/** A subagent's launch, quietly: its kind, then the tokens it used and how long it ran once it finished, or that it
 *  runs in the background. Null while a foreground one runs, or for any other call. */
internal fun subagentLine(d: JsonObject, tr: (String) -> String): String? {
    val s = d["subagent"] as? JsonObject ?: return null
    fun field(key: String) = s[key] as? JsonPrimitive
    val background = field("background")?.booleanOrNull == true
    val tokens = field("tokens")?.longOrNull
    if (!background && tokens == null) return null
    val parts = listOfNotNull(field("kind")?.takeIf { it.isString }?.content).toMutableList()
    if (background) parts += tr("in background")
    if (tokens != null) parts += tr("{tokens} tokens").replace("{tokens}", compactCount(tokens))
    field("durationMs")?.longOrNull?.let { ms ->
        val seconds = maxOf(1, Math.round(ms / 1000.0))
        parts += if (seconds < 60) tr("{count} s").replace("{count}", "$seconds")
            else tr("{count} min").replace("{count}", Math.round(seconds / 60.0).toString())
    }
    return parts.joinToString(" · ")
}

/** One step of the running turn, under the working indicator: thinking (unfolded, so its reasoning reads as it comes
 *  in), narration, a tool call or a plan ([isWorkingStep]). */
@Composable internal fun StepRow(entry: Entry) {
    val d = entry.data
    var expanded by rememberSaveable { mutableStateOf(true) }
    when (entry.kind) {
        "agent" -> Column(verticalArrangement = Arrangement.spacedBy(Space.s4)) {
            Text(tr("Said"), style = Type.caption2.bold, color = Palette.tertiary)
            MarkdownText(entry.text)
        }
        "thought" -> Disclosure(expanded, { expanded = !expanded }, label = {
            ThinkingOrb(size = 16.dp, color = Palette.secondary, animated = false)
            Text(tr("Thinking"), Modifier.padding(start = Space.s8), style = Type.subheadline, color = Palette.secondary)
        }) { SelectionContainer { Text(entry.text, style = Type.footnote, color = Palette.secondary) } }
        "tool" -> ToolRow(d)
        "plan" -> Column(verticalArrangement = Arrangement.spacedBy(Space.s6)) {
            Row(horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                Symbol("checklist", size = 16.dp, tint = Palette.text)
                Text(tr("Plan"), style = Type.subheadline.bold, color = Palette.text)
            }
            for (item in (d["entries"] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }) {
                val status = item.text("status")
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                    Symbol(when (status) { "completed" -> "checkmark.circle.fill"; "in_progress" -> "circle.dotted"; else -> "circle" }, size = 15.dp,
                        tint = if (status == "completed") Palette.accent else Palette.tertiary)
                    Text(item.text("content").orEmpty(), style = Type.footnote.copy(textDecoration = if (status == "completed") TextDecoration.LineThrough else null),
                        color = Palette.text)
                }
            }
        }
    }
}

/** A tool call: its kind's symbol, title and outcome; output and diffs unfold. */
@Composable private fun ToolRow(d: JsonObject) {
    var expanded by rememberSaveable { mutableStateOf(false) }
    val icon = when (d.text("toolKind")) {
        "read" -> "doc.text"; "edit" -> "pencil"; "delete" -> "trash"; "move" -> "arrow.right.doc.on.clipboard"
        "search" -> "magnifyingglass"; "execute" -> "terminal"; "think" -> "brain"; "fetch" -> "globe"
        else -> "wrench.and.screwdriver"
    }
    val orb = when (d.text("toolKind")) { "search" -> ThinkingOrbState.Searching; "fetch" -> ThinkingOrbState.Connecting
        "edit" -> ThinkingOrbState.Shaping; else -> ThinkingOrbState.Working }
    val diffs = (d["diffs"] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }
    val output = d.text("output").orEmpty()
    val params = d.toolParams
    val labeled = d.toolLabel?.let { tr(it.title) }
    val title = labeled ?: d.text("title") ?: tr("Tool")
    val label: @Composable () -> Unit = {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            Box(Modifier.width(18.dp), contentAlignment = Alignment.Center) { ToolMark(d, 15.dp, icon) }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                    Text(title, Modifier.weight(1f, fill = false), style = Type.subheadline,
                        color = Palette.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    RemoteComputerTag(d, Type.subheadline)
                }
                subagentLine(d, translator())?.let { Text(it, style = Type.footnote, color = Palette.tertiary, maxLines = 1, overflow = TextOverflow.Ellipsis) }
            }
            when (d.text("status")) {
                "completed" -> Symbol("checkmark", size = 14.dp, tint = Palette.accent)
                "failed" -> Symbol("xmark", size = 14.dp, tint = Palette.danger)
                else -> ThinkingOrb(orb, 16.dp, Palette.secondary)
            }
        }
    }
    if (output.isEmpty() && diffs.isEmpty() && params == null) label()
    else Disclosure(expanded, { expanded = !expanded }, label = { label() }) {
        Column(verticalArrangement = Arrangement.spacedBy(Space.s8)) {
            params?.let { ParamRows(it) }
            for (diff in diffs) DiffView(diff)
            if (output.isNotEmpty()) CodeBox(output)
        }
    }
}
