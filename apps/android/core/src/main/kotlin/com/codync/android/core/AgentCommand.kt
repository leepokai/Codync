package com.codync.android.core

import kotlinx.serialization.Serializable

/**
 * One of an agent's own `/` commands, as the agent lists them (ACP `available_commands_update`); [hint] is what to type after the
 * name. [skill]: one of the agent's skills whose SKILL.md the host found, which the host hands to the agent ("read this first") when
 * a message names it later in the text, so it is listed and drawn as a skill there too; a leading one runs as the agent's own.
 */
@Serializable
data class AgentCommand(val name: String = "", val description: String = "", val hint: String? = null, val skill: Boolean = false)
