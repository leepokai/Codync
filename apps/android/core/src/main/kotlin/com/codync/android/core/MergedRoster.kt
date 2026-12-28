package com.codync.android.core

/** The merged list's key where a computer's id would be (section order, list keys; iOS `MergedRoster.scope`). */
const val MERGED = "*"

/**
 * A bot in the Bots list with Group by computer off (desktop `merged-roster.ts`): one order across computers. Each host
 * keeps the order of its own bots (synced to every device); this device keeps only how the computers' bots interleave,
 * as a saved list of [key]s read, group by group (a band and a section, the bots a drag moves among), as a pattern of
 * computer slots. Within a group, filtered to one computer, the merged list is always that computer's own order, so
 * grouping again shows each host's order.
 */
data class MergedBot(val computerId: String, val bot: Bot) {
    val key: String get() = "$computerId/${bot.id}"
}

/**
 * [items] (computer by computer, each in its host's order) as one list, drag group by drag group in a fixed order (pinned
 * bots first, as every host sorts them), each group interleaved apart. Each slot [saved] gives a computer takes that
 * computer's next bot of the group. A bot the saved list doesn't account for (new, or from a computer that came online)
 * goes after its computer's last bot of the group, else at its end.
 */
fun mergedRoster(items: List<MergedBot>, saved: List<String>): List<MergedBot> =
    items.groupBy { group(it.bot) }.toSortedMap().values.flatMap { interleaved(it, saved) }

/** A drag group (the bots a drag moves among) as a key that sorts the groups: its band, then its section, a band's bots in none last. */
private fun group(bot: Bot): String = "${bot.band}" + (bot.section?.takeUnless { bot.pinned }?.let { "0$it" } ?: "1")

private fun interleaved(items: List<MergedBot>, saved: List<String>): List<MergedBot> {
    val queues = LinkedHashMap<String, ArrayDeque<MergedBot>>()
    for (item in items) queues.getOrPut(item.computerId) { ArrayDeque() }.add(item)
    val known = items.associate { it.key to it.computerId }
    val merged = mutableListOf<MergedBot>()
    for (key in saved.distinct()) known[key]?.let { queues[it]?.removeFirstOrNull() }?.let(merged::add)
    for ((computer, rest) in queues) {
        if (rest.isEmpty()) continue
        val last = merged.indexOfLast { it.computerId == computer }
        merged.addAll(if (last < 0) merged.size else last + 1, rest)
    }
    return merged
}

/**
 * What this device saves after a drag that left the list as [keys]: they take the slots [saved] gave the list's
 * computers, so a computer filtered out of the list keeps its place among them.
 */
fun savedOrder(saved: List<String>, keys: List<String>): List<String> {
    val listed = keys.map { it.substringBefore('/') }.toSet()
    val next = keys.iterator()
    val kept = saved.mapNotNull { if (it.substringBefore('/') in listed) next.takeIf { it.hasNext() }?.next() else it }
    return kept + next.asSequence()
}

/**
 * What each computer's host is told (`reorderBots`): its order ([current]) with each drag group's bots in the order [items]
 * gives them, in the places that group has there, so its other bots keep theirs.
 */
fun computerOrders(items: List<MergedBot>, current: (String) -> List<String>): Map<String, List<String>> {
    val queues = items.groupBy({ "${it.computerId}/${group(it.bot)}" }, { it.bot.id }).mapValues { ArrayDeque(it.value) }
    val groups = items.associate { it.key to "${it.computerId}/${group(it.bot)}" }
    return items.map(MergedBot::computerId).distinct().associateWith { computer ->
        current(computer).map { id -> groups["$computer/$id"]?.let { queues[it]?.removeFirstOrNull() } ?: id }
    }
}

/**
 * Whether [items], once each host has its bots' order (its pinned ones first), reads back as they are: a drop that doesn't
 * springs back (`bot_drag_refused`).
 */
fun holds(items: List<MergedBot>): Boolean {
    val hosts = items.groupBy(MergedBot::computerId).values.flatMap { bots -> bots.sortedBy { it.bot.band } }
    return mergedRoster(hosts, items.map(MergedBot::key)).map(MergedBot::key) == items.map(MergedBot::key)
}
