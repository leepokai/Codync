package com.codync.android

import com.codync.android.core.AppVersion
import com.codync.android.core.Bot
import com.codync.android.core.FastModeState
import com.codync.android.core.GroupFastMode
import com.codync.android.core.InstalledSkill
import com.codync.android.core.fastModeDetail
import com.codync.android.core.fastModeState
import com.codync.android.core.runningAgent

/**
 * A command in the composer's `/` list (iOS `SlashCommand`): Fast mode, one of the bot's skills, or one of its agent's own
 * commands ([agent]: the agent that lists it, whose logo marks the row).
 */
internal data class SlashCommand(val name: String, val icon: String, val title: String, val detail: String, val warning: Boolean,
    val skill: String? = null, val agent: String? = null, val side: Boolean = false) {
    /** Picking it fills in `/<name> ` rather than running it. */
    val fills: Boolean get() = skill != null || agent != null || side
}

/**
 * Where a `/` list may show (iOS `SlashTrigger.Place`): a draft that is just `/partial` lists everything; mid-text only skills,
 * since built-in and agent commands only work at the start of a message.
 */
internal enum class SlashPlace { WholeDraft, MidText }

/**
 * A `/` being typed at the caret (iOS `SlashTrigger`): the `/` starts the text or follows whitespace (so `and/or` and URLs don't
 * count), no whitespace between it and the caret, and the caret ends the text or sits before whitespace. [start] is the `/`'s
 * index, [end] the caret's.
 */
internal data class SlashTrigger(val start: Int, val end: Int, val query: String, val place: SlashPlace) {
    /**
     * [text] with `/<name>` in place of what was typed, then a space unless whitespace already follows, and the caret after that
     * space.
     */
    fun fill(name: String, text: String): Pair<String, Int> {
        val spaced = end < text.length && text[end].isWhitespace()
        val before = text.substring(0, start) + "/$name" + (if (spaced) text[end].toString() else " ")
        return before + text.substring(if (spaced) end + 1 else end) to before.length
    }

    companion object {
        /** The trigger at [caret] in [text], if any. */
        fun at(text: String, caret: Int): SlashTrigger? {
            if (caret !in 0..text.length || caret < text.length && !text[caret].isWhitespace()) return null
            val slash = text.substring(0, caret).indexOfLast { it == '/' || it.isWhitespace() }
            if (slash < 0 || text[slash] != '/' || slash > 0 && !text[slash - 1].isWhitespace()) return null
            val place = if (slash == 0 && caret == text.length) SlashPlace.WholeDraft else SlashPlace.MidText
            return SlashTrigger(slash, caret, text.substring(slash + 1, caret), place)
        }
    }
}

/** The first host that answers `/side` off to the side; an older one would run it as a turn of the bot's. */
private const val SIDE_HOST = "2.55.0"

/** The first host that reads a `/<skill id>` later in a message too; an older one reads only one starting it. */
private const val MID_TEXT_SKILL_HOST = "2.56.3"

/**
 * The composer's `/` commands, listed while the draft is just `/partial` (mid-text, after a space: the skills alone), the same
 * in a group (iOS `SlashCommands`): Fast mode runs here (a group's on each member; a new session is in the bot's menu); a skill
 * fills in `/<id> `, which the host turns into
 * "read this skill first". A bot's own chat then lists its agent's commands (`agentCommands`), which fill in `/<name> ` and
 * reach the agent as typed.
 */
internal object SlashCommands {
    /** The command name being typed after a leading `/`, before any space. */
    fun query(draft: String): String? = if (draft.startsWith("/") && draft.none(Char::isWhitespace)) draft.drop(1) else null

    /**
     * Built-in commands, then the skills the bot has on (a group's: any member's), whose name or title holds `query`, then a bot's
     * agent's own commands whose name holds it. `members` are a group's bots; [hostVersion] is the computer's host's. Mid-text
     * ([place]), only those skills, and none on a host that reads a skill only at a message's start.
     */
    fun list(bot: Bot, query: String, skills: List<InstalledSkill>, members: List<Bot> = emptyList(), hostVersion: String? = null,
        place: SlashPlace = SlashPlace.WholeDraft): List<SlashCommand> {
        val group = bot.kind == "group"
        val owners = if (group) members else listOf(bot)
        val own = skills.filter { skill -> owners.any { skill.id in it.skills } }.map { SlashCommand(it.id, "book.pages", it.name, it.description, false, it.id) }
        val matches = { command: SlashCommand -> query.isEmpty() || command.name.contains(query, true) || command.title.contains(query, true) }
        if (place == SlashPlace.MidText) {
            return if (hostVersion != null && AppVersion.isBelow(hostVersion, MID_TEXT_SKILL_HOST)) emptyList() else own.filter(matches)
        }
        val codync = (builtIn(bot, members, hostVersion) + own).filter(matches)
        val agent = if (group) emptyList() else bot.agentCommands.map {
            SlashCommand(it.name, "", it.name, it.description.ifEmpty { it.hint.orEmpty() }, false, agent = bot.runningAgent)
        }
        return codync + agent.filter { query.isEmpty() || it.name.contains(query, true) }
    }

    /** The list in runs by where each command comes from: Codync (a null agent), or the agent that lists it (iOS `groups`). */
    fun groups(commands: List<SlashCommand>): List<Pair<String?, List<SlashCommand>>> =
        commands.fold(mutableListOf<Pair<String?, MutableList<SlashCommand>>>()) { groups, command ->
            if (groups.isNotEmpty() && groups.last().first == command.agent) groups.last().second += command
            else groups += command.agent to mutableListOf(command)
            groups
        }

    /** A draft that is just a built-in command (`/fast`): sending it runs the command. */
    fun builtIn(bot: Bot, draft: String, members: List<Bot> = emptyList(), hostVersion: String? = null): SlashCommand? =
        query(draft.trim())?.let { name -> builtIn(bot, members, hostVersion).firstOrNull { it.name == name } }

    /** Fast mode, while the bot (or a member of the group) shows it; in a bot's own chat, then a side question. */
    private fun builtIn(bot: Bot, members: List<Bot>, hostVersion: String?): List<SlashCommand> {
        if (bot.kind == "group") {
            val group = GroupFastMode(members)
            return if (group.members.isEmpty()) emptyList() else listOf(fast(group.detail, group.state))
        }
        val fast = if (bot.fastModeShown) listOf(fast(bot.fastModeDetail, bot.fastModeState)) else emptyList()
        // A host command: one read-only question from the chat so far; a group has no single chat to ask about.
        if (hostVersion != null && AppVersion.isBelow(hostVersion, SIDE_HOST)) return fast
        return fast + SlashCommand("side", "questionmark.circle", "Side question",
            "Ask one question about the chat so far, without tools or a new turn (Claude Code bots)", false, side = true)
    }

    private fun fast(detail: String, state: FastModeState) =
        SlashCommand("fast", "bolt", "Fast mode", detail, state == FastModeState.Refused)
}

/**
 * The `@partial` being typed at the end of a group's draft, if any. A member's full name and its space end it, so the list
 * doesn't stay up for a longer name that holds this one.
 */
internal fun mentionQuery(draft: String, members: List<Bot>): String? {
    val at = draft.lastIndexOf('@')
    if (at < 0 || at > 0 && !draft[at - 1].isWhitespace()) return null
    val query = draft.substring(at + 1)
    if (query.firstOrNull()?.isWhitespace() == true || query.contains('\n') || query.length > 24) return null
    return query.takeUnless { members.any { query.equals("${it.name} ", ignoreCase = true) } }
}
