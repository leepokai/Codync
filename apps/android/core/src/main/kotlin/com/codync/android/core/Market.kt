package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.SerialName

@Serializable data class InstalledConnector(val id: String, val name: String, val description: String = "",
    val registryName: String? = null, val kind: String, val command: String? = null, val url: String? = null,
    val keys: List<String> = emptyList(), val logo: String? = null, val auth: String? = null,
    /** Set up with a saved token where it could sign in instead (GitHub); older hosts leave it out. */
    val canSignIn: Boolean = false,
    /** The sign-in ended or the server refused the saved key: Reconnect (older hosts leave it out). */
    val needsReconnect: Boolean = false, val health: ConnectorHealth? = null) {
    val needsSignIn: Boolean get() = auth == "signedOut"
    /** Whether Connect opens the sign-in page: it never signed in, or its server refused the sign-in it holds, which
     *  checking it again can't mend. */
    val connectSignsIn: Boolean get() = needsSignIn || (auth == "signedIn" && needsReconnect)
    /** How it signs in, as `connectorDetails` names it: `oauth`, `key` (saved keys) or `none`. */
    val signIn: String get() = when {
        auth == "signedIn" || auth == "signedOut" -> "oauth"
        keys.isNotEmpty() -> "key"
        else -> "none"
    }
}
/** The last thing the host saw when it used the connector: [state] `ok`, `rejected` (the key was refused) or `failed`;
 *  [at] in unix seconds. */
@Serializable data class ConnectorHealth(val state: String, val status: Int? = null, val error: String? = null, val at: Long = 0) {
    val failed: Boolean get() = state == "failed"
}
@Serializable data class ConnectorTool(val name: String, val description: String = "")
/**
 * An installed connector's page (`connectorDetails`): [source] `registry`, `remote`, `local` or `composio`; [signIn]
 * `oauth`, `key` or `none`; [toolCount] null when its start failed, [error] that start's message.
 */
@Serializable data class ConnectorDetails(val id: String, val name: String, val description: String? = null, val source: String = "remote",
    val registryName: String? = null, val url: String? = null, val command: String? = null, val signIn: String = "none",
    val keys: List<String> = emptyList(), val auth: String = "none", val canSignIn: Boolean? = null, val needsReconnect: Boolean = false,
    val health: ConnectorHealth? = null, val tools: List<ConnectorTool> = emptyList(), val toolCount: Int? = null, val error: String? = null)
@Serializable data class InstalledSkill(val id: String, val name: String, val description: String = "", val source: String, val path: String)
data class PluginListing(val connectors: List<InstalledConnector>, val skills: List<InstalledSkill>) {
    /** How many the computer has, as Extensions and its card count them. */
    val count: Int get() = connectors.size + skills.size
    /** Whether the catalog connector [registryName] is installed: rows read Added from what's installed now, not
     *  the `installed` flag on a catalog page loaded earlier, so a removal shows at once. */
    fun hasConnector(registryName: String): Boolean = connectors.any { it.registryName == registryName }
    /** Whether the catalog [skill] is installed (rows read Added from what's installed now, like connectors). */
    fun hasSkill(skill: MarketSkill): Boolean = skills.any { it.id == skill.installedSkillId }
}
@Serializable data class MarketConnector(val name: String, val title: String, val description: String? = null,
    val version: String? = null, val website: String? = null, val options: List<InstallOption>)
/** [missing]: the runtime it needs that this computer hasn't got (`docker`, `npx`…): it can't be added this way. */
@Serializable data class InstallOption(val id: String, val kind: String, val label: String, val inputs: List<MarketInput> = emptyList(),
    val missing: String? = null) {
    fun complete(values: Map<String, String>): Boolean = inputs.none { it.required && (values[it.name] ?: it.defaultValue.orEmpty()).isBlank() }
}
@Serializable data class MarketInput(val name: String, val description: String? = null, val secret: Boolean = false,
    val required: Boolean = false, @SerialName("default") val defaultValue: String? = null, val placeholder: String? = null)
@Serializable data class MarketConnectors(val items: List<MarketConnector>, val nextCursor: String? = null)
/** [installedId]: the id the host installs it under (absent from hosts before 2.56.2). */
@Serializable data class MarketSkill(val source: String, val name: String, val description: String = "", val installedId: String? = null) {
    /** The id it has once installed: the host's, or its lowercased folder from a host before 2.56.2. */
    val installedSkillId: String get() = installedId ?: source.lowercase()
}

/** The agents the Extensions page lists whose names hold [query]: on the computer, ready to be set up there, or in the catalog. */
fun List<AgentBackend>.marketAgents(query: String): List<AgentBackend> =
    filter { (it.available || it.installed || it.curated) && it.name.contains(query, ignoreCase = true) }

/** Where an agent stands on the computer, as its card and the search say it. [install]: its install's latest run there. */
fun AgentBackend.marketStatus(install: AgentSetup?): String =
    // A failed run says so until the agent is there after all.
    install?.takeIf { it.isLive || !installed }?.statusPhrase ?: when {
        !installed && curated -> "Not installed"
        needsNode -> "Needs Node.js"
        !installed -> "Sets up on first use"
        signedIn == false -> "Not signed in"
        else -> "Installed"
    }

/** The skills whose name or description holds [query]. */
fun List<MarketSkill>.matching(query: String): List<MarketSkill> = filter { it.name.contains(query, true) || it.description.contains(query, true) }

/** Registry metadata stays in memory. The Extensions tabs scroll through it. */
data class CatalogPage<T>(val items: List<T> = emptyList()) {
    fun append(page: List<T>, id: (T) -> String): CatalogPage<T> {
        val known = items.mapTo(mutableSetOf(), id)
        return copy(items = items + page.filter { known.add(id(it)) })
    }
}
