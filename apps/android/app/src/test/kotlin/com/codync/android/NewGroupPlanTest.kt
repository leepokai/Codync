package com.codync.android

import com.codync.android.core.*
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.*
import org.junit.Test

/** What a new group's page makes of the computers the app has (iOS `NewGroupPlanTests`). The rule itself is tested on the cases all apps share (`GroupHomeTest`). */
class NewGroupPlanTest {
    /** A computer in one network with the [others], each of which it takes for the user's [own] or not. Its one bot is called Scout, as every other's here is. */
    private fun reached(name: String, others: List<String>, own: Boolean = true, asleep: Boolean = false): AppState {
        val agents = listOf(NetworkAgent("scout", "Scout", kind = "codync", bot = "$name-1"))
        val rows = listOf(NetworkComputer(name, me = true, online = true, agents = agents)) + others.map { NetworkComputer(it, online = true, own = own) }
        return AppState(
            Computer(name, name, "key-$name"), actualConnection = if (asleep) LinkState.ComputerOffline(null) else LinkState.Ready(HostRoute.Direct),
            bots = listOf(Bot("$name-1", "Scout")), hello = buildJsonObject { put("groupsAcross", true) },
            network = NetworkView(joined = true, networks = listOf(NetworkInfo("network", key = "k", name = "home", computer = name, computers = rows))),
        )
    }

    private fun plan(computers: List<AppState>, vararg picked: String, chosen: String? = null): NewGroupPlan =
        NewGroupPlan(NewGroupOffer(computers, emptyMap()), picked.map { NewGroupOffer.Key(it, "$it-1") }, chosen)

    private fun NewGroupPlan.options() = home.options.map { it.name }

    @Test fun theComputerIsOneOfThePickedBots() {
        val names = listOf("mini", "book", "desk")
        val all = names.map { reached(it, others = names - it) }
        assertEquals("every computer's bots are offered from the start", names, plan(all).offer.places.map { it.computer.name })
        assertNull(plan(all).home.computer)

        val one = plan(all, "book")
        assertEquals(listOf("book"), one.options())
        assertEquals(GroupDraft(name = "Scout", members = listOf("book-1")), one.draft(""))

        // The bots are of one name: each goes by its id on its own computer, and by its address on the other's.
        val two = plan(all, "book", "mini")
        assertEquals("the menu leaves out the computer nobody was picked from", listOf("book", "mini"), two.options())
        assertEquals(GroupDraft(name = "Crew", members = listOf("book-1"), remote = listOf(RemoteBot("scout@mini.home", "Scout"))), two.draft("Crew"))
        val other = plan(all, "book", "mini", chosen = "mini")
        assertEquals(GroupDraft(name = "Crew", members = listOf("mini-1"), remote = listOf(RemoteBot("scout@book.home", "Scout"))), other.draft("Crew"))

        assertEquals("one unpicked takes its computer out of the menu", listOf("mini"), plan(all, "mini").options())
    }

    @Test fun whoCantJoinThePickedOnesIsBackOnceNobodyIsPicked() {
        val all = listOf(reached("mini", listOf("book"), own = false), reached("book", listOf("mini")))
        assertEquals(emptyMap<Any, Any>(), plan(all).bars)
        val one = plan(all, "mini")
        assertEquals(listOf(GroupBar.Account("mini", "book")), one.bars.values.toList())
        assertEquals(setOf(GroupBarrier.Account), one.barriers)
        assertEquals("the one picked still makes a group", "mini", one.home.computer?.name)
    }

    /** Ready comes first, its hello next and who is in its networks last: until then the app has its own row at most, from the last time. */
    @Test fun aComputerThatHasJustConnectedIsNotCalledAStrangerNorTooOld() {
        val (mini, book) = listOf(reached("mini", listOf("book")), reached("book", listOf("mini")))
        val kept = mini.network!!.networks.map { network -> network.copy(computers = network.computers.filter { it.me }) }
        for (connecting in listOf(mini.copy(hello = null, network = null, keptNetworks = kept), mini.copy(network = null, keptNetworks = kept))) {
            val one = plan(listOf(connecting, book), "mini")
            assertEquals(emptyMap<Any, Any>(), one.bars)
            assertEquals("it is waited for", false, one.home.computer?.live)
        }
        val old = mini.copy(hello = buildJsonObject {}, network = null)
        assertEquals(listOf(GroupBar.Update("mini")), plan(listOf(old, book), "mini").bars.values.toList())
        assertEquals("one too old to tell still has groups of its own bots", true, plan(listOf(old, book), "mini").home.computer?.live)
    }

    /** Nobody tells mini of another computer's first bot. */
    @Test fun aComputerTheAppDoesNotReachIsAskedForAlsoWhileNoneOfItsBotsIsKnown() {
        assertEquals(listOf("mini"), NewGroupOffer(listOf(reached("mini", listOf("desk"))), emptyMap()).asks)
    }

    /** It would take its rows with it, and what is picked there. */
    @Test fun theBotsOfAComputerOnlyOthersKnowStayWhileOneOfTheseIsAway() {
        fun offer(asleep: Boolean, said: List<RemoteBot> = listOf(RemoteBot("scout@desk", "Scout"))) = NewGroupOffer(
            listOf(reached("mini", listOf("book", "desk"), asleep = asleep), reached("book", listOf("mini", "desk"))), mapOf("mini" to said))
        assertEquals("either can say who is there", listOf("mini", "book"), offer(asleep = false).asks)
        val desk = offer(asleep = false).places.last().bots.single().key
        assertEquals("nobody said it", 0, offer(asleep = false, said = emptyList()).choices(listOf(desk)).size)

        assertEquals(listOf("mini", "book", "desk"), offer(asleep = true).places.map { it.computer.name })
        assertEquals(listOf(desk), offer(asleep = true).choices(listOf(desk)).map { it.key })
        assertEquals("who is away can't be asked", listOf("book"), offer(asleep = true).asks)
    }

    /** What that one said can be old. */
    @Test fun whoIsOnAComputerOnlyOthersKnowIsSaidByOneThatIsThereBeforeOneThatIsAway() {
        val said = mapOf("mini" to listOf(RemoteBot("scout@desk", "Scout")), "book" to listOf(RemoteBot("editor@desk", "Editor")))
        fun onDesk(asleep: Boolean) = NewGroupOffer(
            listOf(reached("mini", listOf("book", "desk"), asleep = asleep), reached("book", listOf("mini", "desk"))), said).places.last().bots.map { it.face.name }
        assertEquals(listOf("Scout"), onDesk(asleep = false))
        assertEquals(listOf("Editor"), onDesk(asleep = true))
    }

    @Test fun aComputerThatIsAwayIsNotCalledAStranger() {
        val all = listOf(reached("mini", listOf("book")), reached("book", listOf("mini"), asleep = true))
        val both = plan(all, "book", "mini")
        assertEquals(emptyMap<Any, Any>(), both.bars)
        assertNull(both.home.bar)
        assertEquals("it is offered as offline", listOf(false, true), both.home.options.map { it.live })
        assertEquals("the group goes to the next that can have it", "mini", both.home.computer?.name)
        val asleep = plan(all, "book")
        assertEquals(false, asleep.home.computer?.live)
        assertEquals(setOf(GroupBarrier.Offline), asleep.barriers)
    }
}
