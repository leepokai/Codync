package com.codync.android.core

import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.*
import org.junit.Test

class CacheSettingTest {
    private fun bot(fields: String): Bot = WireJson.decodeFromString("""{"id": "b", "name": "B" $fields}""")

    @Test fun `a bot reads its cache switches and where they come from, present, null or absent`() {
        val read = bot(""", "idleCompaction": false, "idleCompactionFrom": "agent", "cacheWarming": true, "cacheWarmingFrom": null""")
        assertEquals(false, read.idleCompaction)
        assertEquals("agent", read.idleCompactionFrom)
        assertEquals(true, read.cacheWarming)
        assertNull(read.cacheWarmingFrom)
        val unknown = bot(""", "idleCompaction": null, "cacheWarming": null, "cacheWarmingFrom": "agent"""")
        assertNull(unknown.idleCompaction)
        assertNull(unknown.cacheWarming)
        assertEquals("agent", unknown.cacheWarmingFrom)
        val older = bot("")
        assertEquals(listOf(null, null, null, null), listOf(older.idleCompaction, older.idleCompactionFrom, older.cacheWarming, older.cacheWarmingFrom))
    }

    @Test fun `the menu shows the user's switches to change and the agent's read only`() {
        val mine = bot(""", "idleCompaction": true, "cacheWarming": false""")
        assertEquals(listOf(CacheSwitch(CacheSetting.IdleCompaction, on = true, fromAgent = false), CacheSwitch(CacheSetting.Warming, on = false, fromAgent = false)),
            BotDraft.from(mine).cacheSwitches(mine))
        val agents = bot(""", "idleCompaction": false, "idleCompactionFrom": "agent", "cacheWarming": true, "cacheWarmingFrom": "agent"""")
        val shown = BotDraft.from(agents).cacheSwitches(agents)
        assertEquals(listOf(false, true), shown.map { it.on })
        assertTrue(shown.all { it.fromAgent && it.detail == "From your agent's settings" })
        assertEquals(CacheSetting.Warming.explanation, BotDraft.from(mine).cacheSwitches(mine).last().detail)
    }

    @Test fun `an unknown agent value shows the cache row unchecked and read only, alone`() {
        val unknown = bot(""", "cacheWarming": null, "cacheWarmingFrom": "agent"""")
        assertEquals(listOf(CacheSwitch(CacheSetting.Warming, on = false, fromAgent = true)), BotDraft.from(unknown).cacheSwitches(unknown))
        assertEquals(emptyList<CacheSwitch>(), BotDraft.from(bot("")).cacheSwitches(bot("")))
    }

    @Test fun `a draft sends a switch the user picks, and never one the agent decides or the bot lacks`() {
        val mine = bot(""", "idleCompaction": true, "cacheWarming": false""")
        val body = BotDraft.from(mine).withCacheSetting(CacheSetting.Warming, true).withCacheSetting(CacheSetting.IdleCompaction, false).body(mine)
        assertEquals(JsonPrimitive(false), body["idleCompaction"])
        assertEquals(JsonPrimitive(true), body["cacheWarming"])
        val agents = bot(""", "idleCompaction": true, "idleCompactionFrom": "agent", "cacheWarming": false, "cacheWarmingFrom": "agent"""")
        val sent = BotDraft.from(agents).body(agents)
        assertFalse("idleCompaction" in sent)
        assertFalse("cacheWarming" in sent)
        val none = BotDraft.from(bot("")).body(null)
        assertFalse("idleCompaction" in none || "cacheWarming" in none)
    }
}
