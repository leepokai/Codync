package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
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
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/**
 * Under what a thread put in the chat (its approval or choice card, a file, a voice note, an artifact): that it comes
 * from the bot's work, and which task. Nothing for the chat's own.
 */
@Composable internal fun WorkThreadLine(entry: Entry, modifier: Modifier = Modifier) {
    if (LocalInThread.current != null) return
    val title = (entry.data["thread"] as? JsonObject)?.let { (it["title"] as? JsonPrimitive)?.contentOrNull }?.takeIf(String::isNotEmpty) ?: return
    // A clock leads it, as the computer leads "Runs on" (iOS `Label(…, systemImage: "clock")`).
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Symbol("clock", size = 14.dp, tint = Palette.tertiary)
        Text(tr("Work") + " · " + title, style = Type.caption, color = Palette.tertiary, maxLines = 1, overflow = TextOverflow.Ellipsis)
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
 *  numbered rows, in one tone. */
@Composable internal fun PermissionCard(entry: Entry, hostName: String, answering: Boolean, respond: (String?) -> Unit) {
    val d = entry.data
    val pending = d.text("status") == "pending"
    // Another computer's bot asking to use this one: who asks for what, then Allow and Decline.
    if (pending && d.isGrantRequest) return GrantRequestCard(d, answering, respond)
    // The bot's sandbox asking about a domain that isn't on its allowlist: the headline says it all.
    val network = d.networkRequest
    var expanded by remember { mutableStateOf(false) }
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
    // A labeled tool's arguments, drawn in place of the request's raw detail.
    val params = d.toolParams.takeIf { tool != null }
    val hasDetail = network == null && (!d.text("command").isNullOrEmpty() || !d.text("detail").isNullOrEmpty() || diffs.isNotEmpty())
    Column(Modifier.padding(end = 40.dp).widthIn(max = 420.dp).clip(RoundedRectangle(22.dp)).background(Palette.bubbleAgent).padding(vertical = 16.dp, horizontal = 8.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp)) {
        // The rows run 8dp wider than the rest, so their numbers line up under the text, as on the choice card.
        // The choice card's form: the question, where it runs with Details, the request in a well.
        Column(Modifier.padding(horizontal = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(network?.let { (host, bot) -> fill(tr("{name} wants to connect to {host}"), mapOf("name" to bot, "host" to host)) } ?: tr(headline),
                style = Type.headline, color = Palette.text)
            val path = d.text("cwd")?.let { " · " + it.trimEnd('/').substringAfterLast('/') } ?: ""
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(if (network != null) "$hostName · ${tr("Not on its allowlist")}"
                    else tr("Runs on {name}{path}").replace("{name}", hostName).replace("{path}", path), Modifier.weight(1f),
                    style = Type.caption, color = Palette.tertiary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (hasDetail) {
                    val turn by animateFloatAsState(if (expanded) 90f else 0f, Motion.layout(), label = "Chevron")
                    Row(Modifier.clickable(role = Role.Button) { expanded = !expanded }, verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(tr("Details"), style = Type.caption.medium, color = Palette.secondary)
                        Symbol("chevron.right", Modifier.rotate(turn), size = 10.dp, tint = Palette.secondary)
                    }
                }
            }
            if (network == null && tool != null) {
                Row(Modifier.padding(top = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    ToolMark(d, 15.dp, "terminal")
                    Text(tr(tool.title), Modifier.weight(1f, fill = false), style = Type.body.medium, color = Palette.text)
                    RemoteComputerTag(d, Type.body)
                }
                params?.let { ParamRows(if (expanded) it else it.take(4)) }
            } else if (network == null) Text(d.text("title").orEmpty(), Modifier.padding(top = 4.dp).fillMaxWidth().clip(RoundedRectangle(10.dp))
                .background(Palette.field).padding(horizontal = 10.dp, vertical = 8.dp),
                style = Type.subheadline.monospaced, color = Palette.secondary, maxLines = if (expanded) Int.MAX_VALUE else 3)
        }
        WorkThreadLine(entry, Modifier.padding(horizontal = 8.dp))
        AnimatedVisibility(hasDetail && expanded, Modifier.padding(horizontal = 8.dp), enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
            exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                d.text("command")?.takeIf(String::isNotEmpty)?.let { CodeBox(it) }
                if (params == null) d.text("detail")?.takeIf(String::isNotEmpty)?.let { CodeBox(it.take(2000)) }
                for (diff in diffs) DiffView(diff)
            }
        }
        if (pending) {
            val rank = mapOf("allow_once" to 0, "allow_conversation" to 1, "allow_always" to 2, "reject_once" to 3, "reject_always" to 4)
            val options = (d["options"] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }
                .sortedBy { rank[it.text("kind")] ?: 9 }
            Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                for ((index, option) in options.withIndex()) {
                    val id = option.text("optionId") ?: continue
                    val waiting = answering && chosen != null
                    val (source, pressed) = rememberPress()
                    Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).clip(RoundedRectangle(12.dp))
                        .background(Palette.text.copy(alpha = if (pressed) 0.08f else 0f))
                        .clickable(source, null, enabled = !answering, role = Role.Button) { chosen = id; respond(id) }
                        .graphicsLayer { alpha = if (!waiting || chosen == id) 1f else 0.4f }
                        .padding(horizontal = 8.dp, vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        RowNumber {
                            if (answering && chosen == id) Spinner(12.dp)
                            else Text("${index + 1}", style = Type.caption.semibold.copy(fontFeatureSettings = "tnum"), color = Palette.secondary)
                        }
                        Text(permissionOptionLabel(option, translator()), Modifier.weight(1f), style = Type.body, color = Palette.text)
                    }
                }
            }
        } else Text(outcome(d), Modifier.padding(horizontal = 8.dp), style = Type.caption.medium, color = Palette.secondary)
    }
}

/** The domain a network card asks about and the bot it is for (`network`); null for any other request. */
internal val JsonObject.networkRequest: Pair<String, String>?
    get() = (this["network"] as? JsonObject)?.let { n -> n.text("host")?.let { it to n.text("bot").orEmpty() } }

/** How a network card reads in a line; null for any other request. */
@Composable internal fun networkTitle(d: JsonObject): String? = d.networkRequest?.let { (host, _) -> fill(tr("Connect to {host}"), mapOf("host" to host)) }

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
    else -> if (d.askedAgain) translate("Asked again below") else translate("Expired — the agent moved on")
}

@Composable private fun outcome(d: JsonObject): String = permissionOutcomeLabel(d, translator())

/** One file's change: its name and line counts over the colored patch. */
@Composable internal fun DiffView(diff: JsonObject) {
    val path = diff.text("path").orEmpty()
    val isNew = diff["isNew"]?.jsonPrimitive?.booleanOrNull == true
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Symbol(if (isNew) "doc.badge.plus" else "doc.text", size = 14.dp, tint = Palette.secondary)
            Text(path.substringAfterLast('/'), Modifier.weight(1f), style = Type.caption.monospaced, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text("+" + (diff["added"]?.jsonPrimitive?.intOrNull ?: 0), style = Type.caption.monospaced, color = Palette.added)
            Text("−" + (diff["removed"]?.jsonPrimitive?.intOrNull ?: 0), style = Type.caption.monospaced, color = Palette.removed)
        }
        Box(Modifier.fillMaxWidth().heightIn(max = 260.dp).clip(RoundedRectangle(8.dp)).background(Palette.codeBackground)
            .horizontalScroll(rememberScrollState())) {
            Column(Modifier.padding(8.dp)) {
                for (line in diff.text("patch").orEmpty().split("\n").take(80)) Text(line.ifEmpty { " " }, style = Type.caption2.monospaced,
                    color = if (line.startsWith("+")) Palette.added else if (line.startsWith("-")) Palette.removed else Palette.secondary, softWrap = false)
            }
        }
    }
}
