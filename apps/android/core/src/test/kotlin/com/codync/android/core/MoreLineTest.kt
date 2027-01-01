package com.codync.android.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class MoreLineTest {
    private val same = { text: String -> text }

    private fun workflows(vararg running: String?) = running.mapIndexed { index, state -> WorkflowSummary("w$index", running = state) }

    private fun browsers(vararg rows: String) =
        BrowserState.decode(WireJson.parseToJsonElement("""{"supported":true,"setup":{"state":"ready"},"open":[${rows.joinToString(",")}]}"""))!!.open

    @Test fun `a run that waits for the user is said before how many workflows there are`() {
        assertEquals(MoreLine("No workflows yet"), MoreLine.workflows(emptyList(), same))
        assertEquals(MoreLine("2"), MoreLine.workflows(workflows("running", null), same))
        assertEquals(MoreLine("1 needs you", needsYou = true), MoreLine.workflows(workflows("approval", null), same))
        assertEquals(MoreLine("2 need you", needsYou = true), MoreLine.workflows(workflows("approval", "approval"), same))
    }

    @Test fun `browsers are counted, and one that asks for the user is said first`() {
        val bot = """{"botId":"a","site":"a.com","control":"bot","asks":false}"""
        val asks = """{"botId":"b","site":"b.com","control":"bot","asks":true}"""
        assertEquals(MoreLine("No open browsers"), MoreLine.browsers(emptyList(), same))
        assertEquals(MoreLine("1 open"), MoreLine.browsers(browsers(bot), same))
        assertEquals(MoreLine("1 needs you", needsYou = true), MoreLine.browsers(browsers(bot, asks), same))
        assertFalse("the user already has it", MoreLine.browsers(browsers("""{"botId":"b","control":"user","asks":true}"""), same).needsYou)
    }

    @Test fun `a computer in two networks counts once, and this one is online`() {
        val view = NetworkView.decode(WireJson.parseToJsonElement("""
            {"joined": true, "networks": [
              {"id": "1", "name": "home", "computers": [
                {"name": "laptop", "role": "owner", "me": true, "online": false}, {"name": "desk", "role": "member", "me": false, "online": true}]},
              {"id": "2", "name": "work", "computers": [
                {"name": "laptop", "role": "member", "me": true, "online": false}, {"name": "box", "role": "member", "me": false, "online": false}]}]}
        """))
        assertEquals(MoreLine("2 of 3 online"), MoreLine.network(view, same))
        assertEquals(MoreLine("No network yet"), MoreLine.network(null, same))
    }

    @Test fun `the marketplace says what is installed`() {
        assertEquals(MoreLine("Nothing installed"), MoreLine.marketplace(0, same))
        assertEquals(MoreLine("6 installed"), MoreLine.marketplace(6, same))
    }
}
