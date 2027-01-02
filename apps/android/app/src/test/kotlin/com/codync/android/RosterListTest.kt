package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.Computer
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import com.codync.android.core.MergedBot
import com.codync.android.core.NotificationDot
import com.codync.android.core.StatusGroup
import com.codync.android.core.WorkflowSummary
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class RosterListTest {
    private val macPin = Bot("pin", name = "Pacer", pinned = true, unread = 1)
    private val macBot = Bot("a", name = "Scout")
    private val linuxPin = Bot("pin", name = "Tester", pinned = true)
    private val linuxBot = Bot("b", name = "Harbor", unread = 1)
    private val mac = block("mac", macPin, macBot)
    private val linux = block("linux", linuxPin, linuxBot)
    private val weekly = ListLine.Workflow("linux", WorkflowSummary("weekly"))

    private fun block(scope: String, vararg bots: Bot, hidden: List<Bot> = emptyList()) =
        ListBlock(scope, bots.toList(), { MergedBot(scope, it) }, emptyList(), moving = false, hidden.map { MergedBot(scope, it) })
    private fun keys(lines: List<ListLine>) = lines.map(ListLine::key)

    @Test fun whatIsPinnedOnAnyComputerStandsOverThemItsWorkflowsFirst() {
        assertEquals(listOf("pinned", "workflow:linux:weekly", "bot:mac/pin", "bot:linux/pin", "computer:mac", "bot:mac/a", "computer:linux", "bot:linux/b"),
            keys(listLines(listOf(weekly), listOf(mac, linux), headings = true)))
        assertEquals("nothing pinned", listOf("computer:mac", "bot:mac/a"), keys(listLines(emptyList(), listOf(block("mac", macBot)), headings = true)))
    }

    @Test fun aFoldedComputerKeepsItsPinnedBotsInSightAndItsDotSpeaksForTheOthers() {
        val lines = listLines(emptyList(), listOf(mac, linux), headings = true, collapsed = setOf("mac", "linux"))
        assertEquals(listOf("pinned", "bot:mac/pin", "bot:linux/pin", "computer:mac", "computer:linux"), keys(lines))
        assertEquals(listOf(null, NotificationDot.Unread), lines.filterIsInstance<ListLine.Heading>().map { it.dot })
    }

    @Test fun withoutAHeadingOfTheirOwnTheOtherBotsStandUnderTheirLabel() {
        assertEquals(listOf("pinned", "bot:mac/pin", "mac:label:bots", "bot:mac/a"), keys(listLines(emptyList(), listOf(mac), headings = false)))
        assertEquals("a section's heading does", listOf("pinned", "bot:mac/pin", "mac:section:Work", "bot:mac/w"),
            keys(listLines(emptyList(), listOf(block("mac", macPin, Bot("w", section = "Work"))), headings = false)))
        assertEquals("a status group's does", listOf("pinned", "bot:mac/pin", "mac:status:Rest", "bot:mac/a"),
            keys(listLines(emptyList(), listOf(mac), headings = false, byStatus = true)))
        assertEquals("nothing over them", listOf("bot:mac/a"), keys(listLines(emptyList(), listOf(block("mac", macBot)), headings = false)))
    }

    @Test fun hiddenBotsEndTheirComputersPartAndShowWhileTheirSectionIsOpen() {
        val block = block("mac", macBot, hidden = listOf(Bot("h")))
        assertEquals(listOf("computer:mac", "bot:mac/a", "mac:hidden", "computer:linux", "bot:linux/b"),
            keys(listLines(emptyList(), listOf(block, block("linux", linuxBot)), headings = true)))
        assertEquals(listOf("bot:mac/a", "mac:hidden", "hidden:mac/h"), keys(listLines(emptyList(), listOf(block), headings = false, open = setOf("mac"))))
    }

    @Test fun aSearchListsTheBotsItFindsAloneThePinnedOnesToo() {
        assertEquals(listOf("bot:mac/pin", "bot:linux/pin", "bot:linux/b"), keys(foundLines(listOf(mac, linux), "R")))
    }

    @Test fun aBotRenamedIntoAnOpenSearchShowsInTheListThatKeepsItsRows() {
        val held = HeldRows<List<ListLine>> { now, held -> now.standingAs(held, ListLine::key) }
        fun found(vararg bots: Bot) = foundLines(listOf(block("mac", *bots)), "New").let { held.inPlace(it, rowsThere(it)) }
        assertEquals(listOf("bot:mac/a"), keys(found(Bot("a", "New plan"), Bot("b", "Old"))))
        assertEquals(listOf("bot:mac/a", "bot:mac/b"), keys(found(Bot("a", "New plan"), Bot("b", "New name"))))
        assertEquals("a message moves none", listOf("bot:mac/a", "bot:mac/b"), keys(found(Bot("b", "New name"), Bot("a", "New plan"))))
    }

    @Test fun aHeadingCountsTheBotsThatStandUnderItWhileTheListIsOpen() {
        val statuses = HeldStatuses()
        fun counts(vararg bots: Bot) = listLines(emptyList(), listOf(ListBlock("mac", bots.toList(), { MergedBot("mac", it) }, emptyList(), false, emptyList()) { bot ->
            rosterStatus(bot)?.let { statuses.group(bot.id, it) }
        }), headings = false, byStatus = true).filterIsInstance<ListLine.Section>().mapNotNull { (it.line as? RosterLine.Status)?.let { line -> line.group to line.count } }
        statuses.holds = true
        assertEquals(listOf(StatusGroup.Working to 2), counts(Bot("a", status = "working"), Bot("b", status = "working")))
        assertEquals(listOf(StatusGroup.Working to 2), counts(Bot("a"), Bot("b", status = "working")))
        statuses.holds = false
        assertEquals(listOf(StatusGroup.Working to 1, StatusGroup.Rest to 1), counts(Bot("a"), Bot("b", status = "working")))
    }

    @Test fun aNewBotStartsOnTheFirstComputerOnlineAndAGroupChatNeedsOne() {
        fun state(id: String, link: LinkState) = AppState(Computer(id, id, id), connection = link, actualConnection = link)
        val offline = state("mac", LinkState.ComputerOffline(null))
        val made = mutableListOf<String>()
        fun chats(vararg states: AppState) = newChats(AccountContext(account = AccountState(configured = false)), states.toList(),
            { made += "a bot on $it" }, { made += "a group on $it" })
        chats(offline, state("linux", LinkState.Ready(HostRoute.Direct))).run { bot?.invoke(); group?.invoke() }
        chats(offline).run { bot?.invoke(); assertNull(group) }
        assertEquals(listOf("a bot on linux", "a group on linux", "a bot on mac"), made)
        assertNull("no computer", chats().bot)
    }
}
