package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.text.style.TextOverflow
import com.codync.android.core.Entry
import com.codync.android.core.fill
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonPrimitive

/**
 * Under what came to the chat from elsewhere: a thread's approval or choice card, file, voice note or artifact says it is
 * the bot's work, and which task; a choice card from a conversation says whom that is with. Nothing for the chat's own.
 */
@Composable internal fun WorkThreadLine(entry: Entry, modifier: Modifier = Modifier) {
    if (LocalInThread.current != null) return
    fun named(of: String, by: String) = ((entry.data[of] as? JsonObject)?.get(by) as? JsonPrimitive)?.contentOrNull?.takeIf(String::isNotEmpty)
    val task = named("thread", "title")
    val name = task ?: named("page", "name") ?: return
    // A clock leads it, as the computer leads "Runs on" (iOS `Label(…, systemImage: "clock")`).
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
        Symbol(if (task != null) "clock" else "bubble.left.and.bubble.right", size = 14.dp, tint = Palette.tertiary)
        Text(tr(if (task != null) "Work" else "Conversation") + " · " + name, style = Type.caption, color = Palette.tertiary, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** Rows drawn inside a thread's own chat (iOS `workThread` in the environment), null in a chat. */
internal val LocalInThread = androidx.compose.runtime.compositionLocalOf<ThreadRows?> { null }

/** The thread whose rows these are: [reply] writes the user's own words on one of its cards to it (`sendToThread`), as a
 *  card in its transcript carries the thread's own id, which is no bot to send to. */
internal class ThreadRows(val reply: (String) -> Unit)

/** One of the bot's threads put [this] in the chat (iOS `EntryData.isFromThread`): it names its thread's task, by title or by id. */
internal val Entry.isFromThread: Boolean
    get() = !((data["thread"] as? JsonObject)?.get("title") as? JsonPrimitive)?.contentOrNull.isNullOrEmpty() || !(data["task"] as? JsonPrimitive)?.contentOrNull.isNullOrEmpty()

/** A choice card takes the user's own words (iOS `EntryData.takesOwnWords`): not a thread's, nor one only an option
 *  answers (`ownWords: false`, an agent's own question). */
internal val Entry.takesOwnWords: Boolean
    get() = !isFromThread && (data["ownWords"] as? JsonPrimitive)?.booleanOrNull != false

/** Approval card in the choice card's form: what the agent wants, where it runs, and the answers as the choice card's
 *  numbered rows, in one tone. Once settled it folds to one line ([SettledRequest]): there is nothing left to answer. */
@Composable internal fun PermissionCard(entry: Entry, hostName: String, answering: Boolean, respond: (String?) -> Unit) {
    val d = entry.data
    if (entry.isSettledRequest) return SettledRequest(entry, hostName)
    // Another computer's bot asking to use this one: who asks for what, then Allow and Decline.
    if (d.isGrantRequest) return GrantRequestCard(d, answering, respond)
    // The bot's sandbox asking about a domain that isn't on its allowlist: the headline says it all.
    val network = d.networkRequest
    var chosen by remember { mutableStateOf<String?>(null) }
    val headline = when (d.text("toolKind")) {
        "execute" -> "Wants to run a command"
        "edit", "delete", "move" -> "Wants to change files"
        "fetch" -> "Wants to access the web"
        "read", "search" -> "Wants to read files"
        else -> "Wants to use a tool"
    }
    val diffs = (d["diffs"] as? JsonArray)?.mapNotNull { it as? JsonObject }.orEmpty()
    // An MCP tool's call reads as the host's sentence with its symbol, its arguments as rows instead of the raw detail.
    val tool = d.toolLabel
    Column(Modifier.askingCard().padding(vertical = Space.s16, horizontal = Space.s8),
        verticalArrangement = Arrangement.spacedBy(Space.s10)) {
        // The rows run 8dp wider than the rest, so their numbers line up under the text, as on the choice card.
        // The choice card's form: the question, where it runs, then the whole request, nothing behind a tap: it is what
        // the answer is about.
        Column(Modifier.padding(horizontal = Space.s8), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
            Text(network?.let { (host, bot) -> fill(tr("{name} wants to connect to {host}"), mapOf("name" to bot, "host" to host)) } ?: tr(headline),
                style = Type.headline, color = Palette.text)
            val path = d.text("cwd")?.let { " · " + it.trimEnd('/').substringAfterLast('/') } ?: ""
            Text(if (network != null) "$hostName · ${tr("Not on its allowlist")}"
                else tr("Runs on {name}{path}").replace("{name}", hostName).replace("{path}", path),
                style = Type.caption, color = Palette.tertiary)
        }
        // A connection's headline says it all: it waits for the answer.
        if (network == null) Column(Modifier.padding(horizontal = Space.s8), verticalArrangement = Arrangement.spacedBy(Space.s8)) {
            if (tool != null) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                ToolMark(d, 15.dp, "terminal")
                Text(tr(tool.title), Modifier.weight(1f, fill = false), style = Type.body.medium, color = Palette.text)
                RemoteComputerTag(d, Type.body)
            } else d.ownTitle?.let { Text(it, style = Type.subheadline, color = Palette.secondary) }
            d.text("command")?.takeIf(String::isNotEmpty)?.let { CodeBox(it) }
            for (diff in diffs) DiffView(diff)
            d.toolParams?.let { ParamRows(it) }
            d.requestText?.let { CodeBox(d.inAppWords(it, translator())) }
            d.requestSummary?.takeIf { it.kind == "note" }?.let {
                Text(fill(tr("Agent’s note: {note}"), "note" to it.text), style = Type.footnote, color = Palette.secondary)
            }
            // What the host says about it: that the agent didn't say which action of its script asks (host 2.66.0+).
            d.text("note")?.let { Text(tr(it), style = Type.subheadline, color = Palette.text) }
        }
        WorkThreadLine(entry, Modifier.padding(horizontal = Space.s8))
        val rank = mapOf("allow_once" to 0, "allow_conversation" to 1, "allow_always" to 2, "reject_once" to 3, "reject_always" to 4)
        val options = (d["options"] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }
            .sortedBy { rank[it.text("kind")] ?: 9 }
        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            for ((index, option) in options.withIndex()) {
                val id = option.text("optionId") ?: continue
                val waiting = answering && chosen != null
                val (source, pressed) = rememberPress()
                Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).clip(RoundedRectangle(Radius.m))
                    .background(if (pressed) Palette.fieldStrong else Color.Transparent)
                    .clickable(source, null, enabled = !answering, role = Role.Button) { chosen = id; respond(id) }
                    .graphicsLayer { alpha = if (!waiting || chosen == id) 1f else 0.4f }
                    .padding(horizontal = Space.s8, vertical = Space.s4),
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
                    RowNumber {
                        if (answering && chosen == id) Spinner(12.dp)
                        else Text("${index + 1}", style = Type.caption.semibold.copy(fontFeatureSettings = "tnum"), color = Palette.secondary)
                    }
                    Text(permissionOptionLabel(option, translator()), Modifier.weight(1f), style = Type.body, color = Palette.text)
                }
            }
        }
    }
}

/** The agent's own title for a request, on its card; null when it only says the command again. */
internal val JsonObject.ownTitle: String?
    get() {
        val bare = text("title").orEmpty().trim().unquoted()
        return bare.takeIf { it.isNotEmpty() && it != text("command")?.trim() }
    }

/** Without the Markdown code marks some agents quote a command in. */
internal fun String.unquoted(): String = if (length > 1 && count { it == '`' } == 2) removeSurrounding("`") else this

/** A request's detail as worth showing: without the Markdown fence agents wrap it in, null when it is empty. */
internal fun requestDetail(text: String?): String? {
    val whole = text.orEmpty().trim()
    val bare = if (whole.startsWith("```") && whole.endsWith("```") && '\n' in whole)
        whole.substringAfter('\n').removeSuffix("```").trim() else whole
    return bare.takeIf { it !in listOf("", "{}", "[]") }
}

/** What a request's own text says beside the agent's note, which its card or line shows already. */
internal val JsonObject.requestText: String?
    get() = requestDetail(text("detail")).takeUnless { text -> requestSummary?.let { it.kind == "note" && it.text == text } == true }

/** [detail] as it is shown: one of Codync's own cards (`actionKind`) says it in the app's language, an agent's request
 *  as it came. */
internal fun JsonObject.inAppWords(detail: String, translate: (String) -> String): String =
    if (text("actionKind") == null) detail else translate(detail)

/** The domain a network card asks about and the bot it is for (`network`); null for any other request. */
internal val JsonObject.networkRequest: Pair<String, String>?
    get() = (this["network"] as? JsonObject)?.let { n -> n.text("host")?.let { it to n.text("bot").orEmpty() } }

/** The agent's own name for an option, trimmed; empty when it sent none. */
private fun nativeName(option: JsonObject?): String = option?.text("name").orEmpty().trim()

/**
 * An option as the agent named it, since only its words say the real scope ("Always allow `create_issue`"); Codync's
 * standard label for its kind only when the name is blank.
 */
internal fun permissionOptionLabel(option: JsonObject, translate: (String) -> String): String =
    // Codync's own kind (a network card's): its name is there for apps that don't know it.
    if (option.text("kind") == "allow_conversation") translate("Allow for this conversation")
    else nativeName(option).ifEmpty {
        when (option.text("kind")) {
            "allow_once" -> translate("Allow once"); "allow_always" -> translate("Always allow"); "reject_once" -> translate("Deny"); "reject_always" -> translate("Never")
            else -> ""
        }
    }

/** What a settled card ended in: the chosen option's own name, or Codync's words for its kind when it has none. */
internal fun permissionOutcomeLabel(d: JsonObject, translate: (String) -> String): String = when (d.text("status")) {
    "answered" -> {
        val chosen = (d["options"] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }.firstOrNull { it.text("optionId") == d.text("selected") }
        if (chosen?.text("kind") == "allow_conversation") translate("Allowed for this conversation")
        else nativeName(chosen).ifEmpty {
            when (chosen?.text("kind")) {
                "allow_once" -> translate("Allowed once"); "allow_always" -> translate("Always allowed"); "reject_once" -> translate("Denied"); "reject_always" -> translate("Never allowed")
                else -> translate("Answered")
            }
        }
    }
    "cancelled" -> translate("Cancelled")
    // The last host's card, whose request the agent sent again to the next one: its new card is below.
    else -> if (d.askedAgain) translate("Asked again below") else translate("Expired")
}

/** One file's change: its path and line counts over the whole colored patch. */
@Composable internal fun DiffView(diff: JsonObject) {
    val isNew = diff["isNew"]?.jsonPrimitive?.booleanOrNull == true
    Column(verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        Row(horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
            Symbol(if (isNew) "doc.badge.plus" else "doc.text", size = 14.dp, tint = Palette.secondary)
            Text(diff.text("path").orEmpty(), Modifier.weight(1f), style = Type.caption.monospaced, color = Palette.secondary)
            Text("+" + (diff["added"]?.jsonPrimitive?.intOrNull ?: 0), style = Type.caption.monospaced, color = Palette.added)
            Text("−" + (diff["removed"]?.jsonPrimitive?.intOrNull ?: 0), style = Type.caption.monospaced, color = Palette.removed)
        }
        // One text, each line in its color: thousands of lines stay one composable.
        val patch = coloredPatch(diff.text("patch").orEmpty(), Palette.added, Palette.removed)
        WholeBox { SelectionContainer { Text(patch, style = Type.caption2.monospaced, color = Palette.secondary) } }
    }
}

/** A patch's lines, what goes in and what goes out in their colors. */
internal fun coloredPatch(patch: String, added: Color, removed: Color): AnnotatedString = buildAnnotatedString {
    patch.trim('\n').split("\n").forEachIndexed { index, line ->
        if (index > 0) append("\n")
        val color = when { line.startsWith("+") -> added; line.startsWith("-") -> removed; else -> null }
        if (color == null) append(line) else withStyle(SpanStyle(color)) { append(line) }
    }
}
