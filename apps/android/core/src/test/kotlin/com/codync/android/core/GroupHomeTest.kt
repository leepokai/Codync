package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.File

/** Where a new group is made and who it can take in, on the cases the three apps share. */
class GroupHomeTest {
    @Serializable
    private data class Case(
        val says: String,
        val of: List<String>,
        val picks: List<String>,
        val chosen: String? = null,
        val on: String?,
        val options: List<String>,
        val asleep: Boolean = false,
        val bar: Bar? = null,
        val members: List<String>? = null,
        val others: List<String>? = null,
        val barred: Map<String, Bar?> = emptyMap(),
    )

    @Serializable
    private data class Bar(val kind: String, val computer: String, val other: String = "", val bot: String = "") {
        val bar: GroupBar get() = when (kind) {
            "update" -> GroupBar.Update(computer)
            "apart" -> GroupBar.Apart(computer, other)
            "account" -> GroupBar.Account(computer, other)
            "away" -> GroupBar.Away(computer)
            "kept" -> GroupBar.Kept(computer, bot)
            else -> error("no such reason: $kind")
        }
    }

    private val table = WireJson.parseToJsonElement(File(System.getProperty("codync.groupHome")).readText()).jsonObject

    @Test fun `a new group is made where the shared cases say`() {
        for (case in WireJson.decodeFromJsonElement<List<Case>>(table.getValue("cases"))) check(case)
    }

    /** A computer the app reaches, called [me] in each of [networks], which name others of the user's beside it. */
    private fun reached(id: String, me: String, vararg networks: Pair<String, List<NetworkComputer>>, live: Boolean = true) =
        GroupComputer(id, me, live, takes = true, networks = networks.map { (name, others) ->
            NetworkInfo(id = name, name = name, key = "k-$name", computer = me, computers = listOf(NetworkComputer(me, me = true)) + others)
        })

    private fun other(name: String, own: Boolean = true) = NetworkComputer(name, own = own, agents = listOf(NetworkAgent("one", "One", kind = "codync")))

    @Test fun `the user's computers only a network knows are found once, and none of the app's own`() {
        val mini = reached("1", "mini", "home" to listOf(other("book"), other("desk"), other("friend", own = false)))
        val book = reached("2", "book", "home" to listOf(other("mini"), other("desk")))
        val desk = otherGroupComputers(listOf(mini, book)).single()
        assertEquals("desk" to false, desk.computer.name to desk.computer.live)
        assertEquals(mapOf("1" to "desk", "2" to "desk"), desk.knownTo)
        assertEquals("also while one that knows it is away", desk.computer, otherGroupComputers(listOf(mini.copy(live = false), book)).single().computer)
    }

    @Test fun `one of several networks is part of what a computer calls another`() {
        val mini = reached("1", "mini", "home" to listOf(other("desk")), "work" to listOf(other("server")))
        assertEquals(listOf("desk.home", "server.work"), otherGroupComputers(listOf(mini)).map { it.knownTo["1"] })
    }

    @Test fun `none is listed while one the app reaches never said its networks`() {
        val silent = GroupComputer("2", "book", live = false, takes = true, networks = null)
        assertEquals(0, otherGroupComputers(listOf(reached("1", "mini", "home" to listOf(other("desk"))), silent)).size)
    }

    private fun check(case: Case) {
        val homes = GroupHomes(case.of.map(::computer))
        val picks = case.picks.map(::pick)
        val home = homes.home(picks, case.chosen)
        assertEquals(case.says, case.on, home.computer?.id)
        assertEquals(case.says, case.options, home.options.map { it.id })
        assertEquals(case.says, case.bar?.bar, home.bar)
        assertEquals(case.says, case.asleep, home.computer?.live == false)
        for ((at, bar) in case.barred) assertEquals("${case.says}: $at", bar?.bar, homes.bar(pick(at), picks, case.chosen))
        val (own, others) = picks.partition { it.computer == home.computer?.id }
        case.members?.let { assertEquals(case.says, it, own.map { bot -> bot.bot }) }
        case.others?.let { assertEquals(case.says, it, others.map { bot -> homes.address(bot, home.computer!!) }) }
    }

    /** The table's computer [name]; one that is another "as" it was only says what differs. */
    private fun computer(name: String): GroupComputer {
        val own = table.getValue("computers").jsonObject.getValue(name).jsonObject
        val like = own["as"]?.jsonPrimitive?.content
        val all = JsonObject(like?.let { table.getValue("computers").jsonObject.getValue(it).jsonObject }.orEmpty() + own)
        return GroupComputer(
            id = like ?: name,
            name = all.getValue("name").jsonPrimitive.content,
            live = all.getValue("live").jsonPrimitive.boolean,
            takes = all.getValue("takes").jsonPrimitive.boolean,
            networks = all.getValue("networks").takeIf { it != JsonNull }?.jsonArray?.map { network ->
                // The table leaves out what the rule doesn't read.
                WireJson.decodeFromJsonElement<NetworkInfo>(JsonObject(mapOf("id" to JsonPrimitive("")) + network.jsonObject))
            },
        )
    }

    /** "mini/m-scout"; "desk/@review" is known by its name in the network. */
    private fun pick(at: String): GroupPick {
        val (computer, bot) = at.split("/")
        return GroupPick(computer, bot.removePrefix("@"), bot.removePrefix("@"), named = bot.startsWith("@"))
    }
}
