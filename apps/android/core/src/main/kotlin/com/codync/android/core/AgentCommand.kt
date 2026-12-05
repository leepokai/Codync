package com.codync.android.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/**
 * One of an agent's own `/` commands, as the agent lists them (ACP `available_commands_update`); [hint] is what to type after the
 * name. [skill]: one of the agent's skills whose SKILL.md the host found, which the host hands to the agent ("read this first") when
 * a message names it later in the text, so it is listed and drawn as a skill there too; a leading one runs as the agent's own.
 * [sourceName]: the host's `source`, read through [source].
 */
@Serializable
data class AgentCommand(val name: String = "", val description: String = "", val hint: String? = null, val skill: Boolean = false,
    @SerialName("source") val sourceName: String? = null) {
    /** Where it comes from (iOS `AgentCommand.Source`); from a host older than `source` (or one this app doesn't know): [skill]'s. */
    val source: CommandSource get() =
        CommandSource.entries.firstOrNull { it.name.lowercase() == sourceName } ?: if (skill) CommandSource.Skill else CommandSource.Command
}

/** Where one of the agent's commands comes from, for the symbol its row and capsule show (host `CommandSource`). */
enum class CommandSource { Command, Skill, Plugin, Mcp }
