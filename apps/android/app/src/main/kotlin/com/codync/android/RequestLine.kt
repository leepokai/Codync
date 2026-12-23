package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Entry
import com.codync.android.core.fill
import com.codync.android.design.*
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonPrimitive

/** What a request did, as the host wrote it: a `note` in the agent's own words, a `phrase` of Codync's to translate, or
 *  its command shortened (`code`). */
internal class RequestSummary(val kind: String, val text: String)

internal val JsonObject.requestSummary: RequestSummary?
    get() = (this["summary"] as? JsonObject)?.let { RequestSummary(it.text("kind") ?: return null, it.text("text") ?: return null) }

/** An approval that no longer waits: neighbours of these fold into one line. */
internal val Entry.isSettledRequest: Boolean get() = kind == "permission" && data.text("status").let { it != null && it != "pending" }

/** How a settled request stands out, in [words] on its own line; none of these for the usual one, allowed once and done.
 *  [ran]: the call went ahead with the user's yes. */
internal enum class RequestState(val words: String, val ran: Boolean) {
    Failed("Failed", true), Denied("Denied", false), Never("Never allowed", false), Always("Always allowed", true),
    Conversation("Allowed for this conversation", true), Answered("Answered", true), Cancelled("Cancelled", false),
    Expired("Expired", false), Again("Asked again below", false),
}

/** The kind of the option a request was answered with. */
private val JsonObject.chosenKind: String?
    get() = (this["options"] as? JsonArray)?.mapNotNull { it as? JsonObject }?.firstOrNull { it.text("optionId") == text("selected") }?.text("kind")

internal val JsonObject.requestState: RequestState?
    get() = when {
        text("status") == "cancelled" -> RequestState.Cancelled
        // The last host's card, whose request the agent sent again to the next one: its new card is below.
        text("status") != "answered" -> if (askedAgain) RequestState.Again else RequestState.Expired
        this["failed"]?.jsonPrimitive?.booleanOrNull == true -> RequestState.Failed
        else -> when (chosenKind) {
            "allow_once" -> null
            "allow_conversation" -> RequestState.Conversation
            "allow_always" -> RequestState.Always
            "reject_once" -> RequestState.Denied
            "reject_always" -> RequestState.Never
            else -> RequestState.Answered
        }
    }

/** What neighbouring requests did, on their one line: how many ran, then how many ended otherwise, the failed first. */
internal fun requestRunWords(entries: List<Entry>, translate: (String) -> String): Pair<String, List<Pair<String, RequestState>>> {
    val states = entries.map { it.data.requestState }
    val done = entries.filterIndexed { i, _ -> states[i]?.ran != false }
    val commands = done.all { !it.data.text("command").isNullOrEmpty() && it.data["tool"] !is JsonObject }
    val title = when (done.size) {
        0 -> fill(translate("{count} tool requests"), "count" to "${entries.size}")
        1 -> translate(if (commands) "Ran 1 command" else "Used 1 tool")
        else -> fill(translate(if (commands) "Ran {count} commands" else "Used {count} tools"), "count" to "${done.size}")
    }
    val ends = listOf(
        "{count} failed" to listOf(RequestState.Failed), "{count} denied" to listOf(RequestState.Denied, RequestState.Never),
        "{count} always allowed" to listOf(RequestState.Always), "{count} cancelled" to listOf(RequestState.Cancelled),
        "{count} expired" to listOf(RequestState.Expired, RequestState.Again),
    )
    return title to ends.mapNotNull { (words, same) ->
        states.count { it in same }.takeIf { it > 0 }?.let { fill(translate(words), "count" to "$it") to same.first() }
    }
}

/** How a request reads on its line: the host's sentence for an MCP tool (with the other computer a remote tool ran on
 *  beside it), what the host says it did, else its title. [literal]: machine text, monospaced. */
internal data class RequestWords(val name: String, val source: String? = null, val literal: Boolean = false)

internal fun requestWords(d: JsonObject, translate: (String) -> String): RequestWords {
    d.networkRequest?.let { (host, _) -> return RequestWords(fill(translate("Connect to {host}"), "host" to host)) }
    d.toolLabel?.let { return RequestWords(translate(it.title), d.remoteComputer) }
    d.requestSummary?.let { return RequestWords(if (it.kind == "phrase") requestSentence(it.text, translate) else it.text, literal = it.kind == "code") }
    val title = d.text("title").orEmpty().trim()
    val (server, tool) = mcpTool(title) ?: return RequestWords(title.unquoted(), literal = true)
    return RequestWords(tool.replace('_', ' ').replaceFirstChar(Char::uppercase), server)
}

/** The host's sentence of what a request did, in the app's language. [translate] can't tell one with this few words of
 *  its own from free text, so its phrase is named here. */
private fun requestSentence(text: String, translate: (String) -> String): String = when {
    text.startsWith("Edit ") -> fill(translate("Edit {file}"), "file" to text.removePrefix("Edit "))
    text.startsWith("Read ") -> fill(translate("Read {page}"), "page" to text.removePrefix("Read "))
    else -> translate(text)
}

private val mcpTitle = Regex("""^(.+)-(\w+): \2$""")

/** An MCP tool's call as some agents title it ("memory-read_memory: read_memory"): its server and its tool. */
private fun mcpTool(title: String): Pair<String, String>? =
    mcpTitle.find(title)?.destructured?.let { (server, tool) -> server to tool }

/** A settled request's ending in the small words under it: plain for a yes or a no given once, else the chosen option's
 *  own words, which alone say how far it reaches. */
internal fun requestEnding(d: JsonObject, translate: (String) -> String): String =
    when (d.chosenKind.takeIf { d.text("status") == "answered" }) {
        "allow_once" -> translate("Allowed")
        "reject_once" -> translate("Denied")
        else -> permissionOutcomeLabel(d, translate)
    }

private val kindSymbols = mapOf("execute" to "terminal", "edit" to "pencil", "delete" to "trash", "move" to "pencil",
    "fetch" to "globe", "read" to "doc.text", "search" to "magnifyingglass")
private val verbSymbols = mapOf("read" to "doc.text", "get" to "doc.text", "search" to "magnifyingglass", "find" to "magnifyingglass",
    "list" to "list.bullet", "write" to "pencil", "edit" to "pencil", "update" to "pencil", "create" to "pencil", "add" to "pencil",
    "save" to "pencil", "delete" to "trash", "remove" to "trash", "fetch" to "globe", "open" to "globe", "run" to "terminal")

/** A request's symbol: by the tool's kind, and for a tool of no kind (an MCP server's) by the verb its name starts with. */
internal fun requestSymbol(d: JsonObject): String =
    kindSymbols[d.text("toolKind")] ?: mcpTool(d.text("title").orEmpty().trim())?.let { verbSymbols[it.second.substringBefore('_')] } ?: "terminal"

private val JsonObject.fileDiffs: List<JsonObject> get() = (this["diffs"] as? JsonArray)?.mapNotNull { it as? JsonObject }.orEmpty()

private val RequestState.color: Color
    @Composable get() = when (this) {
        RequestState.Failed -> Palette.danger
        RequestState.Denied, RequestState.Never -> Palette.text
        else -> Palette.tertiary
    }

/** A settled request (or a run of them) as one quiet line: its [mark], what it did, the lines its change adds and
 *  removes, and what stands out ([ends]). */
@Composable private fun RequestLine(words: RequestWords, ends: List<Pair<String, RequestState>>, open: Boolean, toggle: () -> Unit,
    diffs: List<JsonObject> = emptyList(), mark: @Composable () -> Unit) {
    val rowWillToggle = LocalRowWillToggle.current
    val state = tr(if (open) "Expanded" else "Collapsed")
    val turn by animateFloatAsState(if (open) 90f else 0f, Motion.layout(), label = "chevron")
    Row(Modifier.plainButton { rowWillToggle(); toggle() }.semantics { stateDescription = state }.heightIn(min = 32.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        Box(Modifier.width(16.dp), contentAlignment = Alignment.Center) { mark() }
        // Its words give way; what stands out is never cut.
        Text(words.name, Modifier.weight(1f, fill = false), style = if (words.literal) Type.footnote.monospaced else Type.subheadline,
            color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        words.source?.let { Text(it, style = Type.subheadline, color = Palette.tertiary, maxLines = 1) }
        if (diffs.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
            val sum = { key: String -> diffs.sumOf { it[key]?.jsonPrimitive?.intOrNull ?: 0 } }
            Text("+${sum("added")}", style = Type.caption.monospaced, color = Palette.added, maxLines = 1)
            Text("−${sum("removed")}", style = Type.caption.monospaced, color = Palette.removed, maxLines = 1)
        }
        for ((text, end) in ends) Text(text, style = Type.footnote, color = end.color, maxLines = 1)
        Symbol("chevron.right", Modifier.rotate(turn), size = 10.dp, tint = Palette.tertiary)
    }
}

/** The labeled call whose mark a run draws: the first, when every one shares its symbol (iOS `ToolLabels.runMark`). */
private fun runMark(entries: List<Entry>): JsonObject? {
    val first = entries.first().data
    val same = { d: JsonObject -> d.toolLabel?.let { it.icon to it.site } }
    return first.takeIf { d -> d.toolLabel != null && entries.all { same(it.data) == same(d) } }
}

@Composable private fun Unfolding(open: Boolean, content: @Composable () -> Unit) =
    AnimatedVisibility(open, enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
        exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) { content() }

/** An answered request (iOS `SettledRequest`): one line that says what it did, and how it ended only when it isn't
 *  "allowed once and done". It opens to the command or the change, once, why it failed when it did, then in small words
 *  how it was answered, when and where, with what else was asked behind Details. */
@Composable internal fun SettledRequest(entry: Entry, hostName: String) {
    val d = entry.data
    val translate = translator()
    var open by remember(entry.id) { mutableStateOf(false) }
    val diffs = d.fileDiffs
    Column(Modifier.padding(end = Space.s40)) {
        val end = d.requestState?.let { listOf(translate(it.words) to it) }.orEmpty()
        RequestLine(requestWords(d, translate), end, open, { if (!open) Analytics.capture(AnalyticsEvent.RequestsOpened(1)); open = !open }, diffs) { ToolMark(d, 14.dp, requestSymbol(d)) }
        Unfolding(open) {
            Column(Modifier.padding(start = Space.s24, bottom = Space.s6), verticalArrangement = Arrangement.spacedBy(Space.s6)) {
                val command = d.text("command")?.takeIf(String::isNotEmpty)
                command?.let { CodeBox(it, copies = true) }
                for (diff in diffs) DiffView(diff)
                // With no command and no change, its arguments are the request.
                val bare = command == null && diffs.isEmpty()
                if (bare) RequestArguments(d)
                d.text("error")?.let { CodeBox(it) }
                RequestCaption(entry, hostName, details = !bare && (d.toolParams != null || d.requestText != null))
            }
        }
    }
}

@Composable private fun RequestArguments(d: JsonObject) {
    d.toolParams?.let { ParamRows(it) }
    d.requestText?.let { CodeBox(it) }
}

/** How a request was answered, when and where; with [details], what else was asked shows under it on demand. */
@Composable private fun RequestCaption(entry: Entry, hostName: String, details: Boolean) {
    val d = entry.data
    val rowWillToggle = LocalRowWillToggle.current
    var more by remember(entry.id) { mutableStateOf(false) }
    val turn by animateFloatAsState(if (more) 90f else 0f, Motion.layout(), label = "details chevron")
    val thread = (d["thread"] as? JsonObject)?.text("title")?.takeIf(String::isNotEmpty)
    val place = thread ?: d.text("cwd")?.trimEnd('/')?.substringAfterLast('/')
    val words = listOfNotNull(requestEnding(d, translator()), RelativeTime.clock(entry.createdAt), d.remoteComputer ?: hostName, place)
        .filter(String::isNotEmpty).joinToString(" · ")
    Row(horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        Text(words, Modifier.weight(1f, fill = false), style = Type.caption, color = Palette.tertiary)
        if (details) Row(Modifier.plainButton { rowWillToggle(); more = !more }, verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
            Text(tr("Details"), style = Type.caption.medium, color = Palette.secondary)
            Symbol("chevron.right", Modifier.rotate(turn), size = 9.dp, tint = Palette.secondary)
        }
    }
    Unfolding(more) {
        Column(verticalArrangement = Arrangement.spacedBy(Space.s6)) { RequestArguments(d) }
    }
}

/** Answered requests with nothing between them, as one line (iOS `RequestRun`): how many ran and how many ended
 *  otherwise, with each one's own line under it on demand. */
@Composable internal fun RequestRun(entries: List<Entry>, hostName: String) {
    var open by remember(entries.first().id) { mutableStateOf(false) }
    val (title, ends) = requestRunWords(entries, translator())
    Column(Modifier.padding(top = Space.s4)) {
        Box(Modifier.padding(end = Space.s40)) {
            val mark = runMark(entries)
            RequestLine(RequestWords(title), ends, open, { if (!open) Analytics.capture(AnalyticsEvent.RequestsOpened(entries.size)); open = !open }) {
                if (mark != null) ToolMark(mark, 14.dp, "terminal")
                else Symbol(entries.map { requestSymbol(it.data) }.distinct().singleOrNull() ?: "terminal", size = 14.dp, tint = Palette.secondary)
            }
        }
        Unfolding(open) {
            Column(Modifier.padding(start = Space.s24)) { for (entry in entries) SettledRequest(entry, hostName) }
        }
    }
}
