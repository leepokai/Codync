package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.ui.Alignment
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentBackend
import com.codync.android.design.*
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

/** One skill, connector, rule or plugin the agent keeps for itself (`agentGear`). */
internal data class GearItem(val name: String, val description: String, val detail: String)

internal data class AgentGear(
    val skills: List<GearItem>,
    val connectors: List<GearItem>,
    val rules: List<GearItem> = emptyList(),
    val plugins: List<GearItem> = emptyList(),
) {
    val shows get() = skills.isNotEmpty() || connectors.isNotEmpty() || rules.isNotEmpty() || plugins.isNotEmpty()
}

/** What `backend` already has in the user's home. Codync's own skills and connectors are not in this list. */
internal suspend fun AppStore.agentGear(backend: String): AgentGear {
    val body = hostCall("agentGear", buildJsonObject { put("backend", backend) })
    val obj = body as? JsonObject ?: return AgentGear(emptyList(), emptyList())
    return AgentGear(obj.gearItems("skills"), obj.gearItems("connectors"), obj.gearItems("rules"), obj.gearItems("plugins"))
}

private fun JsonObject.gearItems(key: String): List<GearItem> {
    val rows = this[key] as? JsonArray ?: return emptyList()
    return rows.mapNotNull { row ->
        val item = row as? JsonObject ?: return@mapNotNull null
        val name = item["name"]?.jsonPrimitive?.contentOrNull?.trim().orEmpty()
        if (name.isEmpty()) return@mapNotNull null
        GearItem(name, item["description"]?.jsonPrimitive?.contentOrNull.orEmpty(), item["detail"]?.jsonPrimitive?.contentOrNull.orEmpty())
    }
}

/**
 * Skills, connectors, rules and plugins the agent already has in the user's home, which every login of it brings: under the
 * agent's login profiles, or on its sheet for an agent without them. With [login] (the agent, on its login profiles) it
 * also shows the MCP card, opening on the login [startLogin] ("": the default one).
 */
@Composable internal fun AgentBrings(backendId: String, store: AppStore, online: Boolean, title: String = "What the agent brings",
    login: AgentBackend? = null, startLogin: String = "") {
    // The agent's MCP card replaces its Connectors row when the computer lists connectors of it per login (`agentMcp`).
    val withMcp = login?.agentMcp == true
    var gear by remember(backendId) { mutableStateOf<AgentGear?>(null) }
    var failed by remember(backendId) { mutableStateOf(false) }
    var open by remember(backendId) { mutableStateOf<String?>(null) }
    // Loaded again when the computer comes back online, so a failed load doesn't stay.
    LaunchedEffect(backendId, online) {
        if (!online) return@LaunchedEffect
        try {
            gear = store.agentGear(backendId)
            failed = false
        } catch (failure: Exception) {
            if (failure is kotlinx.coroutines.CancellationException) throw failure
            failed = true
        }
    }
    val groups = gear?.let { loaded ->
        listOf("Skills" to loaded.skills, "Connectors" to (if (withMcp) emptyList() else loaded.connectors), "Rules" to loaded.rules, "Plugins" to loaded.plugins)
    }.orEmpty()
    when {
        failed -> CardSection { row { Text(tr("Couldn't load what this agent brings."), style = Type.footnote, color = Palette.danger) } }
        groups.any { it.second.isNotEmpty() } -> {
            CardSection(title) {
                for ((groupTitle, items) in groups) {
                    if (items.isEmpty()) continue
                    row {
                        Disclosure(open == groupTitle, { open = if (open == groupTitle) null else groupTitle }, label = {
                            Box(Modifier.size(GEAR_ICON).clip(CircleShape).background(Palette.bubbleAgent), contentAlignment = Alignment.Center) {
                                Symbol(icon(groupTitle), size = 13.dp, tint = Palette.text)
                            }
                            Text(tr(groupTitle), Modifier.weight(1f).padding(start = Space.s10), style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text("${items.size}", Modifier.clip(CircleShape).background(Palette.bubbleAgent).padding(horizontal = Space.s6, vertical = Space.s2),
                                style = Type.caption.semibold.monospacedDigit, color = Palette.secondary)
                        }) {
                            Column(Modifier.fillMaxWidth().padding(top = Space.s6)) {
                                items.forEachIndexed { index, item ->
                                    if (index > 0) Box(Modifier.padding(start = GEAR_ICON + Space.s10).fillMaxWidth().height(0.5.dp).background(Palette.border))
                                    val note = item.description.ifEmpty { item.detail }
                                    Column(Modifier.fillMaxWidth().padding(start = GEAR_ICON + Space.s10, top = Space.s8, bottom = Space.s8)) {
                                        Text(item.name, style = Type.subheadline.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                        if (note.isNotEmpty()) Text(note, style = Type.caption, color = Palette.secondary, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    login?.takeIf { it.agentMcp }?.let { AgentMcp(it, startLogin, store, online) }
}

/** The round icon of a kind, which its items start beside. */
private val GEAR_ICON = 26.dp

private fun icon(title: String) = when (title) {
    "Skills" -> "book.pages"
    "Connectors" -> "point.3.connected.trianglepath.dotted"
    "Rules" -> "list.bullet.rectangle"
    else -> "square.grid.2x2"
}
