package com.codync.android.core

/** A computer of the user's that only the networks of the ones the app reaches know. */
class OtherGroupComputer(
    val computer: GroupComputer,
    /** Who was asked for its bots, and what that one calls it (`desk`, or `desk.home` in one of several networks). */
    val knownTo: String,
    val address: String,
)

/** Which computer it is, whoever names it: its name in a network, by that network's key. */
private data class Place(val key: String, val computer: String)

private fun NetworkInfo.place(computer: String?): Place? = key?.let { key -> computer?.let { Place(key, it) } }

/** The ones [reached] computers name beside themselves. None while one of [reached] never said its own name in its
 *  networks: it may be that one. One without bots counts too: its first may have come since they last heard of it. */
fun otherGroupComputers(reached: List<GroupComputer>): List<OtherGroupComputer> {
    if (reached.any { it.networks == null }) return emptyList()
    val known = reached.flatMapTo(HashSet()) { computer -> computer.networks.orEmpty().mapNotNull { it.place(it.computer) } }
    return reached.filter { it.live && it.takes }.flatMap { asked ->
        val networks = asked.networks.orEmpty()
        networks.flatMap { network ->
            network.computers.filter { row -> !row.me && row.own }.mapNotNull { row ->
                val place = network.place(row.name)?.takeIf(known::add) ?: return@mapNotNull null
                val alone = NetworkInfo(id = network.id, name = network.name, key = place.key, computer = row.name)
                OtherGroupComputer(GroupComputer("${place.key}/${row.name}", row.name, live = false, takes = true, networks = listOf(alone)),
                    asked.id, if (networks.size > 1) "${row.name}.${network.name}" else row.name)
            }
        }
    }
}
