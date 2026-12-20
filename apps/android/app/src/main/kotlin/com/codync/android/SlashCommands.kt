package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.CommandSource
import com.codync.android.core.InstalledSkill
import com.codync.android.core.PlanUnavailable
import com.codync.android.core.runningAgent

/**
 * A command in the composer's `/` list (iOS `SlashCommand`), drawn as a capsule where it acts ([SlashCommands.capsuleWords]): a
 * built-in, one of the bot's skills, or one of its agent's own commands ([agent]: the agent that lists it, whose heading names it).
 * [icon]: the symbol of where it comes from, the same in the list, the box and a sent bubble; [logo]: the agent whose logo shows in its
 * place, for the agent's own commands and skills ([CommandIcon]). [skill]: the skill's id, for Codync's
 * skills and the agent's own the host hands over by file (`AgentCommand.skill`). [newSession]: `/new`, which runs here; [context]:
 * `/codync-context`, which opens the Context sheet; every other command fills in `/<name> `.
 */
internal data class SlashCommand(val name: String, val icon: String, val title: String, val detail: String,
    val skill: String? = null, val agent: String? = null, val newSession: Boolean = false, val context: Boolean = false,
    val logo: String? = null) {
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

/** A piece of a sent message's text ([SlashCommands.sentPieces]): its words, or a command word drawn as its capsule (iOS `SentPiece`). */
internal sealed interface SentPiece {
    data class Words(val text: String) : SentPiece
    /** [label] is what the capsule shows; [start], where its `/` is in the text. */
    data class Capsule(val command: SlashCommand, val label: String, val start: Int) : SentPiece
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
     * agent's own commands whose name holds it. `members` are a group's bots, and [planThreads] whether the computer opens plan
     * threads (`hello.planThreads`). Mid-text ([place]), only the skills (the agent's too, under its heading). [inThread]: a task's thread, where
     * Codync's own chat commands (`/side`, `/new`, `/plan`) don't run; `/codync-context` still does, so the thread can open
     * its Context sheet.
     */
    fun list(bot: Bot, query: String, skills: List<InstalledSkill>, members: List<Bot> = emptyList(),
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
            return own.filter(matches) + agent.filter { it.isSkill }
        }
        val builtins = if (inThread) (if (bot.kind == "group") emptyList() else listOf(CONTEXT_COMMAND)) else builtIn(bot, planThreads)
        return (builtins + own).filter(matches) + agent
    }

    /** The list in runs by where each command comes from: Codync (a null agent), or the agent that lists it (iOS `groups`). */
    fun groups(commands: List<SlashCommand>): List<Pair<String?, List<SlashCommand>>> =
        commands.fold(mutableListOf<Pair<String?, MutableList<SlashCommand>>>()) { groups, command ->
            if (groups.isNotEmpty() && groups.last().first == command.agent) groups.last().second += command
            else groups += command.agent to mutableListOf(command)
            groups
        }

    /**
     * A sent message's text as its bubble draws it, in one run so the words wrap under a leading capsule: the words, and each of [marks]
     * as its capsule with what it shows, the title leading the text and the name later on (iOS `sentPieces`, desktop `sentPieces`). A
     * title's spaces don't break, so a line never ends inside the capsule.
     */
    fun sentPieces(text: String, marks: List<CommandMark>): List<SentPiece> {
        val pieces = mutableListOf<SentPiece>()
        var done = 0
        marks.forEach { (range, command) ->
            if (done < range.first) pieces += SentPiece.Words(text.substring(done, range.first))
            val label = if (range.first == 0) command.title.replace(' ', '\u00A0') else text.substring(range.first + 1, range.last + 1)
            pieces += SentPiece.Capsule(command, label, range.first)
            done = range.last + 1
        }
        if (done < text.length) pieces += SentPiece.Words(text.substring(done))
        return pieces
    }

    /** Every command that can start a message to [bot] (its `/` list, unfiltered; [inThread], its threads'): what a capsule may stand
     *  for (iOS `all`). */
    fun all(bot: Bot, state: AppState, inThread: Boolean = false): List<SlashCommand> =
        list(bot, "", state.plugins?.skills.orEmpty(), bot.memberBots(state.bots), planThreads = state.planThreads,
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
     * capsule goes (iOS `wholeCommandDeleted`): [new] is [old] less one run of characters that takes that word's last character
     * but not its start. Two backspaces the field reports as one change (a busy main thread, a hardware keyboard's quick presses:
     * the capsule's space and its end) count too. [caret] is where the field put the caret after the change: the text alone
     * can't tell which run went (`/pdf f` less `f ` or less ` f`, `/pdf /pdf` less either word), so the run must start there;
     * null (no caret known) takes the first run that fits. The text without the word or that run, and where the caret goes.
     */
    fun wholeCommandDeleted(old: String, new: String, caret: Int?, commands: List<SlashCommand>, later: Boolean): Pair<String, Int>? {
        val count = old.length - new.length
        if (count <= 0) return null
        // Where the run may start: from the end both share back to their first difference (`/pdf foo` less `f ` or
        // less ` f` both read `/pdfoo`), so a run that ends a capsule is found even when it isn't the leftmost one.
        val first = old.zip(new).takeWhile { (a, b) -> a == b }.size
        val last = new.length - old.reversed().zip(new.reversed()).takeWhile { (a, b) -> a == b }.size
        if (last > first) return null
        for (word in capsuleWords(old, commands, later)) {
            val earliest = maxOf(last, word.first + 1, word.last + 1 - count)
            val cut = caret ?: earliest
            if (cut in earliest..minOf(first, word.last)) return old.substring(0, word.first) + new.substring(cut) to word.first
        }
        return null
    }

    /** A draft that is just a built-in command (`/new`): sending it runs the command. */
    fun builtIn(bot: Bot, draft: String, planThreads: Boolean = false, inThread: Boolean = false): SlashCommand? {
        val name = query(draft.trim()) ?: return null
        if (inThread) return CONTEXT_COMMAND.takeIf { bot.kind != "group" && name == CONTEXT_COMMAND.name }
        return builtIn(bot, planThreads).firstOrNull { it.name == name }
    }

    /** In a bot's own chat, a side question, a new session, Context, and, on a host with plan threads ([planThreads]), a plan (held back
     *  where its chat opens none, `planUnavailable`); a group has none. Fast mode isn't one: the model panel and the bot's
     *  settings set it. */
    private fun builtIn(bot: Bot, planThreads: Boolean): List<SlashCommand> {
        if (bot.kind == "group") return emptyList()
        // A host command: one read-only question from the chat so far, in the OS sandbox; a group has no single chat to ask
        // about. Where no sandbox holds the bot's agent, the row says why (the host's words, as on every client).
        val side = SlashCommand("side", "questionmark.circle", "Side question",
            bot.sideUnavailable ?: "Ask one question about the chat so far, read only, without a new turn")
        // The bot menu's New session, typed: no confirm, typing it is the ask.
        val newSession = SlashCommand("new", "arrow.counterclockwise", "New session",
            "Start over with a fresh context; the messages above stay in the chat", newSession = true)
        return listOf(side, newSession, CONTEXT_COMMAND) + listOfNotNull((if (bot.planUnavailable == null) PLAN_COMMAND else HELD_BACK_PLAN).takeIf { planThreads })
    }

    /** `/codync-context`: the Context sheet, without a model turn. Claude Code's own `/context` stays reachable. */
    val CONTEXT_COMMAND = SlashCommand("codync-context", "chart.bar", "Context",
        "What this chat is carrying, without a model turn", context = true)

    /** `/plan <topic>`: a plan thread that reads and plans with the user before any work starts. */
    val PLAN_COMMAND = SlashCommand("plan", "list.bullet.clipboard", "Plan",
        "Plan it in a read-only thread before any work starts")

    /** `/plan` where the bot's chat opens no plan thread: still listed, saying so; picking it shows why (iOS `heldBackPlan`). */
    val HELD_BACK_PLAN = PLAN_COMMAND.copy(detail = PlanUnavailable.ITEM_DETAIL)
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
