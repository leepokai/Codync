package com.codync.android.core

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class BotComputersTest {
    private val answer = Json.parseToJsonElement("""
        {"inNetwork": true, "computers": [
          {"computer": "vps", "computerId": "k1", "network": "home", "online": true, "reach": "ready",
           "allowed": {"files": true, "shell": true, "screen": false, "folders": ["/srv/app", "/srv/tools"]}, "pending": null,
           "computerUse": false, "os": "linux", "version": "2.65.0", "answeredAt": 1766140320000,
           "jobs": [{"job": "j1", "command": "npm run dev", "cwd": "/srv/app", "running": true, "started": 1766140000000},
                    {"job": 7, "command": "make", "cwd": "/srv/app", "running": false, "started": 1, "exitCode": 2},
                    {"command": "no id"}]},
          {"computer": "studio-mac", "online": false, "reach": "away", "allowed": null,
           "pending": {"files": true, "shell": false, "screen": true, "folders": ["/Users/kai/app"]}, "answeredAt": 1766130000000},
          {"computer": "desk", "online": true, "reach": "tooOld"},
          {"computer": "future", "online": true, "reach": "somethingNew", "jobs": "not a list", "allowed": 3},
          {"online": true}]}
    """)

    @Test fun `the rows read every computer, what it allows, what waits and what runs there`() {
        val read = BotComputers.decode(answer)
        assertTrue(read.inNetwork)
        assertEquals(listOf("vps", "studio-mac", "desk", "future"), read.computers.map { it.computer })
        val vps = read.computers[0]
        assertEquals(RemoteGrant(files = true, shell = true, folders = listOf("/srv/app", "/srv/tools")), vps.allowed)
        assertEquals(listOf("j1", "7"), vps.jobs?.map { it.id })
        assertEquals(2L, vps.jobs?.get(1)?.exitCode)
        assertTrue(vps.on && vps.editable && vps.holdsFolders)
        assertEquals(RemoteStatus.Online, vps.status)
    }

    @Test fun `what a newer host or a broken field sends reads as little as it can, never a lost answer`() {
        val read = BotComputers.decode(answer).computers
        val future = read[3]
        assertEquals(RemoteReach.Away, future.reach)
        assertNull(future.allowed)
        assertNull(future.jobs)
        assertFalse(future.on || future.editable)
        assertEquals(BotComputers(), BotComputers.decode(JsonPrimitive("nope")))
        assertEquals(BotComputers(), BotComputers.decode(Json.parseToJsonElement("""{"computers": {}}""")))
    }

    @Test fun `an away computer stays read only with when it last answered, a too old one says so`() {
        val read = BotComputers.decode(answer).computers
        val studio = read[1]
        assertEquals(RemoteStatus.Away(1766130000000), studio.status)
        assertTrue(studio.on)
        assertFalse(studio.editable)
        assertEquals(studio.pending, studio.shown)
        assertFalse("waiting for Allow gives no folders yet", studio.holdsFolders)
        assertEquals(RemoteStatus.TooOld, read[2].status)
        assertEquals(RemoteStatus.Away(null), OtherComputer("x").status)
    }

    @Test fun `use the computer turns on only where that screen can be used, and always off`() {
        val grant = RemoteGrant(files = true)
        assertFalse(OtherComputer("vps", allowed = grant).screenToggleable)
        assertTrue(OtherComputer("vps", allowed = grant, computerUse = true).screenToggleable)
        assertTrue(OtherComputer("vps", allowed = grant.copy(screen = true)).screenToggleable)
    }

    @Test fun `only the computers the bot may read files on hold a new thread's folder`() {
        assertEquals(listOf("vps"), BotComputers.decode(answer).folderComputers.map { it.computer })
    }

    @Test fun `a change sends only what it names`() {
        val shell = BotComputerChange(on = true, shell = true).body("b", "vps")
        assertEquals(setOf("botId", "computer", "on", "shell"), shell.keys)
        val on = BotComputerChange.turnOn("/srv/app").body("b", "vps")
        assertEquals(JsonPrimitive(true), on["files"])
        assertEquals(JsonArray(listOf(JsonPrimitive("/srv/app"))), on["folders"])
        assertEquals(setOf("botId", "computer", "on"), BotComputerChange(on = false).body("b", "vps").keys)
    }

    @Test fun `the sandbox switch shows beside shell on a computer that runs it, and sends only itself`() {
        val older = BotComputers.decode(answer).computers.first()
        assertEquals(RemoteSandbox.On, older.allowed?.sandbox)
        assertNull(older.sandboxSupport)
        assertFalse("an older computer doesn't take the switch", older.hasSandboxSwitch)
        val row = OtherComputer.decode(Json.parseToJsonElement("""
            {"computer": "vps", "online": true, "reach": "ready", "sandboxSupport": "partial", "sandboxGaps": "Unix sockets aren't limited",
             "allowed": {"files": true, "shell": true, "screen": false, "sandbox": "off", "folders": ["/a"]}}
        """))!!
        assertEquals(RemoteSandbox.Off, row.allowed?.sandbox)
        assertTrue(row.hasSandboxSwitch)
        assertEquals("Unix sockets aren't limited", row.sandboxGaps)
        val off = BotComputerChange.sandbox(false).body("b", "vps")
        assertEquals(setOf("botId", "computer", "on", "sandbox"), off.keys)
        assertEquals(JsonPrimitive("off"), off["sandbox"])
        val unsupported = row.copy(sandboxSupport = SandboxSupport.Unsupported)
        assertFalse(unsupported.hasSandboxSwitch)
        assertTrue("nothing to turn off: it says so", unsupported.runsUnsandboxed)
        assertFalse("only beside Shell", row.copy(allowed = RemoteGrant(files = true)).hasSandboxSwitch)
    }

    @Test fun `folders are added once and taken out one by one`() {
        val grant = RemoteGrant(files = true, folders = listOf("/srv/app", "/srv/tools"))
        assertEquals(listOf("/srv/app", "/srv/tools", "/srv/web"), BotComputerChange.adding(grant, "/srv/web").folders)
        assertEquals(grant.folders, BotComputerChange.adding(grant, "/srv/app").folders)
        assertEquals(BotComputerChange(on = true, folders = listOf("/srv/tools")), BotComputerChange.removing(grant, "/srv/app"))
    }

    @Test fun `a host from before remote computers hides the section, any other failure shows the host's words`() {
        assertEquals(OtherComputersState.Unsupported, OtherComputersState.failure("Unknown method: botComputers"))
        assertEquals(OtherComputersState.Failed("vps didn't answer"), OtherComputersState.failure("vps didn't answer"))
    }

    @Test fun `only running jobs are listed now, and waiting for Allow follows what was asked`() {
        val vps = BotComputers.decode(answer).computers[0]
        assertEquals(listOf("j1"), vps.running.map { it.id })
        assertFalse(vps.waitsForAllow)
        assertTrue(BotComputers.decode(answer).computers[1].waitsForAllow)
    }

    @Test fun `a typed folder is taken only as a full path there`() {
        assertEquals("/srv/app", remoteFullPath("  /srv/app\n"))
        assertEquals("C:\\work", remoteFullPath("C:\\work"))
        assertEquals("C:/Users/me/app", remoteFullPath("C:/Users/me/app"))
        assertNull(remoteFullPath("~/app"))
        assertNull(remoteFullPath("srv/app"))
        assertNull(remoteFullPath("  "))
    }

    @Test fun `remote browse reads the folders, and nothing from an answer without them`() {
        assertEquals(listOf("/srv/app/web"), remoteFolders(Json.parseToJsonElement("""{"folders": ["/srv/app/web", 3]}""")))
        assertEquals(emptyList<String>(), remoteFolders(Json.parseToJsonElement("""{"error": "x"}""")))
    }

    @Test fun `a remote folder names its computer before the path it works in there`() {
        val made = RemoteFolder.decode(Json.parseToJsonElement(
            """{"computer": "vps", "path": "/srv/app", "worktree": true, "made": {"path": "/w/app", "cwd": "/w/app/web", "branch": "codync/x"}}"""))
        assertEquals("vps:/w/app/web", made?.named)
        assertEquals("vps:/srv/app", RemoteFolder("vps", "/srv/app").named)
        assertNull(RemoteFolder.decode(Json.parseToJsonElement("""{"computer": "vps"}""")))
        assertEquals(setOf("computer", "path"), RemoteFolder("vps", "/srv/app").body().keys)
    }

    @Test fun `a thread with a bot sends its remote folder in place of a folder here`() {
        val setup = ThreadSetup.withBot(cwd = "/Users/kai/app", model = null, remote = RemoteFolder("vps", "/srv/app"))
        val body = setup?.body()
        assertNull(body?.get("cwd"))
        assertEquals(setOf("computer", "path"), body?.get("remote")?.jsonObject?.keys)
        assertNull(ThreadSetup.withBot(cwd = null, model = null, remote = null))
    }

    @Test fun `the botComputers event names its bot, one without is passed over`() {
        assertEquals(MirrorEvent.BotComputers("b1"),
            MirrorEvent.decode(Json.parseToJsonElement("""{"type": "botComputers", "botId": "b1"}""").jsonObject))
        assertEquals(MirrorEvent.Ignored, MirrorEvent.decode(Json.parseToJsonElement("""{"type": "botComputers"}""").jsonObject))
    }

    @Test fun `a task on another computer shows it before its path, and keeps it through the mirror`() {
        val bot = HostClient.decode(Json.parseToJsonElement("""{"id": "b", "name": "Bot", "rev": 1, "work": [
            {"id": "t1", "title": "Fix", "status": "working", "folder": "/Users/kai/bot", "remote": {"computer": "vps", "path": "/srv/app"}},
            {"id": "t2", "title": "Old", "status": "done", "remote": {"computer": "vps", "path": "/srv/tools", "made": {"path": "/w", "cwd": "/w/tools", "branch": "codync/old"}}},
            {"id": "t3", "title": "Bad", "status": "done", "remote": "vps:/srv"}]}""").jsonObject)
        assertEquals(listOf("vps:/srv/app", "vps:/w/tools", null), bot.work.map { it.remote?.named })
        assertEquals(WhereLine(WhereKind.Folder, "vps:/srv/app", "vps:/srv/app"), whereLine(bot.work[0], "/Users/kai"))
        assertEquals(WhereKind.Branch, whereLine(bot.work[1], "/Users/kai")?.kind)
        assertEquals("vps:/srv/app", bot.work[0].wherePath)
        val mirrored = HostClient.decode(Json.parseToJsonElement(WireJson.encodeToString(Bot.serializer(), bot)).jsonObject)
        assertEquals(bot.work.map { it.remote }, mirrored.work.map { it.remote })
    }

    @Test fun `who uses the screen is the bot here by name, else the name the computer gives another computer's bot`() {
        val bots = listOf(HostClient.decode(Json.parseToJsonElement("""{"id": "b1", "name": "Lead", "rev": 1}""").jsonObject))
        assertEquals("Lead", ScreenState(agentBot = "b1", agentName = "Lead").agentShown(bots))
        assertEquals("lead on laptop", ScreenState(agentBot = "lead@k9", agentName = "lead on laptop").agentShown(bots))
        assertNull(ScreenState(agentBot = null, agentName = "stale").agentShown(bots))
        assertNull(ScreenState(agentBot = "x").agentShown(bots))
        assertEquals("lead on laptop", ScreenState.decode(Json.parseToJsonElement(
            """{"agentBot": "lead@k9", "agentName": "lead on laptop"}""").jsonObject).agentShown(bots))
    }

    @Test fun `a cloud computer's bot gets more only after its warning`() {
        assertTrue(BotComputers.decode(Json.parseToJsonElement("""{"inNetwork": true, "cloud": true}""")).cloud)
        assertTrue(BotComputerChange(on = true, shell = true).asksMore && BotComputerChange.sandbox(false).asksMore)
        assertFalse(BotComputerChange(on = true, files = false).asksMore || BotComputerChange.sandbox(true).asksMore || BotComputerChange(on = false).asksMore)
    }
}
