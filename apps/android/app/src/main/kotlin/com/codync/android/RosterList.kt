package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.MergedBot
import com.codync.android.core.NotificationDot
import com.codync.android.core.StatusGroup
import com.codync.android.core.WorkflowSummary
import com.codync.android.core.highestDot

/** One line of the whole bot list (iOS `RosterLine`); a line keeps its [key] wherever it moves. */
internal sealed interface ListLine {
    val key: String

    /** The label over what is pinned on any shown computer. */
    data object Pinned : ListLine {
        override val key: String get() = "pinned"
    }

    data class Workflow(val computer: String, val workflow: WorkflowSummary) : ListLine {
        override val key: String get() = "workflow:$computer:${workflow.id}"
    }

    /** A computer's heading; [dot] is the highest of the bots under it. */
    data class Heading(val computer: String, val dot: NotificationDot?) : ListLine {
        override val key: String get() = "computer:$computer"
    }

    /** A section's or a status group's heading, or the "Bots" label, in the block [scope]. */
    data class Section(val scope: String, val line: RosterLine) : ListLine {
        override val key: String get() = "$scope:${line.key}"
    }

    /** A bot, which moves among those of the block [scope]. */
    data class Row(val scope: String, val item: MergedBot) : ListLine {
        override val key: String get() = "bot:${item.key}"
    }

    /** The heading of [scope]'s Hidden section, which has [count] bots. */
    data class Hidden(val scope: String, val count: Int, val open: Boolean) : ListLine {
        override val key: String get() = "$scope:hidden"
    }

    data class HiddenRow(val scope: String, val item: MergedBot) : ListLine {
        override val key: String get() = "hidden:${item.key}"
    }
}

/**
 * Bots that share their sections and move among each other: a computer's, or with Group by computer off every shown
 * computer's (`MERGED`).
 *
 * @param bots in the order they show, and [item] the computer of each.
 * @param order the sections' order; [moving] while one is dragged, which folds them all.
 * @param group the status group a bot stands in with Group by status on.
 */
internal class ListBlock(val scope: String, val bots: List<Bot>, val item: (Bot) -> MergedBot?, val order: List<String>, val moving: Boolean,
    val hidden: List<MergedBot>, val group: (Bot) -> StatusGroup? = ::rosterStatus) {
    fun row(bot: Bot): ListLine? = item(bot)?.let { ListLine.Row(scope, it) }

    /** Which bots there are and how the user has them laid out ([HeldRows]): not the places their messages move them to. */
    val arrangement: Any get() = listOf(scope, order, moving, bots.mapTo(mutableSetOf()) { Triple(item(it)?.key, it.pinned, it.section) }, hidden.mapTo(mutableSetOf(), MergedBot::key))
}

/**
 * The bot list as it shows: what is pinned on any shown computer, its [workflows] first, then the other bots of each of
 * [blocks] and its hidden ones. With [headings] each block has its computer's, which stands alone while that is [collapsed].
 * [folded]: the sections folded away; [open]: the blocks whose Hidden section isn't; [byStatus]: Group by status.
 */
internal fun listLines(workflows: List<ListLine.Workflow>, blocks: List<ListBlock>, headings: Boolean, collapsed: Set<String> = emptySet(),
    folded: Set<String> = emptySet(), open: Set<String> = emptySet(), byStatus: Boolean = false): List<ListLine> = buildList {
    val pinned = workflows + blocks.flatMap { block -> block.bots.filter(Bot::pinned).mapNotNull(block::row) }
    if (pinned.isNotEmpty()) add(ListLine.Pinned)
    addAll(pinned)
    for (block in blocks) {
        val bots = block.bots.filterNot(Bot::pinned)
        if (headings) add(ListLine.Heading(block.scope, bots.highestDot { it.dot }))
        if (headings && block.scope in collapsed) continue
        val lines = rosterLines(bots, folded, block.order, block.moving, byStatus, block.group)
        // With no heading of their own, the bots right under the pinned ones would read as pinned too.
        if (!headings && pinned.isNotEmpty() && lines.firstOrNull() is RosterLine.Row) add(ListLine.Section(block.scope, RosterLine.Label))
        lines.mapNotNullTo(this) { if (it is RosterLine.Row) block.row(it.bot) else ListLine.Section(block.scope, it) }
        if (block.hidden.isNotEmpty()) add(ListLine.Hidden(block.scope, block.hidden.size, block.scope in open))
        if (block.scope in open) block.hidden.mapTo(this) { ListLine.HiddenRow(block.scope, it) }
    }
}

/** What a search shows: the bots whose name has [query], flat, those of folded computers and sections included. */
internal fun foundLines(blocks: List<ListBlock>, query: String): List<ListLine> =
    blocks.flatMap { block -> shownBots(block.bots, block.order, query).mapNotNull(block::row) }

/** Which rows there are ([HeldRows]), not the places messages move them to: a search finds others once a bot is renamed, a pinned
 *  workflow comes with its computer's. */
internal fun rowsThere(lines: List<ListLine>): Any =
    lines.filterIsInstance<ListLine.Workflow>().map(ListLine::key) to lines.filterIsInstance<ListLine.Row>().mapTo(mutableSetOf(), ListLine::key)
