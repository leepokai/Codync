package com.codync.android

import com.codync.android.core.AppVersion
import com.codync.android.core.Bot
import com.codync.android.core.CommandSource
import com.codync.android.core.InstalledSkill
import com.codync.android.core.runningAgent

/**
 * A command in the composer's `/` list (iOS `SlashCommand`), drawn as a capsule where it acts ([SlashCommands.capsuleWords]): a
 * built-in, one of the bot's skills, or one of its agent's own commands ([agent]: the agent that lists it, whose heading names it).
 * [icon]: the symbol of where it comes from, the same in the list, the box and a sent bubble; [logo]: the agent whose logo shows in its
 * place, for the agent's own commands and skills ([CommandIcon]). [skill]: the skill's id, for Codync's
 * skills and the agent's own the host hands over by file (`AgentCommand.skill`). [newSession]: `/new`, which runs here; every other
 * command fills in `/<name> `.
 */
internal data class SlashCommand(val name: String, val icon: String, val title: String, val detail: String,
    val skill: String? = null, val agent: String? = null, val newSession: Boolean = false, val logo: String? = null) {
    /** A skill is listed mid-text and a capsule there too; other commands only leading the message. */
    val isSkill: Boolean get() = skill != null
    /** One of Codync's skills, the only kind the host reads leading a message with more skills after it. */
    val isCodyncSkill: Boolean get() = isSkill && agent == null
}

/**
 * The symbol an agent's command of this source shows; none for the agent's own commands and skills, which show its logo (iOS
 * `AgentCommand.Source.symbol`, docs/design/visual-language.md).
 */
internal val CommandSource.symbol: String? get() = when (this) {
    CommandSource.Command, CommandSource.Skill -> null
    CommandSource.Plugin -> "puzzlepiece.extension"
    CommandSource.Mcp -> "point.3.connected.trianglepath.dotted"
}

/** A command that starts a sent message, shown as its capsule, and the words after it and its space. */
internal data class LeadingCommand(val command: SlashCommand, val rest: String)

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
private const val MID_TEXT_SKILL_HOST = "2.57.1"

/** The first host that draws `/new`'s New session divider; with an older one only the bot menu's confirmed New session shows. */
private const val NEW_SESSION_HOST = "2.57.3"

/**
 * The composer's `/` commands, listed while the draft is just `/partial` (mid-text, after a space: the skills alone, Codync's and
 * the agent's own), the same in a group (skills only; iOS `SlashCommands`): `/new` runs here (the bot menu's New session); a skill
 * fills in `/<id> `, which the host turns into "read this skill first". A bot's own chat then lists its
 * agent's commands (`agentCommands`), which fill in `/<name> ` and reach the agent as typed.
 */
internal object SlashCommands {
    /** The command name being typed after a leading `/`, before any space. */
    fun query(draft: String): String? = if (draft.startsWith("/") && draft.none(Char::isWhitespace)) draft.drop(1) else null

    /**
     * Built-in commands, then the skills the bot has on (a group's: any member's), whose name or title holds `query`, then a bot's
     * agent's own commands whose name holds it. `members` are a group's bots; [hostVersion] is the computer's host's, and
     * [planThreads] whether it opens plan threads (`hello.planThreads`). Mid-text ([place]), only the skills (the agent's too,
     * under its heading), and none on a host that reads a skill only at a message's start. [inThread]: a task's thread, where
     * Codync's own commands (`/side`, `/new`, `/plan`, the bot's own chat's) don't run, so only the skills and the agent's commands
     * are there (the desktop's `chatCommands`).
     */
    fun list(bot: Bot, query: String, skills: List<InstalledSkill>, members: List<Bot> = emptyList(), hostVersion: String? = null,
        place: SlashPlace = SlashPlace.WholeDraft, planThreads: Boolean = false, inThread: Boolean = false): List<SlashCommand> {
        val group = bot.kind == "group"
        val owners = if (group) members else listOf(bot)
        val own = skills.filter { skill -> owners.any { skill.id in it.skills } }.map { SlashCommand(it.id, "book.pages", it.name, it.description, it.id) }
        val matches = { command: SlashCommand -> query.isEmpty() || command.name.contains(query, true) || command.title.contains(query, true) }
        val agent = if (group) emptyList() else bot.agentCommands.map {
            val symbol = it.source.symbol
            SlashCommand(it.name, symbol ?: "terminal", it.name, it.description.ifEmpty { it.hint.orEmpty() },
                skill = if (it.skill) it.name else null, agent = bot.runningAgent, logo = if (symbol == null) bot.runningAgent else null)
        }.filter { query.isEmpty() || it.name.contains(query, true) }
        if (place == SlashPlace.MidText) {
            return if (readsMidText(hostVersion)) own.filter(matches) + agent.filter { it.isSkill } else emptyList()
        }
        return ((if (inThread) emptyList() else builtIn(bot, hostVersion, planThreads)) + own).filter(matches) + agent
    }

    /** The list in runs by where each command comes from: Codync (a null agent), or the agent that lists it (iOS `groups`). */
    fun groups(commands: List<SlashCommand>): List<Pair<String?, List<SlashCommand>>> =
        commands.fold(mutableListOf<Pair<String?, MutableList<SlashCommand>>>()) { groups, command ->
            if (groups.isNotEmpty() && groups.last().first == command.agent) groups.last().second += command
            else groups += command.agent to mutableListOf(command)
            groups
        }

    /**
     * `/<name> rest` (or just `/<name>`) for one of [commands]: drawn as one capsule leading a sent bubble, while the text itself
     * stays as typed (iOS `SlashCommands.leading`).
     */
    fun leading(text: String, commands: List<SlashCommand>): LeadingCommand? {
        val match = LEADING.find(text) ?: return null
        val command = commands.firstOrNull { it.name == match.groupValues[1] } ?: return null
        return LeadingCommand(command, text.substring(match.value.length))
    }

    /** Whether the computer's host reads a skill later in a message (an unknown version is taken as current). */
    fun readsMidText(hostVersion: String?): Boolean = hostVersion == null || !AppVersion.isBelow(hostVersion, MID_TEXT_SKILL_HOST)

    /** Every command that can start a message to [bot] (its `/` list, unfiltered; [inThread], its threads'): what a capsule may stand
     *  for (iOS `all`). */
    fun all(bot: Bot, state: AppState, inThread: Boolean = false): List<SlashCommand> =
        list(bot, "", state.plugins?.skills.orEmpty(), bot.memberBots(state.bots), state.hello?.text("version"), planThreads = state.planThreads,
            inThread = inThread)

    /** [capsuleWords] of [text], each with the command it stands for. */
    fun marks(text: String, commands: List<SlashCommand>, later: Boolean): List<CommandMark> = capsuleWords(text, commands, later).mapNotNull { range ->
        val name = text.substring(range.first + 1, range.last + 1)
        commands.firstOrNull { it.name == name }?.let { CommandMark(range, it) }
    }

    /**
     * The `/<name>` words of [text] drawn as capsules (the desktop's `draftPieces`, the host's `asked_ids`; iOS `capsuleWords`): each
     * starts the text or follows whitespace and runs to the next whitespace. Leading the text, any of [commands]; later in it only a
     * skill, and only when the text starts with no `/name` or with Codync's skill (the host sends a message led by any other command
     * as typed, so nothing later asks); with [later] false only a leading one.
     */
    fun capsuleWords(text: String, commands: List<SlashCommand>, later: Boolean): List<IntRange> {
        val words = mutableListOf<IntRange>()
        var start = 0
        for (i in 0..text.length) {
            if (i < text.length && !text[i].isWhitespace()) continue
            val word = text.substring(start, i)
            if (word.startsWith("/")) {
                val command = commands.firstOrNull { it.name == word.drop(1) }
                if (start == 0) {
                    if (command == null) return emptyList()
                    words += start until i
                    if (!command.isCodyncSkill) return words
                } else if (later && command?.isSkill == true) words += start until i
            }
            start = i + 1
        }
        return words
    }

    /**
     * Backspace at the end of a capsule ([capsuleWords] of [old], with [later] as there) takes the whole word, as the desktop's
     * capsule goes (iOS `wholeCommandDeleted`): [new] is [old] less that word's last character. The text without the word, and where
     * the caret goes.
     */
    fun wholeCommandDeleted(old: String, new: String, commands: List<SlashCommand>, later: Boolean): Pair<String, Int>? {
        if (new.length != old.length - 1) return null
        val cut = old.indices.firstOrNull { it >= new.length || old[it] != new[it] } ?: return null
        if (old.removeRange(cut, cut + 1) != new) return null
        val word = capsuleWords(old, commands, later).firstOrNull { it.last == cut } ?: return null
        return old.removeRange(word) to word.first
    }

    private val LEADING = Regex("^/(\\S+)(?: |$)")

    /** A draft that is just a built-in command (`/new`): sending it runs the command. */
    fun builtIn(bot: Bot, draft: String, hostVersion: String? = null, planThreads: Boolean = false): SlashCommand? =
        query(draft.trim())?.let { name -> builtIn(bot, hostVersion, planThreads).firstOrNull { it.name == name } }

    /** In a bot's own chat, a side question, a new session and, on a host with plan threads ([planThreads]), a plan; a group has
     *  none. Fast mode isn't one: the model panel and the bot's settings set it. */
    private fun builtIn(bot: Bot, hostVersion: String?, planThreads: Boolean): List<SlashCommand> {
        if (bot.kind == "group") return emptyList()
        // A host command: one read-only question from the chat so far; a group has no single chat to ask about.
        val side = if (hostVersion != null && AppVersion.isBelow(hostVersion, SIDE_HOST)) emptyList()
        else listOf(SlashCommand("side", "questionmark.circle", "Side question",
            "Ask one question about the chat so far, without tools or a new turn"))
        // The bot menu's New session, typed: no confirm, typing it is the ask.
        val newSession = if (hostVersion != null && AppVersion.isBelow(hostVersion, NEW_SESSION_HOST)) emptyList()
        else listOf(SlashCommand("new", "arrow.counterclockwise", "New session",
            "Start over with a fresh context; the messages above stay in the chat", newSession = true))
        return side + newSession + listOfNotNull(PLAN_COMMAND.takeIf { planThreads })
    }

    /** `/plan <topic>`: a plan thread that reads and plans with the user before any work starts. */
    private val PLAN_COMMAND = SlashCommand("plan", "list.bullet.clipboard", "Plan",
        "Plan it in a read-only thread before any work starts")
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
