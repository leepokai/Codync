package com.codync.android.core

/** A computer whose bots a new group is offered. */
data class GroupComputer(
    /** What the app knows it by. */
    val id: String,
    val name: String,
    /** The app reaches it: a group can be made there, and what it says of the others counts. */
    val live: Boolean,
    /** Its Codync makes groups with bots of other computers (`hello.groupsAcross`). */
    val takes: Boolean,
    /** Its networks as it last said, or as another computer names it in them; null while nobody has. */
    val networks: List<NetworkInfo>?,
)

/** A bot of one of them. */
data class GroupPick(
    val computer: String,
    /** Its id there; of a computer only others know, its name in the network. */
    val bot: String,
    val name: String,
    /** [bot] is its name in the network already. */
    val named: Boolean = false,
)

/** Why two computers, or a bot and a computer, can't share a group: the gravest first, as nothing else can be seen to before it. */
sealed interface GroupBar {
    data class Update(val computer: String) : GroupBar
    data class Apart(val computer: String, val other: String) : GroupBar
    data class Account(val computer: String, val other: String) : GroupBar
    data class Away(val computer: String) : GroupBar
    data class Kept(val computer: String, val bot: String) : GroupBar
}

data class GroupHome(
    /** The ones that can have all the picked bots, in the order these were picked. */
    val options: List<GroupComputer>,
    /** The one it is made on. */
    val computer: GroupComputer?,
    /** Why it can't be made with these bots. */
    val bar: GroupBar?,
)

/**
 * Which computer a new group is made on, and who it can take in there (docs/features/groups-across-computers.md#making-one).
 * The iPhone's GroupHome.swift and the desktop's group-home.ts say the same, on the cases of docs/reference/fixtures/group-home.json.
 * It is the app's own, since only the app knows every computer it reaches.
 */
class GroupHomes(private val computers: List<GroupComputer>) {
    /** Where a group with [picks] is made, the user having [chosen] a computer or not. */
    fun home(picks: List<GroupPick>, chosen: String? = null): GroupHome {
        val all = picks.map { it.computer }.distinct().mapNotNull(::computer)
        val options = all.filter { home -> picks.all { bar(it, home) == null } }
        val computer = options.find { it.id == chosen } ?: options.find { it.live } ?: options.firstOrNull()
        val first = all.firstOrNull().takeIf { computer == null }
        return GroupHome(options, computer, first?.let { on -> picks.firstNotNullOfOrNull { bar(it, on) } })
    }

    /** Why [pick] can't join [picks]; null while it can. */
    fun bar(pick: GroupPick, picks: List<GroupPick>, chosen: String? = null): GroupBar? {
        if (picks.isEmpty()) return null
        val both = home(picks + pick)
        if (both.computer != null) return null
        val now = home(picks, chosen)
        return now.computer?.let { bar(pick, it) } ?: now.bar ?: both.bar
    }

    /** What [pick] is called in a group on [home]; null where that computer doesn't know it. */
    fun address(pick: GroupPick, home: GroupComputer): String? {
        val known = computer(pick.computer)?.let { listed(it, home) } ?: return null
        // Always with the network: the computer keeps the short form where that is enough.
        return handle(pick)?.let { "$it@${known.computer.name}.${known.network.name}" }
    }

    private fun computer(id: String): GroupComputer? = computers.find { it.id == id }

    /** Why a group on [home] can't have [pick]. */
    private fun bar(pick: GroupPick, home: GroupComputer): GroupBar? {
        val computer = computer(pick.computer)
        if (computer == null || computer.id == home.id) return null
        return between(home, computer) ?: when {
            computer.networks == null -> GroupBar.Away(computer.name)
            handle(pick) == null -> GroupBar.Kept(computer.name, pick.name)
            else -> null
        }
    }

    /** Why [one] and [other] can't share a group; null while they can, or while neither can be asked. */
    private fun between(one: GroupComputer, other: GroupComputer): GroupBar? {
        val said = listOfNotNull(says(one, other), says(other, one))
        return said.find { it is GroupBar.Update } ?: said.find { it is GroupBar.Apart } ?: said.firstOrNull()
    }

    /** What [computer] has against [other]; nothing while it can't be asked. */
    private fun says(computer: GroupComputer, other: GroupComputer): GroupBar? = when {
        !computer.live -> null
        !computer.takes -> GroupBar.Update(computer.name)
        // In no network at all, it shares none with one nobody has heard from either.
        other.networks == null && !computer.networks.isNullOrEmpty() -> null
        else -> when (listed(other, computer)?.computer?.own) {
            null -> GroupBar.Apart(computer.name, other.name)
            false -> GroupBar.Account(computer.name, other.name)
            true -> null
        }
    }

    /** A computer's row in a network; [both]: there each of the two knows the other as the user's own. */
    private class Listed(val network: NetworkInfo, val computer: NetworkComputer, val both: Boolean)

    /** [other] as [computer] lists it. A group's calls go both ways over one network, so it is the first where each that can be
     *  asked knows the other as the user's own; with none, the first where [computer] doesn't. */
    private fun listed(other: GroupComputer, computer: GroupComputer): Listed? {
        fun row(network: NetworkInfo, name: String?) = network.computers.find { !it.me && it.name == name }
        val all = computer.networks.orEmpty().mapNotNull { network ->
            val there = other.networks?.find { it.key != null && it.key == network.key } ?: return@mapNotNull null
            val known = row(network, there.computer) ?: return@mapNotNull null
            // One that can't be asked is taken to say the same.
            val back = (if (other.live) row(there, network.computer) else known) ?: return@mapNotNull null
            Listed(network, known, known.own && back.own)
        }
        return all.find { it.both } ?: all.find { !it.computer.own } ?: all.firstOrNull()
    }

    /** What its own computer calls [pick] in its networks; null for a bot it keeps out of them. */
    private fun handle(pick: GroupPick): String? {
        if (pick.named) return pick.bot
        val mine = computer(pick.computer)?.networks.orEmpty().flatMap { it.computers }.filter { it.me }
        return mine.flatMap { it.agents }.find { it.bot == pick.bot }?.id
    }
}
