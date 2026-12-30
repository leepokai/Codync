package com.codync.android.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class ExtensionLineTest {
    private val same = { text: String -> text }

    private fun workflows(vararg running: String?) = running.mapIndexed { index, state -> WorkflowSummary("w$index", running = state) }

    private fun browsers(vararg rows: String) =
        BrowserState.decode(WireJson.parseToJsonElement("""{"supported":true,"setup":{"state":"ready"},"open":[${rows.joinToString(",")}]}"""))!!.open

    @Test fun `a run that waits for the user is said before how many workflows there are`() {
        assertEquals(ExtensionLine("No workflows yet"), ExtensionLine.workflows(emptyList(), same))
        assertEquals(ExtensionLine("2"), ExtensionLine.workflows(workflows("running", null), same))
        assertEquals(ExtensionLine("1 needs you", needsYou = true), ExtensionLine.workflows(workflows("approval", null), same))
        assertEquals(ExtensionLine("2 need you", needsYou = true), ExtensionLine.workflows(workflows("approval", "approval"), same))
    }

    @Test fun `browsers are counted, and one that asks for the user is said first`() {
        val bot = """{"botId":"a","site":"a.com","control":"bot","asks":false}"""
        val asks = """{"botId":"b","site":"b.com","control":"bot","asks":true}"""
        assertEquals(ExtensionLine("No open browsers"), ExtensionLine.browsers(emptyList(), same))
        assertEquals(ExtensionLine("1 open"), ExtensionLine.browsers(browsers(bot), same))
        assertEquals(ExtensionLine("1 needs you", needsYou = true), ExtensionLine.browsers(browsers(bot, asks), same))
        assertFalse("the user already has it", ExtensionLine.browsers(browsers("""{"botId":"b","control":"user","asks":true}"""), same).needsYou)
    }

    @Test fun `a computer in two networks counts once, and this one is online`() {
        val view = NetworkView.decode(WireJson.parseToJsonElement("""
            {"joined": true, "networks": [
              {"id": "1", "name": "home", "computers": [
                {"name": "laptop", "role": "owner", "me": true, "online": false}, {"name": "desk", "role": "member", "me": false, "online": true}]},
              {"id": "2", "name": "work", "computers": [
                {"name": "laptop", "role": "member", "me": true, "online": false}, {"name": "box", "role": "member", "me": false, "online": false}]}]}
        """))
        assertEquals(ExtensionLine("2 of 3 online"), ExtensionLine.network(view, same))
        assertEquals(ExtensionLine("No network yet"), ExtensionLine.network(null, same))
    }

    @Test fun `the marketplace says what is installed`() {
        assertEquals(ExtensionLine("Nothing installed"), ExtensionLine.marketplace(0, same))
        assertEquals(ExtensionLine("6 installed"), ExtensionLine.marketplace(6, same))
    }
}
