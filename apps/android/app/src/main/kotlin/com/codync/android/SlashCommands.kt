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
    /** A skill shows as a chip where its `/<id>` leads the message (desktop: anywhere); other commands stay text. */
    val isSkill: Boolean get() = skill != null
}

/** A skill that starts a text, shown as its chip, and the words after it and its space. */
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
            // After whitespace, or right after a leading chip (its mark, [ChipField.MARK]).
            if (slash < 0 || text[slash] != '/' || slash > 0 && !text[slash - 1].isWhitespace() && text[slash - 1].toString() != ChipField.MARK) return null
            val place = if (slash == 0 && caret == text.length) SlashPlace.WholeDraft else SlashPlace.MidText
            return SlashTrigger(slash, caret, text.substring(slash + 1, caret), place)
        }
    }
}

/** The first host that answers `/side` off to the side; an older one would run it as a turn of the bot's. */
private const val SIDE_HOST = "2.55.0"

/** The first host that reads a `/<skill id>` later in a message too; an older one reads only one starting it. */
private const val MID_TEXT_SKILL_HOST = "2.57.1"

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
            return if (readsMidText(hostVersion)) own.filter(matches) else emptyList()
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

    /**
     * `/<id> rest` (or just `/<id>`) for a skill in [commands]: drawn as one chip leading the composer and a sent bubble, while the
     * text itself stays as typed (iOS `SlashCommands.chip`).
     */
    fun chip(text: String, commands: List<SlashCommand>): LeadingCommand? {
        val match = CHIP.find(text) ?: return null
        val command = commands.firstOrNull { it.name == match.groupValues[1] && it.isSkill } ?: return null
        return LeadingCommand(command, text.substring(match.value.length))
    }

    /** Whether the computer's host reads a skill later in a message (an unknown version is taken as current). */
    fun readsMidText(hostVersion: String?): Boolean = hostVersion == null || !AppVersion.isBelow(hostVersion, MID_TEXT_SKILL_HOST)

    /** Every command that can start a message to [bot] (its `/` list, unfiltered): what a chip may stand for (iOS `all`). */
    fun all(bot: Bot, state: AppState): List<SlashCommand> =
        list(bot, "", state.plugins?.skills.orEmpty(), bot.memberBots(state.bots), state.hello?.text("version"))

    /**
     * The `/<id>` words of [text] naming one of [skills] (the desktop's `draftPieces`, the host's `asked_ids`; iOS `skillWords`):
     * each starts the text or follows whitespace and runs to the next whitespace. None when the text starts with another
     * `/name` (the agent's own command); with [later] false only a leading one.
     */
    fun skillWords(text: String, skills: Set<String>, later: Boolean): List<IntRange> {
        val words = mutableListOf<IntRange>()
        var start = 0
        for (i in 0..text.length) {
            if (i < text.length && !text[i].isWhitespace()) continue
            val word = text.substring(start, i)
            if (word.startsWith("/")) {
                if (word.drop(1) in skills && (start == 0 || later)) words += start until i
                else if (start == 0) return emptyList()
            }
            start = i + 1
        }
        return words
    }

    /** The composer's chip: only once the command's space is typed (`/<name>` alone is still being written). */
    fun draftChip(text: String, commands: List<SlashCommand>): LeadingCommand? =
        chip(text, commands)?.takeIf { text.startsWith("/${it.command.name} ") }

    /**
     * Backspace at the end of a `/<id>` word naming one of [skills] (later in the text; a leading one is a chip) takes the whole
     * word, as the desktop's chip goes (iOS `wholeSkillDeleted`): [new] is [old] less that word's last character. The text without
     * the word, and where the caret goes.
     */
    fun wholeSkillDeleted(old: String, new: String, skills: Set<String>): Pair<String, Int>? {
        if (new.length != old.length - 1) return null
        val cut = old.indices.firstOrNull { it >= new.length || old[it] != new[it] } ?: return null
        if (old.removeRange(cut, cut + 1) != new || cut + 1 < old.length && !old[cut + 1].isWhitespace()) return null
        var start = cut
        while (start > 0 && !old[start - 1].isWhitespace() && old[start - 1].toString() != ChipField.MARK) start--
        if (start >= cut || old[start] != '/' || old.substring(start + 1, cut + 1) !in skills) return null
        return old.removeRange(start, cut + 1) to start
    }

    private val CHIP = Regex("^/(\\S+)(?: |$)")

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
 * The composer's field while a skill's chip leads it (iOS `ComposerText`): [MARK] and the words after the command's space.
 * The soft keyboard's Backspace at the words' start deletes the mark, which takes the chip away (a field reports no
 * Backspace on nothing). The draft stays `/<name> words`.
 */
internal object ChipField {
    /** The zero-width mark before the words while a chip leads the box. Never part of the draft. */
    const val MARK = "\u200B"

    /** What [shown] in the field, with [chip] before it, means as the draft. */
    fun draft(chip: SlashCommand?, shown: String): String =
        chip?.let { "/${it.name} " + shown.replace(MARK, "") } ?: shown.removePrefix(MARK)

    /** The chip and the field's text that show the draft [value]: its leading command and space as the chip. */
    fun show(value: String, commands: List<SlashCommand>): Pair<SlashCommand?, String> =
        SlashCommands.draftChip(value, commands)?.let { it.command to MARK + it.rest } ?: (null to value)

    /** What an edit that left [shown] in the field did. */
    sealed interface Edit {
        data object Keep : Edit
        /** Typed in front of the mark: the mark goes back to the start. */
        data object MarkMoved : Edit
        /** The mark deleted: the chip goes, the words stay. */
        data object Removed : Edit
        /** A skill's whole `/<id>` and its space typed out: it becomes the chip. */
        data object Typed : Edit
        /** Backspace at the end of a skill's word later in the text ([SlashCommands.wholeSkillDeleted]): [rest] and the caret. */
        data class WordDeleted(val rest: String, val caret: Int) : Edit
    }

    /** What an edit from [old] to [shown] did, with [chip] leading the box. */
    fun edited(chip: SlashCommand?, old: String, shown: String, commands: List<SlashCommand>): Edit = when {
        chip == null && SlashCommands.draftChip(shown, commands) != null -> Edit.Typed
        chip != null && !shown.startsWith(MARK) -> if (MARK in shown) Edit.MarkMoved else Edit.Removed
        else -> SlashCommands.wholeSkillDeleted(old, shown, commands.filter { it.isSkill }.mapTo(HashSet()) { it.name })
            ?.let { (rest, caret) -> Edit.WordDeleted(rest, caret) } ?: Edit.Keep
    }

    /** Where the selection [start]..[end] goes so the caret never rests in front of the mark, or null where it may stay. */
    fun keepOffMark(chip: SlashCommand?, shown: String, start: Int, end: Int): Pair<Int, Int>? =
        if (chip != null && shown.startsWith(MARK) && start == 0) 1 to maxOf(1, end) else null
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
