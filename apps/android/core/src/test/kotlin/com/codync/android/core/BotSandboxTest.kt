package com.codync.android.core

import com.codync.android.core.BotSandbox.Folder
import com.codync.android.core.BotSandbox.Holder
import com.codync.android.core.BotSandbox.Own
import com.codync.android.core.BotSandbox.Unavailable
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test

class BotSandboxTest {
    private fun bot(json: String) = HostClient.decode(Json.parseToJsonElement(json).jsonObject)
    private fun open(sandbox: BotSandbox) = sandbox.choices("Claude Code").filter { !it.disabled }.map { it.id }
    private fun caption(sandbox: BotSandbox, id: Holder) = sandbox.choices("Claude Code").first { it.id == id }.caption.text

    @Test fun `a bot's sandbox decodes and an older host's bot has none`() {
        val json = """{"id":"b","name":"Scout","sandbox":{"hold":"codync","isolateApps":false,"inEffect":"agent","own":{"state":"on","by":"mode"},
            "unavailable":{"reason":"computer","text":"no kernel"},"appsUnavailable":"no kernel","later":1,
            "folders":[{"path":"/code/lib","kind":"added","refused":"gone"}]}}"""
        val sandbox = requireNotNull(bot(json).sandbox)
        assertEquals(BotSandbox(Holder.Codync, false, Holder.Agent, Own("on", "mode"), Unavailable("computer", "no kernel"), "no kernel",
            listOf(Folder("/code/lib", "added", "gone"))), sandbox)
        assertEquals(listOf("/code/lib"), sandbox.added)
        assertEquals("kept through the mirror", sandbox, HostClient.decode(WireJson.encodeToJsonElement(bot(json)).jsonObject).sandbox)
        assertNull(bot("""{"id":"b","name":"Scout"}""").sandbox)
        assertNull("a holder this app doesn't know keeps the bot", bot("""{"id":"b","name":"Scout","sandbox":{"hold":"later"}}""").sandbox)
    }

    @Test fun `off and Codync's can be picked and the agent's own is turned on there`() {
        val sandbox = BotSandbox(own = Own("off"))
        assertEquals(listOf(Holder.Off, Holder.Codync), open(sandbox))
        assertEquals("Off. Turn it on in {agent} to use it.", caption(sandbox, Holder.Agent))
        assertEquals("an agent without one", listOf(Holder.Off, Holder.Codync), BotSandbox().choices("goose").map { it.id })
        assertEquals("unread settings don't close Codync's", listOf(Holder.Off, Holder.Codync), open(BotSandbox(own = Own("unknown"))))
    }

    @Test fun `while the agent's own is on nothing else can be picked`() {
        val on = BotSandbox(inEffect = Holder.Agent, own = Own("on", "settings"))
        assertEquals(listOf(Holder.Agent), open(on))
        assertEquals("Turn off {agent}'s own sandbox in its settings first.", caption(on, Holder.Codync))
        assertTrue("the choice is kept", caption(on.copy(hold = Holder.Codync), Holder.Codync).startsWith("Used again once"))
        assertTrue(caption(on.copy(own = Own("on", "mode")), Holder.Codync).startsWith("Change this bot's mode first"))
    }

    @Test fun `where it can't hold the bot Codync's can't be picked but one picked before stays`() {
        val sandbox = BotSandbox(unavailable = Unavailable("computer", "no kernel support"))
        assertEquals(listOf(Holder.Off), open(sandbox))
        assertEquals(mapOf("reason" to "no kernel support"), sandbox.choices("x")[1].caption.values)
        assertEquals(listOf(Holder.Off, Holder.Codync), open(sandbox.copy(hold = Holder.Codync, inEffect = Holder.Codync)))
    }

    @Test fun `a bot's network decodes and an older host's has none`() {
        val sandbox = requireNotNull(bot("""{"id":"b","name":"Scout","sandbox":{"hold":"codync","inEffect":"codync","network":"modelOnly",
            "domains":["*.example.com"],"localPorts":[11434],"networkUnavailable":null}}""").sandbox)
        assertEquals(BotSandbox.Network.ModelOnly, sandbox.network)
        assertEquals(listOf("*.example.com") to listOf(11434), sandbox.domains to sandbox.localPorts)
        assertNull(requireNotNull(bot("""{"id":"b","name":"Scout","sandbox":{"hold":"off"}}""").sandbox).network)
    }

    @Test fun `the network picker closes where the computer can't limit it unless the bot is limited already`() {
        val open = BotSandbox(network = BotSandbox.Network.Open)
        assertTrue(open.networkPicks && open.networkCaption.text == "It can connect anywhere.")
        val cant = open.copy(networkUnavailable = "no namespaces")
        assertEquals(mapOf("reason" to "no namespaces"), cant.networkCaption.values)
        assertFalse(cant.networkPicks)
        assertTrue("it can be let go", cant.copy(network = BotSandbox.Network.ModelOnly).networkPicks)
    }

    @Test fun `only a port the host takes can be added`() {
        assertEquals(listOf(11434, 3000, null, null, null, null), listOf("11434", " 3000 ", "80", "70000", "12ab", "").map(BotSandbox::typedPort))
    }

    @Test fun `the apps' switch is locked on only while Codync's sandbox holds the bot`() {
        assertTrue(BotSandbox().appsIsolated && !BotSandbox().appsLocked)
        val off = BotSandbox(isolateApps = false)
        assertTrue(!off.appsIsolated && "Codync's sign-in files" in off.appsCaption.text)
        val held = BotSandbox(Holder.Codync, isolateApps = false, inEffect = Holder.Codync)
        assertTrue(held.appsIsolated && held.appsLocked)
        val agents = BotSandbox(Holder.Codync, isolateApps = false, inEffect = Holder.Agent)
        assertTrue("back to the user's own value", !agents.appsIsolated && !agents.appsLocked)
        assertTrue("ask before every action" in BotSandbox(appsUnavailable = "no").appsCaption.text)
    }
}
