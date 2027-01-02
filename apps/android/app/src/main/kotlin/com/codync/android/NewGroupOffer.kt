package com.codync.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.remember
import com.codync.android.core.Bot
import com.codync.android.core.GroupComputer
import com.codync.android.core.GroupHomes
import com.codync.android.core.GroupPick
import com.codync.android.core.LinkState
import com.codync.android.core.RemoteBot
import com.codync.android.core.otherGroupComputers

/**
 * The bots a new group can have, by the computer they are on (iOS `NewGroupOffer`): first the computers the app reaches, in its
 * own order, then those only their networks know.
 *
 * @param asked what each computer said of the others' bots (`groupBots`).
 */
internal class NewGroupOffer(states: List<AppState>, asked: Map<String, List<RemoteBot>>) {
    /** A bot by its computer and its id there: two computers can have bots of one name. */
    data class Key(val computer: String, val bot: String)

    class Choice(val pick: GroupPick, val face: Bot) { val key = Key(pick.computer, pick.bot) }

    class Place(
        val computer: GroupComputer,
        /** Its provider can read what is said in a group with its bots. */
        val cloud: Boolean,
        val online: Boolean,
        val bots: List<Choice>,
    )

    val places: List<Place>
    val homes: GroupHomes

    /** Who can be asked now for the bots of computers the app doesn't reach. */
    val asks: List<String>

    init {
        val reached = states.map(AppState::groupComputer)
        // One that never connected shows no bots of its own yet, so nobody could be listed twice.
        val others = otherGroupComputers(states.zip(reached).filter { (state, computer) -> state.bots.isNotEmpty() || computer.networks != null }.map { it.second })
        homes = GroupHomes(reached + others.map { it.computer })
        asks = reached.filter { one -> one.live && others.any { one.id in it.knownTo } }.map { it.id }
        places = states.zip(reached) { state, computer ->
            Place(computer, state.cloudHosting != null, computer.live,
                roster(state.bots).filter { it.kind != "group" }.map { Choice(GroupPick(computer.id, it.id, it.name), it) })
        } + others.map { other ->
            // As the first that knows them said: one that is there now, or else one that is away, whose word can be old.
            val said = (asks + reached.map { it.id }).map { by -> asked[by].orEmpty().filter { it.computer == other.knownTo[by] } }
            val bots = said.firstOrNull { it.isNotEmpty() }.orEmpty()
            Place(other.computer, bots.any { it.cloud }, bots.any { it.online },
                bots.map { Choice(GroupPick(other.computer.id, it.id.substringBefore('@'), it.face.name, named = true), it.face) })
        }
    }

    /** More than one computer there is to choose from. */
    val several: Boolean get() = places.size > 1

    /** The picked ones that are still there, in the order they were picked. */
    fun choices(picked: List<Key>): List<Choice> {
        val all = places.flatMap { it.bots }.associateBy { it.key }
        return picked.mapNotNull(all::get)
    }
}

private val AppState.groupComputer: GroupComputer get() {
    // Just connected, it has still to say whether it takes other computers' bots, and who is in its networks.
    val told = hello != null && (network != null || !groupsAcross)
    return GroupComputer(computer.id, hostName, live = actualConnection is LinkState.Ready && told, takes = groupsAcross, networks = network?.networks ?: keptNetworks)
}

/** Who a new group can have; the bots of computers the app doesn't reach are asked for as the page opens. */
@Composable internal fun rememberNewGroupOffer(computers: List<Pair<AppState, AppStore>>): NewGroupOffer {
    val asked = remember { mutableStateMapOf<String, List<RemoteBot>>() }
    val offer = NewGroupOffer(computers.map { it.first }, asked)
    for ((state, store) in computers) if (state.computer.id in offer.asks) key(state.computer.id) {
        LaunchedEffect(Unit) { store.offeredBots()?.let { asked[state.computer.id] = it } }
    }
    return offer
}
