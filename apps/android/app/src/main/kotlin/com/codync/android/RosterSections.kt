package com.codync.android

import android.content.Context
import androidx.core.content.edit
import com.codync.android.core.AppVersion
import com.codync.android.core.Bot
import com.codync.android.core.MergedBot
import com.codync.android.core.mergedRoster
import com.codync.android.core.NotificationDot
import com.codync.android.core.highestDot
import com.codync.android.core.StatusGroup
import com.codync.android.core.ThreadGrouping
import com.codync.android.core.statusGroup
import java.text.Collator
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** One line of the roster as it shows: a bot, a section's header, or the "Bots" label
 *  (docs/features/computer-order.md#bot-order). */
internal sealed interface RosterLine {
    val key: String

    data class Row(val bot: Bot) : RosterLine {
        override val key: String get() = bot.id
    }

    /** [count] and [dot] (the highest of their chats') cover the section's unpinned bots, the ones shown under it. */
    data class Header(val name: String, val count: Int, val dot: NotificationDot?, val folded: Boolean) : RosterLine {
        override val key: String get() = "section:$name"
    }

    /** The plain "Bots" label over the bots in no section. */
    data object Label : RosterLine {
        override val key: String get() = "label:bots"
    }

    /** With Group by status on, the heading over a status group of the bots in no section, and how many it has. */
    data class Status(val group: StatusGroup, val count: Int) : RosterLine {
        override val key: String get() = "status:${group.name}"
    }
}

/** The status group a bot is grouped by with Group by status on (desktop `rosterStatus`): none for a pinned bot or one in
 *  a section, which stay where the user put them. */
internal fun rosterStatus(bot: Bot): StatusGroup? = if (bot.pinned || bot.section != null) null else bot.statusGroup

/**
 * The sorted [roster] as it shows: the pinned bots, then each section by name (its header, then its
 * bots in roster order unless it's [folded]), then bots without a section, under [RosterLine.Label]
 * when there are sections. A pinned bot shows only on top. Grouped [byStatus], the bots without a section show under a
 * heading per [group] (empty ones left out), each in roster order.
 */
internal fun rosterLines(roster: List<Bot>, folded: Set<String>, order: List<String> = emptyList(), moving: Boolean = false,
    byStatus: Boolean = false, group: (Bot) -> StatusGroup? = ::rosterStatus): List<RosterLine> = buildList {
    val (pinned, unpinned) = roster.partition { it.pinned }
    val sections = unpinned.groupBy(Bot::section)
    pinned.forEach { add(RosterLine.Row(it)) }
    val custom = sectionNames(unpinned)
    val names = orderedSections(custom + if (sections[null].isNullOrEmpty()) emptyList() else listOf(""), order)
    for (name in names) {
        if (name.isEmpty()) {
            if (custom.isNotEmpty()) add(RosterLine.Label)
            if (moving) continue
            val rest = sections[null].orEmpty()
            if (!byStatus) rest.forEach { add(RosterLine.Row(it)) }
            else for ((group, bots) in rest.groupBy { group(it) ?: it.statusGroup }.toSortedMap()) {
                add(RosterLine.Status(group, bots.size))
                bots.forEach { add(RosterLine.Row(it)) }
            }
        } else {
            val bots = sections.getValue(name)
            val header = RosterLine.Header(name, bots.size, bots.highestDot { it.dot }, moving || name in folded)
            add(header)
            if (!header.folded) bots.forEach { add(RosterLine.Row(it)) }
        }
    }
}

/**
 * The sorted [roster]'s bots in the order they show with nothing folded: what lists every bot the way the roster does
 * (all bots' work, Search, which keeps the ones whose name has [query]).
 */
internal fun shownBots(roster: List<Bot>, order: List<String> = emptyList(), query: String = ""): List<Bot> =
    rosterLines(roster, emptySet(), order).filterIsInstance<RosterLine.Row>().map { it.bot }.filter { it.name.contains(query, ignoreCase = true) }

/** The sections [bots] are in, sorted the way the phone's language sorts ("İş" where Turkish puts it). */
internal fun sectionNames(bots: List<Bot>): List<String> = bots.mapNotNull(Bot::section).distinct().sortedWith(Collator.getInstance())

/** The sections a row's "Move to section" offers: hidden bots' too, though the roster leaves those out (iOS `BotStore.sections`). */
internal fun menuSections(bots: List<Bot>): List<String> = sectionNames(bots.filterNot(Bot::deleted))

/** Section controls (`section` on bots, `renameSection`) show on a computer that works with this app ([hostSupported]); offline they stay hidden. */
internal val AppState.supportsSections: Boolean
    get() = hostSupported

/** "Make lead agent" (`setLead`) and the lead's Delete wait for a computer that works with this app ([hostSupported]). */
internal val AppState.supportsLeadChoice: Boolean
    get() = hostSupported

/** The first computer that goes without a lead on request (`removeLead`). */
internal const val REMOVE_LEAD_HOST = "2.66.0"

/** "Remove as lead agent" (`removeLead`) shows only on a computer that has it. */
internal val AppState.supportsLeadRemoval: Boolean
    get() = hostSupported && hello?.text("version")?.let { !AppVersion.isBelow(it, REMOVE_LEAD_HOST) } == true

/** `updateBot`'s section patch: null goes as JSON null, which clears it (a missing key keeps it). */
internal fun sectionUpdate(id: String, section: String?): JsonObject = buildJsonObject { put("id", id); put("section", section) }

/** `renameSection`: every bot in [from] moves to [to], merging into a section of that name; null removes the section. */
internal fun sectionRename(from: String, to: String?): JsonObject = buildJsonObject { put("from", from); put("to", to) }

/** The most characters a section name may have (the host refuses more). */
private const val SECTION_NAME_LIMIT = 40

/** What a name field holds: at most [SECTION_NAME_LIMIT] characters (code points, as the host counts them), never cut inside a surrogate pair. */
internal fun limitSectionName(input: String): String =
    if (input.codePointCount(0, input.length) <= SECTION_NAME_LIMIT) input else input.substring(0, input.offsetByCodePoints(0, SECTION_NAME_LIMIT))

/** The section a typed [input] names: trimmed, or null when nothing but whitespace or control characters was typed (the host would clear or remove). */
internal fun sectionName(input: String): String? =
    input.trim().takeIf { name -> name.any { !it.isWhitespace() && !it.isISOControl() } }

/**
 * This device's folded sections after it renames section [from] to [to] (null removes it): a folded [from] stays folded
 * as [to], so a merge folds the section it joins; an unfolded one changes nothing.
 */
internal fun foldsAfterRename(folded: Set<String>, from: String, to: String?): Set<String> =
    if (from in folded) folded - from + listOfNotNull(to) else folded

/** This device's folded sections after the computer refused a rename that changed them from [before] to [set]: [before] again, unless they changed since. */
internal fun foldsAfterRefusal(current: Set<String>, set: Set<String>, before: Set<String>): Set<String> = if (current == set) before else current

/** A section change shown before the computer answered it (iOS `SectionMove`): bot [bot] into [to] (null: none). Told apart by identity. */
internal class SectionMove(val bot: String, val to: String?)

/** [bots] as they show while [pending] (oldest first) waits for the computer: each bot in the section its latest move put it in. */
internal fun withMoves(bots: List<Bot>, pending: List<SectionMove>): List<Bot> {
    if (pending.isEmpty()) return bots
    val sections = pending.associate { it.bot to it.to }
    return bots.map { bot -> if (bot.id in sections) bot.copy(section = sections[bot.id]) else bot }
}

/** The roster's preferences: kept on this device, never synced. */
internal fun rosterPrefs(context: Context) = context.getSharedPreferences("codync-roster", Context.MODE_PRIVATE)

/** The sections folded on this device (iOS `@AppStorage("collapsedRosterSections")`). */
internal object FoldedSections {
    private const val KEY = "collapsedRosterSections"
    fun load(context: Context): Set<String> = rosterPrefs(context).getStringSet(KEY, null).orEmpty().toSet()
    fun save(context: Context, names: Set<String>) { rosterPrefs(context).edit { putStringSet(KEY, names) } }
}

/**
 * The Bots list's Hidden section (iOS `HiddenRoster`): [owners]' hidden bots (never the plain box), each with its owner, by
 * name. Never a section the user made: one may be named "Hidden" too.
 */
internal fun <T> hiddenRoster(owners: List<T>, bots: (T) -> List<Bot>): List<Pair<T, Bot>> =
    owners.flatMap { owner -> hiddenBots(bots(owner)).map { owner to it } }
        .sortedWith(compareBy(Collator.getInstance()) { it.second.name })

/** The bots of the Hidden section, unsorted (iOS `BotStore.hiddenBots`). */
internal fun hiddenBots(bots: List<Bot>): List<Bot> = bots.filter { it.hidden && !it.plain && !it.deleted }

/** Where the Hidden section is unfolded on this device, by computer id or [MERGED] (iOS `@AppStorage("openHiddenSections")`):
 *  folded until then. */
internal object OpenHiddenSections {
    private const val KEY = "openHiddenSections"
    fun load(context: Context): Set<String> = rosterPrefs(context).getStringSet(KEY, null).orEmpty().toSet()
    fun save(context: Context, scopes: Set<String>) { rosterPrefs(context).edit { putStringSet(KEY, scopes) } }
}

/** How the Bots list lays out on this device (the desktop's `botsByComputer`, `botsByStatus` prefs, same defaults): `botsByStatus`, once
 *  Sort by status, is Group by status. */
internal object BotListLayout {
    fun byComputer(context: Context): Boolean = rosterPrefs(context).getBoolean("botsByComputer", true)
    fun setByComputer(context: Context, on: Boolean) = rosterPrefs(context).edit { putBoolean("botsByComputer", on) }
    fun byStatus(context: Context): Boolean = rosterPrefs(context).getBoolean("botsByStatus", false)
    fun setByStatus(context: Context, on: Boolean) = rosterPrefs(context).edit { putBoolean("botsByStatus", on) }
}

/**
 * [shown]'s bots (each computer's in its host's order) as one list in [saved]'s interleaving: the Bots list with Group by
 * computer off, which the Threads tab follows.
 */
internal class MergedList(shown: List<AppState>, saved: List<String>) {
    val items = mergedRoster(shown.flatMap { state -> roster(state.bots).map { MergedBot(state.computer.id, it) } }, saved)
    val bots get() = items.map(MergedBot::bot)
    // The rows hold the bots themselves, so a bot finds its computer by identity (another computer's bot may share its id).
    private val owners = java.util.IdentityHashMap<Bot, MergedBot>().apply { items.forEach { put(it.bot, it) } }

    fun owner(bot: Bot): MergedBot? = owners[bot]
}

/** How [account]'s computers' bots interleave with Group by computer off (`MergedBot.key`s, `mergedRoster`; desktop `mergedBotOrder`). */
internal object MergedBotOrder {
    private fun key(account: String) = "mergedBotOrder:$account"
    fun load(context: Context, account: String): List<String> = SectionOrders.load(context, key(account))
    fun save(context: Context, account: String, keys: List<String>) = SectionOrders.save(context, key(account), keys)
}

/** How the Threads list lays out on this device and which of its groups are folded (desktop `threadsGroup` and its sort, same defaults). */
internal object ThreadsLayout {
    fun grouping(context: Context): ThreadGrouping =
        ThreadGrouping.entries.firstOrNull { it.name == rosterPrefs(context).getString("threadsGroup", null) } ?: ThreadGrouping.Folder

    /** Sort by status became a grouping (2.57.0): a phone that had it on starts grouped by status, once. Run at app start. */
    fun moveByStatus(context: Context) {
        val prefs = rosterPrefs(context)
        if (!prefs.contains("threadsByStatus")) return
        val sorted = prefs.getBoolean("threadsByStatus", false)
        prefs.edit { remove("threadsByStatus"); if (sorted) putString("threadsGroup", ThreadGrouping.Status.name) }
    }
    fun setGrouping(context: Context, grouping: ThreadGrouping) = rosterPrefs(context).edit { putString("threadsGroup", grouping.name) }
    fun byActivity(context: Context): Boolean = rosterPrefs(context).getBoolean("threadsByActivity", false)
    fun setByActivity(context: Context, on: Boolean) = rosterPrefs(context).edit { putBoolean("threadsByActivity", on) }
    fun folded(context: Context): Set<String> = rosterPrefs(context).getStringSet("foldedThreadSections", null).orEmpty().toSet()
    fun setFolded(context: Context, keys: Set<String>) = rosterPrefs(context).edit { putStringSet("foldedThreadSections", keys) }
}

/** Computers left out of the roster (`ComputerSelection`'s list), and computers whose bots are folded away (iOS `@AppStorage`). */
internal object RosterComputers {
    fun hidden(context: Context): String = rosterPrefs(context).getString("hiddenComputers", "").orEmpty()
    fun setHidden(context: Context, value: String) = rosterPrefs(context).edit { putString("hiddenComputers", value) }
    fun folded(context: Context): Set<String> = rosterPrefs(context).getStringSet("foldedComputers", null).orEmpty().toSet()
    fun setFolded(context: Context, ids: Set<String>) = rosterPrefs(context).edit { putStringSet("foldedComputers", ids) }
}
