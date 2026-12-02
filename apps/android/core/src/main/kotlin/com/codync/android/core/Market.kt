package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.SerialName

@Serializable data class InstalledConnector(val id: String, val name: String, val description: String = "",
    val registryName: String? = null, val kind: String, val command: String? = null, val url: String? = null,
    val keys: List<String> = emptyList(), val logo: String? = null, val auth: String? = null,
    /** Set up with a saved token where it could sign in instead (GitHub); older hosts leave it out. */
    val canSignIn: Boolean = false) {
    val needsSignIn: Boolean get() = auth == "signedOut"
}
@Serializable data class InstalledSkill(val id: String, val name: String, val description: String = "", val source: String, val path: String)
data class PluginListing(val connectors: List<InstalledConnector>, val skills: List<InstalledSkill>) {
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

/** Registry metadata stays in memory. The Extensions tabs scroll through it. */
data class CatalogPage<T>(val items: List<T> = emptyList()) {
    fun append(page: List<T>, id: (T) -> String): CatalogPage<T> {
        val known = items.mapTo(mutableSetOf(), id)
        return copy(items = items + page.filter { known.add(id(it)) })
    }
}
