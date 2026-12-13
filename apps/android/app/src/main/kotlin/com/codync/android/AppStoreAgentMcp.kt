package com.codync.android

import kotlinx.coroutines.flow.update
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull

/** How one MCP server stands on a login (`agentMcp`). */
enum class McpState(val wire: String) {
    Connected("connected"), NeedsAuth("needsAuth"), Failed("failed"), Unchecked("unchecked"), Disabled("disabled");
    companion object { fun of(wire: String?) = entries.firstOrNull { it.wire == wire } ?: Unchecked }
}

/** [account]: the login's own account brought it (else the computer's shared setup). */
data class McpServer(val name: String, val account: Boolean, val state: McpState, val detail: String, val reason: String)

/** What `agentMcp` answered: [supported] false for an agent whose connectors the static gear scan already has. */
data class McpStatus(val supported: Boolean, val checkedAt: Long, val servers: List<McpServer>) {
    val account get() = servers.filter { it.account }
    val shared get() = servers.filterNot { it.account }

    companion object {
        fun parse(body: JsonObject): McpStatus {
            val servers = (body["servers"] as? JsonArray).orEmpty().mapNotNull { row ->
                val item = row as? JsonObject ?: return@mapNotNull null
                fun text(key: String) = item[key]?.jsonPrimitive?.contentOrNull.orEmpty()
                val name = text("name").trim().ifEmpty { return@mapNotNull null }
                McpServer(name, text("group") == "account", McpState.of(text("state")), text("detail"), text("reason"))
            }
            return McpStatus(body["supported"]?.jsonPrimitive?.booleanOrNull == true, body["checkedAt"]?.jsonPrimitive?.longOrNull ?: 0L, servers)
        }
    }
}

/**
 * The MCP servers `backend` has on [loginProfile] (null: the default login). The computer answers from what it kept;
 * [refresh] waits for a new read. The first read is slow (an agent starts), hence the long timeout. Kept in
 * [AppState.mcpStatus].
 */
internal suspend fun AppStore.agentMcp(backend: String, loginProfile: String?, refresh: Boolean = false): McpStatus {
    val request = body("backend" to backend, "loginProfile" to loginProfile).let { if (refresh) JsonObject(it + ("refresh" to JsonPrimitive(true))) else it }
    val status = McpStatus.parse(hostQuery("agentMcp", request, timeoutMillis = 150_000) as? JsonObject ?: JsonObject(emptyMap()))
    mutableState.update { it.copy(mcpStatus = it.mcpStatus + (modelListKey(backend, loginProfile) to status)) }
    return status
}
