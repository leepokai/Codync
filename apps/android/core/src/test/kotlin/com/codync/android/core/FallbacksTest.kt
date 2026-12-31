package com.codync.android.core

import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test

/** The banner as English reads it: the phrase with its names put in. */
private fun Bot.stepBanner(name: (Login, own: Boolean) -> String, clock: (Long) -> String, now: Long = System.currentTimeMillis()) =
    stepBannerPhrase(name, clock, now)?.let { fill(it.key, it.values) }

class FallbacksTest {
    @Test fun switchShowsTheResetOnlyForUsage() {
        val change = buildJsonObject {
            put("fromName", "Claude · Opus")
            put("toName", "Claude · Sonnet")
            put("label", "Usage limit")
            put("reason", "usageLimit")
            put("resetsAt", 5)
        }
        assertEquals("Usage limit · Resets 5", change.switchNote({ it }, Long::toString))
        val back = JsonObject(change + mapOf("back" to JsonPrimitive(true), "label" to JsonPrimitive("Switched back")))
        assertEquals("Switched back", back.switchNote({ it }, Long::toString))
    }

    @Test fun `a bot decodes its fallbacks, the step it runs on and its resting agents, and an older host's without them`() {
        val bot = HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"Scout","backend":"claude",
            "fallbacks":[{"backend":"codex","model":"gpt-5.5","modelOptions":{"effort":"high"}},{"backend":"gemini","model":null}],
            "mode":"bypassPermissions","runningMode":"workspace","selfFallbacks":false,"agentStep":{"step":1,"agent":"codex","model":"gpt-5.5","since":5,"reason":"usageLimit"},
            "resting":[{"agent":"claude","until":2000,"reason":"usageLimit"},{"agent":"gemini","until":500,"reason":"signedOut"}]}""").jsonObject)
        assertEquals(listOf(Fallback("codex", model = "gpt-5.5", modelOptions = mapOf("effort" to "high")), Fallback("gemini")), bot.fallbacks)
        assertEquals(false, bot.selfFallbacks)
        assertEquals("workspace", bot.runningMode)
        assertEquals("bypassPermissions", bot.mode)
        assertEquals("codex", bot.agentStep?.agent)
        assertEquals("Usage resets 3:00 PM", bot.restOf(Login("claude"), now = 1000)?.line("3:00 PM"))
        assertNull("a rest whose time has passed is over", bot.restOf(Login("gemini"), now = 1000))
        assertEquals("Resting until 3:00 PM", bot.resting.last().line("3:00 PM"))

        val old = HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"Scout","agentStep":null}""").jsonObject)
        assertNull(old.fallbacks); assertNull(old.selfFallbacks); assertNull(old.agentStep); assertTrue(old.resting.isEmpty())
        assertNull(old.threadAgent); assertNull(old.threadFallbacks)
    }

    @Test fun `a chat runs on its fallback's login and model while on one, else its own`() {
        fun bot(json: String) = HostClient.decode(Json.parseToJsonElement(json).jsonObject)
        val own = bot("""{"id":"b","name":"S","backend":"claude","loginProfile":"w","model":"opus","modelOptions":{"effort":"high"}}""")
        assertEquals(ThreadPick(Login("claude", "w"), ThreadSetup.Model("opus", mapOf("effort" to "high"))), own.chatPick)
        val onStep = bot("""{"id":"b","name":"S","backend":"claude","model":"opus","agentStep":{"step":1,"agent":"codex","loginProfile":"c1",
            "model":"gpt-5.5","modelOptions":{"effort":"low"},"since":1,"headBack":true}}""")
        assertEquals(ThreadPick(Login("codex", "c1"), ThreadSetup.Model("gpt-5.5", mapOf("effort" to "low"))), onStep.chatPick)
        assertTrue(onStep.agentStep!!.headBack)
        assertFalse("an older host's step says nothing of its own login", bot("""{"id":"b","name":"S","agentStep":{"step":1,"agent":"codex"}}""").agentStep!!.headBack)
    }

    @Test fun `a model of a login rests on its own, and its row says when it resets`() {
        val bot = HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"S","backend":"claude",
            "resting":[{"agent":"claude","until":2000,"reason":"usageLimit","model":"fable"},{"agent":"codex","until":3000,"reason":"usageLimit"}]}""").jsonObject)
        assertNull("the login itself runs its next model", bot.restOf(Login("claude"), now = 1000))
        assertEquals("fable", bot.seatRest(Login("claude"), now = 1000)?.model)
        assertEquals(FallbackPhrase("Resets {time}", mapOf("time" to "3:00 PM")), bot.seatRest(Login("claude"), now = 1000)?.shortLine("3:00 PM"))
        assertEquals(FallbackPhrase("Resets {time}", mapOf("time" to "3:00 PM")), bot.seatRest(Login("codex"), now = 1000)?.shortLine("3:00 PM"))
        assertNull(bot.seatRest(Login("claude"), now = 2500))
    }

    @Test fun `a resting model is named by its family on Claude Code, and by its id as it is written on any other agent`() {
        fun named(agent: String, model: String?) = Resting(agent = agent, until = 2000, reason = "usageLimit", model = model).modelName(default = "Default")
        assertEquals("Fable", named("claude", "fable"))
        assertEquals("gateway/glm", named("opencode", "gateway/glm"))
        assertEquals("Default", named("kimi", "default"))
        assertNull("the whole login rests", named("codex", null))
    }

    @Test fun `a model menu on a fallback says why, until when, and once its own login is back`() {
        val clock = { _: Long -> "3:00 PM" }
        fun line(rest: HeadRest?, back: Boolean = false) = fallbackStatusPhrase("Codex", "Claude Code", rest, back, clock).let { fill(it.key, it.values) }
        assertEquals("Using Codex: Claude Code reached its usage limit, resets 3:00 PM", line(HeadRest(2000, "usageLimit")))
        assertEquals("Using Codex while Claude Code is signed out", line(HeadRest(2000, "signedOut")))
        assertEquals("Using Codex while Claude Code can't answer", line(null))
        assertEquals("Claude Code has recovered; your next message goes back to it", line(HeadRest(2000, "usageLimit"), back = true))
    }

    @Test fun `the status row says in short why the head rests, with its model when the step is on its login`() {
        val clock = { _: Long -> "3:00 PM" }
        fun short(rest: HeadRest?, back: Boolean = false, on: Login = Login("codex"), headModel: String? = null) =
            fallbackShort(on, Login("claude"), headModel, rest, back, "Default", clock)
        assertEquals(FallbackShort(null, "Usage limit", FallbackPhrase("Resets {time}", mapOf("time" to "3:00 PM"))), short(HeadRest(2000, "usageLimit")))
        assertEquals("only a usage limit says a time", FallbackShort(null, "Signed out", null), short(HeadRest(2000, "signedOut")))
        assertEquals(FallbackShort(null, "Can't answer", null), short(null))
        assertEquals("Recovered", short(null, back = true).reason)
        assertEquals("opus", short(null, on = Login("claude"), headModel = "opus").model)
        assertEquals("Default", short(null, on = Login("claude"), headModel = "default").model)
    }

    @Test fun `every status line and note a fallback shows has its phrase in the catalog`() {
        val catalog = Json.parseToJsonElement(java.io.File("../../ios/Kit/Sources/CodyncKit/Resources/Languages/zh-Hant.json").readText()).jsonObject
        val keys = listOf(HeadRest(1, "usageLimit"), null).map { fallbackStatusPhrase("a", "b", it, false, { "" }).key } +
            fallbackStatusPhrase("a", "b", null, true, { "" }).key + Resting(reason = "usageLimit").shortLine("").key +
            ModelFallbackNotice("claude", "Fable", "Opus", null).phrase.key +
            listOf("usageLimit", "outOfCredits", "rateLimited", "overloaded", "signedOut", "providerAuth", "notStarting", "other")
                .map { Resting(reason = it).reasonName } +
            "Your next message goes back to it" + "Recovered" + "Switch back"
        for (key in keys) assertTrue(key, key in catalog)
    }

    @Test fun `a notice says when its waiting turn goes out again, and which model took over`() {
        fun notice(data: String) = Entry.decode(Json.parseToJsonElement("""{"id":"e","seq":1,"botId":"b","rev":1,"kind":"notice","data":$data}""").jsonObject)
        assertEquals(ResendNotice(5000, ResendState.Pending), notice("""{"text":"x","resend":{"at":5000,"state":"pending"}}""").resend)
        assertEquals(ResendState.Cancelled, notice("""{"resend":{"at":5000,"state":"cancelled"}}""").resend?.state)
        assertNull("a state this app doesn't know", notice("""{"resend":{"at":5000,"state":"later"}}""").resend)
        assertNull(notice("""{"text":"x"}""").resend)
        val model = notice("""{"modelFallback":{"agent":"claude","from":"Fable","to":"Opus","resetsAt":9000}}""").modelFallback
        assertEquals(ModelFallbackNotice("claude", "Fable", "Opus", 9000), model)
        assertEquals("Fable reached its weekly limit; Opus carries on", model?.phrase?.let { fill(it.key, it.values) })
        assertNull(notice("""{"modelFallback":{"agent":"claude","from":"Fable"}}""").modelFallback)
    }

    @Test fun `a new step suggests the other signed-in logins of the bot's own agent`() {
        val claude = WireJson.decodeFromString<AgentBackend>("""{"id":"claude","name":"Claude Code","signedIn":true,
            "loginProfiles":[{"id":"a1","signedIn":true},{"id":"a2","signedIn":false}]}""")
        assertEquals(listOf(Login("claude"), Login("claude", "a1")), claude.suggestedLogins(Login("claude", "w"), listOf(Login("claude", "w"))))
        assertEquals(listOf(Login("claude", "a1")), claude.suggestedLogins(Login("claude"), listOf(Login("claude"))))
        assertEquals("a default login waiting on a sign-in isn't suggested", listOf(Login("claude", "a1")),
            claude.copy(signedIn = false).suggestedLogins(Login("claude", "w"), listOf(Login("claude", "w"))))
        assertEquals("another agent's logins aren't", emptyList<Login>(), claude.suggestedLogins(Login("codex"), listOf(Login("codex"))))
    }

    @Test fun `bots mix agents when they run more than one, counting a fallback and leaving groups out`() {
        fun bot(json: String) = HostClient.decode(Json.parseToJsonElement(json).jsonObject)
        val claude = bot("""{"id":"a","name":"A","backend":"claude"}""")
        val onCodex = bot("""{"id":"b","name":"B","backend":"claude","agentStep":{"step":1,"agent":"codex","since":1}}""")
        val group = bot("""{"id":"g","name":"G","kind":"group","backend":"codex"}""")
        assertEquals("codex", onCodex.runningAgent)
        assertFalse(listOf(claude, bot("""{"id":"c","name":"C","backend":"claude"}"""), group).mixesAgents())
        assertTrue(listOf(claude, onCodex).mixesAgents())
    }

    @Test fun `the draft sends the whole list, leaves it out for an older host, and drops a fallback that becomes the bot's agent`() {
        val draft = BotDraft.from(Bot("b", "Scout", backend = "claude", fallbacks = listOf(Fallback("codex"), Fallback("gemini")), selfFallbacks = true))
        val sent = draft.body(null).getValue("fallbacks").jsonArray.map { it.jsonObject }
        assertEquals(listOf("codex", "gemini"), sent.map { it["backend"]?.jsonPrimitive?.content })
        assertEquals(JsonObject(emptyMap()), sent.first()["modelOptions"])
        assertEquals(JsonPrimitive(true), draft.body(null)["selfFallbacks"])
        assertEquals(listOf("gemini"), draft.withAgent(Login("codex")).fallbacks?.map { it.backend })
        assertEquals("codex", draft.withAgent(Login("codex")).backend)
        // A custom command a bot set goes back as it came.
        val custom = draft.copy(fallbacks = listOf(Fallback("custom", command = "my-agent --acp")))
        assertEquals("my-agent --acp", custom.body(null).getValue("fallbacks").jsonArray.single().jsonObject["command"]?.jsonPrimitive?.content)
        assertFalse(WireJson.parseToJsonElement(draft.template()).jsonObject.keys.any { it in setOf("fallbacks", "selfFallbacks") })

        val old = BotDraft.from(Bot("b", "Scout", backend = "claude"))
        assertFalse("fallbacks" in old.body(null) || "selfFallbacks" in old.body(null))
        assertFalse("nor Thread settings", "threadAgent" in old.body(null) || "threadFallbacks" in old.body(null))
        assertNull(old.withAgent(Login("codex")).fallbacks)
    }

    @Test fun `Thread settings starts the threads on the bot's own agent and chain, and another threads' agent drops its login from theirs`() {
        val codex = Fallback("codex")
        val draft = BotDraft.from(HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"Scout","backend":"claude","model":"opus",
            "fallbacks":[{"backend":"codex"}],"threadAgent":null,"threadFallbacks":[]}""").jsonObject))
        assertEquals("a host with Thread settings: off is sent as null", JsonNull, draft.body(null)["threadAgent"])
        assertEquals(JsonArray(emptyList()), draft.body(null)["threadFallbacks"])
        val on = draft.withThreadSettings(true, emptyList(), options = false)
        assertEquals(Fallback("claude", model = "opus"), on.threadAgent)
        assertEquals(listOf(codex), on.threadFallbacks)
        assertEquals("claude", on.body(null)["threadAgent"]?.jsonObject?.get("backend")?.jsonPrimitive?.content)
        assertFalse("a template names no agent of this computer's",
            WireJson.parseToJsonElement(on.template()).jsonObject.keys.any { it in setOf("threadAgent", "threadFallbacks") })
        val moved = on.copy(threadFallbacks = listOf(codex, Fallback("codex", loginProfile = "c1"))).withThreadAgent(Login("codex"))
        assertEquals(Fallback("codex"), moved.threadAgent)
        assertEquals(listOf(Login("codex", "c1")), moved.threadFallbacks?.map { it.login })
        assertSame(moved, moved.withThreadAgent(Login("codex")))
        assertEquals("the chat's chain is its own", listOf(codex), moved.fallbacks)
        val off = moved.withThreadSettings(false, emptyList(), options = false)
        assertNull(off.threadAgent)
        assertEquals(emptyList<Fallback>(), off.threadFallbacks)
        val missing = WireJson.decodeFromString<AgentBackend>("""{"id":"qwen","name":"Qwen"}""")
        val gemini = WireJson.decodeFromString<AgentBackend>("""{"id":"gemini","name":"Gemini","available":true}""")
        assertEquals("the picker has no custom command", Fallback("gemini"), draft.copy(backend = "custom").withThreadSettings(true, listOf(missing, gemini), options = false).threadAgent)
    }

    @Test fun `Thread settings copy the chat's permissions, Fast mode and summarizing, and each left alone follows the chat's`() {
        val draft = BotDraft.from(HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"Scout","backend":"claude","mode":"plan",
            "fastMode":true,"compaction":"early","threadAgent":null,"threadFallbacks":[]}""").jsonObject))
        assertFalse("off: nothing of the threads' is sent", listOf("threadMode", "threadFastMode", "threadCompaction").any { it in draft.body(null) })
        val on = draft.withThreadSettings(true, emptyList(), options = true)
        assertEquals(Triple("plan", true, Compaction.Early), Triple(on.threadMode, on.threadFastMode, on.threadCompaction))
        assertEquals(JsonPrimitive("early"), on.body(null)["threadCompaction"])
        assertFalse("a template names none", WireJson.parseToJsonElement(on.template()).jsonObject.keys.any { it.startsWith("thread") })
        val other = draft.copy(backend = "custom").withThreadSettings(true, listOf(WireJson.decodeFromString<AgentBackend>("""{"id":"codex","name":"Codex","available":true}""")), options = true)
        assertEquals("another agent starts without Fast mode", false, other.threadFastMode)
        assertNull("an older host gets none", draft.withThreadSettings(true, emptyList(), options = false).threadMode)
        val unset = on.copy(threadMode = null, threadFastMode = null, threadCompaction = null)
        assertEquals(Triple("plan", true, Compaction.Early), Triple(unset.threadModeShown, unset.threadFastShown, unset.threadCompactionShown))
        assertFalse("the chat's Fast mode stays on its agent", unset.withThreadAgent(Login("codex")).threadFastShown)
        val off = on.withThreadSettings(false, emptyList(), options = true)
        assertNull(off.threadMode ?: off.threadFastMode ?: off.threadCompaction)
    }

    @Test fun `a step runs on a login profile, and rests and the step in use match by login`() {
        val bot = HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"Scout","backend":"claude","loginProfile":"a1",
            "fallbacks":[{"backend":"claude","loginProfile":"a2"},{"backend":"claude","loginProfile":null},{"backend":"codex"}],
            "agentStep":{"step":1,"agent":"claude","loginProfile":"a2","since":5},
            "resting":[{"agent":"claude","loginProfile":"a1","until":2000,"reason":"usageLimit"}]}""").jsonObject)
        assertEquals(listOf(Login("claude", "a2"), Login("claude"), Login("codex")), bot.fallbacks?.map { it.login })
        assertEquals(bot.fallbacks?.first()?.login, bot.agentStep?.login)
        assertNotNull(bot.restOf(bot.login, now = 1000))
        assertNull("another login of the same agent isn't resting", bot.restOf(Login("claude"), now = 1000))
        val draft = BotDraft.from(bot)
        val sent = draft.body(null).getValue("fallbacks").jsonArray.map { it.jsonObject["loginProfile"] }
        assertEquals(listOf(JsonPrimitive("a2"), JsonNull, JsonNull), sent)
    }

    @Test fun `the banner tells two logins of one agent apart`() {
        fun bot(step: String) = HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"B","backend":"claude","agentStep":$step}""").jsonObject)
        val name = { login: Login, own: Boolean -> login.backend + (login.loginProfile?.let { " ($it)" } ?: if (own) " (Default login profile)" else "") }
        val clock = { _: Long -> "3:00 PM" }
        assertEquals("Using claude (Work) while claude (Default login profile) can't answer",
            bot("""{"step":1,"agent":"claude","loginProfile":"Work","since":1}""").stepBanner(name, clock))
        assertEquals("Using codex while claude can't answer", bot("""{"step":1,"agent":"codex","since":1}""").stepBanner(name, clock))
        assertNull(bot("null").stepBanner(name, clock))
    }

    @Test fun `only a usage limit gives the banner a reset time, other rests name their reason`() {
        fun resting(reason: String) = HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"B","backend":"claude",
            "agentStep":{"step":1,"agent":"codex","since":1},"resting":[{"agent":"claude","until":2000,"reason":"$reason"}]}""").jsonObject)
        val name = { login: Login, _: Boolean -> login.backend }
        val clock = { _: Long -> "3:00 PM" }
        assertEquals("Using codex: claude reached its usage limit, resets 3:00 PM", resting("usageLimit").stepBanner(name, clock, now = 1000))
        for (reason in listOf("signedOut", "rateLimited", "outOfCredits", "overloaded", "notStarting")) {
            assertFalse(reason, resting(reason).stepBanner(name, clock, now = 1000).orEmpty().contains("resets"))
        }
        assertEquals("Using codex while claude is signed out", resting("signedOut").stepBanner(name, clock, now = 1000))
        // The same words as the model menu's status row, the recovered line too.
        val back = HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"B","backend":"claude",
            "agentStep":{"step":1,"agent":"codex","since":1,"headBack":true}}""").jsonObject)
        assertEquals("claude has recovered; your next message goes back to it", back.stepBanner(name, clock, now = 1000))
    }

    @Test fun `every banner the host can cause has its phrase in the catalog`() {
        val catalog = Json.parseToJsonElement(java.io.File("../../ios/Kit/Sources/CodyncKit/Resources/Languages/zh-Hant.json").readText()).jsonObject
        // The reasons `rest::record` rests an agent for, and none; a missing model or mode never rests one.
        for (reason in listOf(null, "usageLimit", "outOfCredits", "rateLimited", "overloaded", "signedOut", "notStarting")) {
            val rest = reason?.let { ""","resting":[{"agent":"claude","until":2000,"reason":"$it"}]""" }.orEmpty()
            val bot = HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"B","backend":"claude","agentStep":{"step":1,"agent":"codex","since":1}$rest}""").jsonObject)
            val key = bot.stepBannerPhrase({ login, _ -> login.backend }, { "3:00 PM" }, now = 1000)!!.key
            assertTrue("$reason: $key", key in catalog)
        }
    }

    @Test fun `a login profile name holding while stays one name`() {
        val bot = HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"B","backend":"claude","loginProfile":"Work while traveling",
            "agentStep":{"step":1,"agent":"codex","since":1},
            "resting":[{"agent":"claude","loginProfile":"Work while traveling","until":2000,"reason":"signedOut"}]}""").jsonObject)
        val name = { login: Login, own: Boolean -> login.backend + (login.loginProfile?.let { " ($it)" } ?: if (own) " (Default login profile)" else "") }
        val clock = { _: Long -> "3:00 PM" }
        val phrase = bot.stepBannerPhrase(name, clock, now = 1000)
        // The phrase keeps its slot, and the whole name is one value: translating the phrase never sees the name.
        assertEquals("Using {to} while {own} is signed out", phrase?.key)
        assertEquals(mapOf("to" to "codex", "own" to "claude (Work while traveling)"), phrase?.values)
        assertEquals("Using codex while claude (Work while traveling) is signed out", phrase?.let { fill(it.key, it.values) })
    }

    @Test fun `a new step takes a login the chain doesn't have, signed in`() {
        val claude = WireJson.decodeFromString<AgentBackend>("""{"id":"claude","name":"Claude Code",
            "loginProfiles":[{"id":"a1","signedIn":true},{"id":"a2","signedIn":true},{"id":"a3","signedIn":false}]}""")
        assertEquals(listOf(null, "a1", "a2"), claude.freeLogins(emptyList()))
        assertEquals(listOf("a2"), claude.freeLogins(listOf(Login("claude"), Login("claude", "a1"), Login("codex", "a2"))))
        val codex = WireJson.decodeFromString<AgentBackend>("""{"id":"codex","name":"Codex"}""")
        assertEquals(listOf<String?>(null), codex.freeLogins(listOf(Login("claude"))))
        assertEquals(emptyList<String?>(), codex.freeLogins(listOf(Login("codex"))))
    }

    @Test fun `a step picked in place gets its own back on its own agent`() {
        val claude = WireJson.decodeFromString<AgentBackend>("""{"id":"claude","name":"Claude Code",
            "loginProfiles":[{"id":"a1","signedIn":true},{"id":"a2","signedIn":false}]}""")
        val codex = WireJson.decodeFromString<AgentBackend>("""{"id":"codex","name":"Codex"}""")
        val taken = listOf(Login("claude"), Login("codex"))
        assertEquals(Fallback("claude", loginProfile = "a1"), claude.stepOn(taken))
        val own = Fallback("claude", model = "opus", modelOptions = mapOf("effort" to "high"), loginProfile = "a2")
        assertEquals(own, claude.stepOn(taken, own))
        // A login the chain has comes again on another model: an agent with every login taken lands on its first.
        assertEquals(Fallback("codex"), codex.stepOn(taken))
        // Its signed-out login stays a choice, and so do the ones the chain has.
        assertEquals(listOf(null, "a1", "a2"), claude.stepLogins(own.login))
    }

    @Test fun `one login comes again in the chain on another model`() {
        val opus = Fallback("claude", model = "opus"); val sonnet = Fallback("claude", model = "sonnet")
        assertFalse(opus.sameStep(sonnet))
        assertTrue("default is no model", Fallback("claude").sameStep(Fallback("claude", model = "default")))
        val chain = listOf(sonnet, Fallback("claude"), Fallback("codex"))
        assertEquals(chain, chain.behind(opus))
        assertEquals(listOf(Fallback("claude"), Fallback("codex")), chain.behind(sonnet))
        assertEquals(emptyList<Fallback>(), listOf(Fallback("codex", model = "o3")).behind(Fallback("codex")))
        // Two models of one login name their models, and the host says how the head's own model rests.
        val bot = Bot("b", "Scout", backend = "claude", model = "opus",
            agentStep = AgentStep(step = 1, agent = "claude", model = "sonnet", headRest = ThreadFallback.Rest(5000, "usageLimit")))
        val phrase = bot.stepBannerPhrase({ login, _ -> login.backend }, { "3:00 PM" }, now = 1000)!!
        assertEquals("Using claude · sonnet: claude · opus reached its usage limit, resets 3:00 PM", fill(phrase.key, phrase.values))
    }

    @Test fun `switching agent drops only the step on that agent's own login`() {
        val draft = BotDraft(backend = "claude", loginProfile = "a1", fallbacks = listOf(Fallback("codex"), Fallback("codex", loginProfile = "c1"), Fallback("claude")))
        val switched = draft.withAgent(Login("codex"))
        assertNull(switched.loginProfile)
        assertEquals(listOf(Login("codex", "c1"), Login("claude")), switched.fallbacks?.map { it.login })
    }

    @Test fun `a login of the chain picked for the bot or its threads leaves the chain, and another login of its agent keeps the model`() {
        val home = Fallback("codex"); val work = Fallback("codex", loginProfile = "w")
        val draft = BotDraft(backend = "claude", model = "opus", fallbacks = listOf(home, work))
        val onWork = draft.withAgent(work.login)
        assertEquals(Triple(work.login, null as String?, listOf(home)), Triple(onWork.login, onWork.model, onWork.fallbacks))
        val back = onWork.copy(model = "gpt").withAgent(home.login)
        assertEquals(Triple(home.login, "gpt", emptyList<Fallback>()), Triple(back.login, back.model, back.fallbacks))
        assertSame(back, back.withAgent(home.login))
        val threads = draft.copy(threadAgent = Fallback("claude"), threadFallbacks = listOf(home, work)).withThreadAgent(work.login)
        assertEquals(work.login, threads.threadAgent?.login)
        assertEquals(listOf(home), threads.threadFallbacks)
    }

    @Test fun `each agent is a row per login, its default first, and keeps the one in use once signed out`() {
        val claude = AgentBackend("claude", "Claude", defaultLoginProfile = DefaultLoginProfile("me@home"),
            loginProfiles = listOf(LoginProfile("w", "Work", signedIn = true), LoginProfile("x", signedIn = false)))
        val agents = listOf(claude, AgentBackend("codex", "Codex"))
        fun names(on: Login, logins: ((AgentBackend) -> List<String?>)? = null) = agents.loginSeats(on, "Default", "New", logins).map { it.name }
        assertEquals(listOf("Claude · me@home", "Claude · Work", "Codex"), names(Login("codex")))
        assertEquals(listOf("Claude · me@home", "Claude · Work", "Claude · New", "Codex"), names(Login("claude", "x")))
        assertEquals(listOf("Claude · Work"), names(Login("claude"), { if (it.id == "claude") listOf("w") else emptyList() }))
        assertEquals(LoginSeat(Login("claude", "w"), "Claude", "Work"), agents.loginSeats(Login("codex"), "Default", "New")[1])
    }

    @Test fun `an agent's row says when a usage limit resets, else why it rests, and a model's own rest only on that model`() {
        val later = System.currentTimeMillis() + 60_000
        val bot = Bot("b", resting = listOf(Resting("claude", later, "usageLimit", model = "opus"), Resting("codex", later, "signedOut"), Resting("claude", 1, "usageLimit", model = "sonnet")))
        assertEquals(FallbackPhrase("Resets {time}", mapOf("time" to "3:00 PM")), bot.restOf(Login("claude"), "claude-Opus-4-5")?.shortLine("3:00 PM"))
        assertEquals(FallbackPhrase("Signed out", emptyMap()), bot.restOf(Login("codex"))?.shortLine("3:00 PM"))
        assertEquals("its provider's key was refused", FallbackPhrase("Provider refused", emptyMap()),
            Resting("opencode", later, "providerAuth", model = "gateway/glm").shortLine("3:00 PM"))
        assertNull(bot.restOf(Login("claude"), "claude-sonnet-4-5"))
        assertNull(bot.restOf(Login("claude", "w"), "claude-opus-4-5"))
    }

    @Test fun `an agent's row with no model picked rests with the agent's default, which is Opus on Claude Code`() {
        val later = System.currentTimeMillis() + 60_000
        val bot = Bot("b", resting = listOf(Resting("claude", later, "usageLimit", model = "opus"), Resting("claude", later, "usageLimit", "w", "fable"),
            Resting("kimi", later, "usageLimit", model = "default")))
        for (none in listOf(null, "", "default")) {
            assertNotNull(bot.restOf(Login("claude"), none))
            assertNull("another family rests", bot.restOf(Login("claude", "w"), none))
            assertNotNull(bot.restOf(Login("kimi"), none))
        }
    }

    @Test fun `a model of another agent rests by its id`() {
        val later = System.currentTimeMillis() + 60_000
        val bot = Bot("b", resting = listOf(Resting("opencode", later, "usageLimit", model = "gateway/glm")))
        assertNotNull(bot.restOf(Login("opencode"), "gateway/glm"))
        assertNull("another model whose id starts the same", bot.restOf(Login("opencode"), "gateway/glm-5"))
        assertNull(bot.restOf(Login("opencode"), null as String?))
    }

    @Test fun `a default login that isn't there is left out, unless it's in use, and an agent without a login with it`() {
        val claude = AgentBackend("claude", "Claude", signedIn = false,
            loginProfiles = listOf(LoginProfile("w", "Work", signedIn = true), LoginProfile("x", signedIn = false)))
        fun logins(agent: AgentBackend, on: Login) = listOf(agent).loginSeats(on, "Default", "New").map { it.login.loginProfile }
        assertEquals(listOf<String?>("w"), logins(claude, Login("codex")))
        assertEquals(listOf<String?>("w", "x"), logins(claude, Login("claude", "x")))
        assertEquals(listOf(null, "w"), logins(claude, Login("claude")))
        assertEquals("the host decides", listOf(null, "w"), logins(claude.copy(defaultLogin = true), Login("codex")))
        val dirac = AgentBackend("dirac", "Dirac", available = true, defaultLogin = false, loginProfiles = emptyList())
        assertEquals(emptyList<String?>(), logins(dirac, Login("claude")))
        assertEquals(listOf<String?>(null), logins(dirac, Login("dirac")))
        assertEquals(emptyList<FallbackChoice>(), addChoices(listOf(dirac), Fallback("claude"), listOf(Fallback("claude"))) { null })
    }

    @Test fun `plus offers a login the chain has again on a model it doesn't run, until its models run out`() {
        val claude = WireJson.decodeFromString<AgentBackend>("""{"id":"claude","name":"Claude Code","available":true}""")
        val codex = WireJson.decodeFromString<AgentBackend>("""{"id":"codex","name":"Codex","available":true}""")
        val listed = { ids: List<String> -> AgentModels(listOf(AgentModel("default", "Default (recommended)")) + ids.map { AgentModel(it, it.uppercase()) }) }
        val codexModels = { l: Login -> if (l.backend == "codex") listed(listOf("o3", "o4")) else null }
        val head = Fallback("claude", model = "opus")
        val onCodex = listOf(head, Fallback("codex"))
        fun steps(chain: List<Fallback>, models: (Login) -> AgentModels?, on: Fallback = head) =
            addChoices(listOf(claude, codex), on, chain, models).map { Triple(it.step.backend, it.step.model, it.unknown) }
        assertEquals(listOf(Triple("claude", null, false), Triple("codex", "o3", false)), steps(onCodex, codexModels))
        // Added twice, the same login goes on to its next model; once it runs every one it isn't offered.
        assertEquals(Triple("codex", "o4", false), steps(onCodex + Fallback("codex", model = "o3"), codexModels)[1])
        assertEquals(listOf("claude"), steps(onCodex + Fallback("codex", model = "o3") + Fallback("codex", model = "o4"), codexModels).map { it.first })
        // Its list not loaded yet: offered, but not to be picked (it would repeat a step), never taken for used up.
        assertEquals(Triple("codex", null, true), steps(onCodex, { null })[1])
        // The head on the agent's default: its own login comes again on the first listed model it doesn't run.
        val onDefault = Fallback("claude")
        val claudeModels = { l: Login -> if (l.backend == "claude") listed(listOf("sonnet", "opus")) else null }
        assertEquals(Triple("claude", "sonnet", false), steps(listOf(onDefault), claudeModels, onDefault)[0])
        // A row moved to a login keeps its model there unless another step runs it.
        val keep = Fallback("codex", model = "o3", modelOptions = mapOf("effort" to "high"), loginProfile = "p")
        assertEquals(Landing.Step(keep.copy(loginProfile = null)), landing(Login("codex"), onCodex, listed(listOf("o3")), keep))
        assertEquals(Landing.Used, landing(Login("codex"), onCodex + Fallback("codex", model = "o3"), listed(listOf("o3"))))
    }
}
