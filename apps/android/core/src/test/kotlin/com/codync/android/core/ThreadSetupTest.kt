package com.codync.android.core

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

class ThreadSetupTest {
    @Test fun `a thread without a bot names its whole setup`() {
        val setup = ThreadSetup.plain(Login("claude", "work"), "/Users/me", null, mapOf("effort" to "high")).body()
        assertEquals(JsonPrimitive("claude"), setup["backend"])
        assertEquals(JsonPrimitive("work"), setup["loginProfile"])
        assertEquals(JsonPrimitive("/Users/me"), setup["cwd"])
        val model = setup["model"]!!.jsonObject
        assertFalse("id" in model)
        assertEquals(buildJsonObject { put("effort", "high") }, model["options"])
        assertEquals(buildJsonObject { put("permission", "ask"); put("mode", "auto") }, setup["approval"])
    }

    @Test fun `the default login and an unknown home are left to the host`() {
        val setup = ThreadSetup.plain(Login("codex"), null, "gpt", emptyMap()).body()
        assertEquals(JsonPrimitive(""), setup["loginProfile"])
        assertFalse("cwd" in setup)
        assertFalse("an empty home is none", "cwd" in ThreadSetup.plain(Login("codex"), "", "gpt", emptyMap()).body())
        assertEquals(JsonPrimitive("gpt"), setup["model"]!!.jsonObject["id"])
    }

    @Test fun `a thread with a bot sends only the folder and model picked`() {
        assertNull(ThreadSetup.withBot(cwd = null, model = null))
        val body = ThreadSetup.withBot("/p/app", ThreadSetup.Model("sonnet", mapOf("effort" to "high")))!!.body()
        assertEquals("the bot's agent, login and approvals stay", setOf("cwd", "model"), body.keys)
        assertEquals(JsonPrimitive("/p/app"), body["cwd"])
        assertEquals(buildJsonObject { put("effort", "high") }, body["model"]!!.jsonObject["options"])
        assertEquals(setOf("cwd"), ThreadSetup.withBot("/p/docs", null)!!.body().keys)
    }

    @Test fun `a thread's row names its model and login`() {
        fun decode(task: String) = HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"Bot","rev":1,"work":[$task]}""").jsonObject).work.single()
        val task = decode("""{"id":"t","title":"T","status":"working","model":{"id":"sonnet","options":{"effort":"high"}},"loginProfile":"work"}""")
        assertEquals(ThreadSetup.Model("sonnet", mapOf("effort" to "high")), task.model)
        assertEquals("work", task.loginProfile)
        val agentDefault = decode("""{"id":"t","title":"T","status":"working","model":{"id":null,"options":{}},"loginProfile":""}""")
        assertEquals(ThreadSetup.Model(null), agentDefault.model)
        assertNull(agentDefault.loginProfile)
        val older = decode("""{"id":"t","title":"T","status":"working"}""")
        assertNull("an older host says nothing of it", older.model)
        assertNull(older.loginProfile)
    }

    @Test fun `a model this app can't read is the model alone, or none`() {
        fun decode(model: String) = HostClient.decode(Json.parseToJsonElement(
            """{"id":"b","name":"Bot","rev":1,"work":[{"id":"t","status":"working","model":$model,"loginProfile":7}]}""").jsonObject).work.single()
        assertEquals(ThreadSetup.Model("opus"), decode("""{"id":"opus","options":{"effort":3}}""").model)
        assertEquals(ThreadSetup.Model(null), decode("""{"id":""}""").model)
        assertNull(decode(""""opus"""").model)
        assertNull("a login this app can't read is the default", decode("null").loginProfile)
    }

    @Test fun `a thread's model survives the mirror's copy`() {
        val bot = HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"Bot","rev":1,"work":[
            {"id":"t","status":"working","model":{"id":"sonnet","options":{"effort":"high"}},"loginProfile":"work"},
            {"id":"u","status":"waiting","model":{"options":{}}}]}""").jsonObject)
        assertEquals(bot, HostClient.decode(Json.parseToJsonElement(WireJson.encodeToString(Bot.serializer(), bot)).jsonObject))
    }

    @Test fun `a bot's new thread starts on its threads' agent`() {
        val bot = Bot("b", "Mika", backend = "claude", loginProfile = "work", model = "opus", modelOptions = mapOf("effort" to "high"))
        assertEquals(Fallback("claude", model = "opus", modelOptions = mapOf("effort" to "high"), loginProfile = "work"), bot.threadsAgent)
        val advisor = bot.copy(threadAgent = Fallback("codex", model = "gpt-5"))
        assertEquals("Advisor mode: the threads' agent", Login("codex"), advisor.threadsAgent.login)
        assertEquals(ThreadSetup.Model("gpt-5"), ThreadSetup.Model.of(advisor.threadsAgent))
    }

    @Test fun `a thread's model pick waits for the save still out and isn't resent once refused`() {
        val claude = Login("claude")
        val saved = ThreadPick(claude, ThreadSetup.Model("sonnet"))
        val first = ThreadPick(claude, ThreadSetup.Model("opus"))
        val second = ThreadPick(claude, ThreadSetup.Model("haiku"))
        fun toSend(
            draft: ThreadPick, sent: ThreadPick? = null, failed: ThreadPick? = null,
            saving: Boolean = false, online: Boolean = true,
        ) = ThreadPick.toSend(draft, saved, sent, failed, saving, online)
        assertEquals(first, toSend(first))
        assertNull("the row names it", toSend(saved))
        assertNull("offline", toSend(first, online = false))
        assertNull("the first pick is still out", toSend(second, sent = first, saving = true))
        assertEquals("sent once the first is back", second, toSend(second, sent = first))
        assertNull("already sent", toSend(first, sent = first))
        assertEquals("going back to the row's model is sent too", saved, toSend(saved, sent = first))
        assertNull("refused: not resent on its own", toSend(first, failed = first))
        assertEquals(second, toSend(second, failed = first))
    }

    @Test fun `another login of the thread's agent keeps its model and another agent starts on its default`() {
        val saved = ThreadPick(Login("claude"), ThreadSetup.Model("opus", mapOf("effort" to "high")))
        assertEquals(ThreadPick(Login("claude", "work"), saved.model), saved.picked(Login("claude", "work")))
        assertEquals(ThreadPick(Login("codex"), ThreadSetup.Model()), saved.picked(Login("codex")))
        assertEquals("a login on its own is a pick to send", saved.picked(Login("claude", "work")),
            ThreadPick.toSend(saved.picked(Login("claude", "work")), saved, null, null, saving = false, online = true))
    }

    @Test fun aThreadWithoutABotStartsOnWhatTheLastOneDid() {
        val json = { text: String -> kotlinx.serialization.json.Json.parseToJsonElement(text) }
        val setup = ThreadSetup.decode(json(
            """{"backend":"codex","loginProfile":"","model":{"id":"gpt-5","options":{"effort":"high"}},"approval":{"permission":"allow","mode":null}}""",
        ))!!
        assertEquals(ThreadPick(Login("codex"), ThreadSetup.Model("gpt-5", mapOf("effort" to "high"))), ThreadPick.lastOf(setup))
        assertEquals(ThreadSetup.Approval("allow"), setup.approval)
        assertEquals("its approvals go with it", setup.approval, ThreadSetup.plain(Login("codex"), null, "gpt-5", emptyMap(), setup.approval).approval)
        assertEquals(null, ThreadSetup.decode(kotlinx.serialization.json.JsonNull))
        assertEquals(null, ThreadPick.lastOf(ThreadSetup.decode(json("""{"model":{"id":"x"}}"""))!!))
    }
}
