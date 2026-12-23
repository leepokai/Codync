package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.design.Palette
import com.codync.android.design.Radius
import com.codync.android.design.Space
import com.codync.android.design.Symbol
import com.codync.android.design.Type
import com.codync.android.design.monospaced
import com.kyant.shapes.RoundedRectangle
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

/** A tool call in words (`tool` on a tool or permission entry, host 2.58.3+): docs/features/chat-messages.md, "Tool calls". */
internal data class ToolLabel(val server: String, val name: String, val title: String, val icon: String, val site: String?)

/** Each kind of labeled call's symbol: the one the app already uses for the feature the tool acts on (desktop `tool-labels.ts`). */
private val toolSymbols = mapOf(
    "task" to "checklist", "thread" to "arrow.triangle.branch", "bot" to "bot", "network" to "codync.network",
    "memory" to "brain", "routine" to "clock", "workflow" to "workflow", "connector" to "point.3.connected.trianglepath.dotted",
    "login" to "key", "extensions" to "square.grid.2x2", "computer" to "cursorarrow.motionlines", "plan" to "list.bullet.clipboard",
    "skill" to "book.pages", "artifact" to "chart.bar.doc.horizontal", "file" to "doc", "devServer" to "server.rack",
    "fallbacks" to "arrow.turn.down.right", "decision" to "hand.point.up.left", "question" to "questionmark.circle",
    "rename" to "pencil", "react" to "face.smiling", "message" to "text.bubble", "mcp" to "point.3.connected.trianglepath.dotted",
)

/** The symbol a labeled call draws; an unknown kind from a newer host reads as an MCP tool. */
internal fun toolSymbol(kind: String): String = toolSymbols[kind] ?: toolSymbols.getValue("mcp")

/** The host's label for this call, or null for a command, a file, or a host older than labels. */
internal val JsonObject.toolLabel: ToolLabel?
    get() {
        val t = this["tool"] as? JsonObject ?: return null
        val title = t.text("title")?.takeIf(String::isNotEmpty) ?: return null
        return ToolLabel(t.text("server").orEmpty(), t.text("name").orEmpty(), title, t.text("icon").orEmpty(), t.text("site"))
    }

/** The computer a call of Codync's `remote` tools (`remote_read`, `remote_bash`, …) works on, from its `computer`
 *  argument, shown beside its name; null for any other call. */
internal val JsonObject.remoteComputer: String?
    get() {
        if (toolLabel?.server != "remote") return null
        val input = this["input"] as? JsonObject ?: return null
        return (input["computer"] as? JsonPrimitive)?.takeIf { it.isString }?.contentOrNull?.trim()?.takeIf(String::isNotEmpty)
    }

/** The call's arguments as name and value rows (secrets already hidden by the host), or null when it kept none. */
internal val JsonObject.toolParams: List<Pair<String, String>>?
    get() {
        val input = this["input"] as? JsonObject ?: return null
        return input.map { (k, v) -> k to ((v as? JsonPrimitive)?.takeIf { it.isString }?.contentOrNull ?: v.toString()) }.ifEmpty { null }
    }

/** A labeled call's mark: an outside service's logo when the host knows its site, else its kind's symbol; [fallback]
 *  for a call the host didn't label. */
@Composable internal fun ToolMark(d: JsonObject, size: Dp, fallback: String) {
    val tool = d.toolLabel
    if (tool?.site != null) ServiceLogo(website = null, name = tool.server, size = size + 2.dp, site = tool.site)
    else Symbol(tool?.let { toolSymbol(it.icon) } ?: fallback, size = size, tint = Palette.secondary)
}

/** A call's arguments in a well: each name, then its value, in the literal machine-text style. */
@Composable internal fun ParamRows(params: List<Pair<String, String>>) {
    Column(Modifier.fillMaxWidth().clip(RoundedRectangle(Radius.s)).background(Palette.field).padding(horizontal = Space.s10, vertical = Space.s8),
        verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        for ((name, value) in params) Row(horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
            Text(name, Modifier.widthIn(max = 120.dp), style = Type.caption.monospaced, color = Palette.tertiary, maxLines = 1)
            Text(value, style = Type.caption.monospaced, color = Palette.secondary, maxLines = 6)
        }
    }
}

/** A remote tool's computer beside its name ([remoteComputer]): `vps`, in the tertiary ink. */
@Composable internal fun RemoteComputerTag(d: JsonObject, style: TextStyle) {
    d.remoteComputer?.let { Text(it, style = style, color = Palette.tertiary, maxLines = 1) }
}
