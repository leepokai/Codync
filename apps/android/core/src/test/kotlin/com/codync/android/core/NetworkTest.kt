package com.codync.android.core

import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test

class NetworkTest {
    private val view = WireJson.parseToJsonElement("""
        {"joined": true, "assistants": false, "assistantsAvailable": true, "networks": [
          {"id": "network", "name": "home", "computer": "desk", "role": "owner", "canInvite": true, "canRecover": false,
           "connector": "public",
           "computers": [
             {"name": "desk", "role": "owner", "me": true, "online": true,
              "agents": [{"id": "reviewer", "name": "Reviewer"}], "canRemove": false, "canPromote": false},
             {"name": "laptop", "role": "admin", "me": false, "online": false, "agents": [{"id": "lead", "name": "Lead"}],
              "canRemove": true, "canPromote": false, "later": 1}],
           "rules": [{"fromComputer": "laptop", "fromAgent": "lead", "toAgent": "reviewer", "access": "allow"},
                     {"fromComputer": "laptop", "fromAgent": "*", "toAgent": "*", "access": "deny"},
                     {"fromComputer": "*", "fromAgent": "*", "toAgent": "coder", "access": "deny"}]},
          {"id": "network-1a2b", "name": "work", "computer": "desk", "role": "member", "computers": [], "rules": []}]}
    """)

    @Test fun `a network view reads every network, its computers, their roles and what they offer`() {
        val read = NetworkView.decode(view)
        assertTrue(read.joined && read.shown && !read.assistants)
        assertEquals(listOf("home", "work"), read.networks.map { it.name })
        val home = read.networks[0]
        assertEquals(listOf("desk", "laptop"), home.computers.map { it.name })
        assertEquals(listOf("Owner", "Admin"), home.computers.map { it.roleTitle })
        assertEquals(listOf("This computer", "Away"), home.computers.map { it.presence })
        assertEquals(listOf(NetworkAgent("reviewer", "Reviewer")), home.computers[0].agents)
    }

    @Test fun `rules read with the bots' names where the network knows them`() {
        val home = NetworkView.decode(view).networks[0]
        val read = home.rules.map { home.describe(it) { template -> template } }
        assertEquals(listOf(
            "Allow: Lead on laptop → Reviewer",
            "Deny: any bot on laptop → any bot here",
            "Deny: any bot on any computer → coder",
        ), read)
        // Each template is translated before the names go in.
        val phrases = mapOf("Deny: {from} → {to}" to "拒絕：{from} → {to}", "any bot on {computer}" to "{computer} 上的任何 Bot",
            "any bot here" to "這裡的任何 Bot")
        assertEquals("拒絕：laptop 上的任何 Bot → 這裡的任何 Bot", home.describe(home.rules[1]) { phrases[it] ?: it })
        // A rule from the command line for one bot on any computer never reads wider than it is.
        assertEquals("Deny: lead on any computer → any bot here", home.describe(NetworkRule("*", "lead", "*", "deny")) { it })
        // Nor does an access this app doesn't know.
        assertEquals("Deny: any bot on any computer → any bot here", home.describe(NetworkRule(access = "later")) { it })
        // The ceilings read as what they are.
        assertEquals("Ask: any bot on any computer → any bot here", home.describe(NetworkRule(access = "ask")) { it })
        assertEquals("Auto: any bot on any computer → any bot here", home.describe(NetworkRule(access = "auto")) { it })
    }

    @Test fun `a rule says which of its parts names nobody now`() {
        fun note(missing: String?) = WireJson.decodeFromJsonElement<NetworkRule>(buildJsonObject {
            put("fromComputer", "laptop"); put("fromAgent", "lead"); put("toAgent", "writer"); put("access", "deny")
            missing?.let { put("missing", it) }
        }).note { it }
        assertEquals("No effect: laptop isn't in this network.", note("fromComputer"))
        assertEquals("No effect: no bot here is called writer.", note("toAgent"))
        assertEquals("laptop offers no bot called lead.", note("fromAgent"))
        assertNull(note(null))
        assertNull("a part this app doesn't know says nothing", note("later"))
    }

    @Test fun `the rules footer says what a computer no rule matches gets`() {
        val auto = WireJson.decodeFromJsonElement<NetworkInfo>(WireJson.parseToJsonElement("""{"id": "n", "name": "home", "defaultAccess": "auto"}"""))
        assertTrue(auto.copy(defaultAccess = "ask").rulesFooter(listed = false) { it }.contains("gets Ask for every request"))
        assertTrue(auto.rulesFooter(listed = false) { it }.contains("gets Auto"))
        // A host before the default sends none, and lets such a computer in.
        assertTrue(NetworkView.decode(view).networks[0].rulesFooter(listed = false) { it }.contains("every computer in the network may message"))
    }

    @Test fun `a computer in no network shows only when cloud assistants can reach it and are on`() {
        fun alone(on: Boolean, available: Boolean) =
            NetworkView.decode(buildJsonObject { put("joined", false); put("assistants", on); put("assistantsAvailable", available) })
        assertFalse(alone(on = false, available = true).shown)
        assertFalse("not in an account", alone(on = true, available = false).shown)
        assertTrue(alone(on = true, available = true).shown)
    }

    @Test fun `the stream's hello carries the network, and hosts before it none`() {
        fun hello(network: JsonElement?) = MirrorEvent.decode(buildJsonObject {
            put("type", "hello"); put("hostId", "h"); put("rev", 1); network?.let { put("network", it) }
        }) as MirrorEvent.Hello
        assertEquals("desk", hello(view).network?.networks?.first()?.computer)
        assertNull(hello(null).network)
    }

    @Test fun `the network event is live state, and one this app can't read is passed over`() {
        val event = MirrorEvent.decode(buildJsonObject { put("type", "network"); put("network", view) })
        assertEquals("laptop", (event as MirrorEvent.Network).view.networks[0].computers[1].name)
        val broken = buildJsonObject { put("type", "network"); putJsonObject("network") { put("networks", "many") } }
        assertEquals(MirrorEvent.Ignored, MirrorEvent.decode(broken))
        assertEquals(MirrorEvent.Ignored, MirrorEvent.decode(buildJsonObject { put("type", "network") }))
    }

    @Test fun `the per-bot switches go out only when the host has them`() {
        val old = WireJson.decodeFromJsonElement<Bot>(buildJsonObject { put("id", "a"); put("name", "Old") })
        val new = WireJson.decodeFromJsonElement<Bot>(buildJsonObject {
            put("id", "b"); put("name", "New"); put("offeredToNetwork", true); put("reachableByAssistants", false)
        })
        assertFalse("offeredToNetwork" in BotDraft.from(old).body(null))
        val body = BotDraft.from(new).copy(offeredToNetwork = false).body(null)
        assertEquals(JsonPrimitive(false), body["offeredToNetwork"])
        assertEquals(JsonPrimitive(false), body["reachableByAssistants"])
        assertFalse("not part of a template", "offeredToNetwork" in BotDraft.from(new).template())
    }

    @Test fun `sessions read what the host says`() {
        val read = NetworkView.decode(WireJson.parseToJsonElement("""
            {"joined": false, "sessions": [
              {"address": "billing-claude", "title": "Fix refunds", "kind": "claude-code", "registry": "claude-acp",
               "tier": "pull", "state": "working", "runs": true, "older": false, "seen": 1},
              {"address": "infra-codex", "kind": "someday", "tier": "later", "seen": 0, "older": true, "later": 1}]}
        """))
        assertTrue("sessions alone are worth showing", read.shown)
        assertEquals(listOf(false, true), read.sessions.map { it.older })
        assertTrue(read.sessions.first().runs)
        assertEquals("Working", read.sessions.first().stateTitle)
        assertNull(read.sessions.last().stateTitle)
        assertNull("a tier this app doesn't know shows nothing", read.sessions.last().tierTitle)
    }

    @Test fun `access rules read leniently, by group, in the host's order`() {
        val read = NetworkView.decode(WireJson.parseToJsonElement("""
            {"joined": false, "accessRules": [
              {"kind": "cloud", "levels": ["deny", "read", "ask", "auto", "allow"], "rows": [
                {"from": "cloud:zUoJne5k", "to": "reviewer", "access": "read", "levels": ["deny", "read", "ask", "auto", "allow"],
                 "label": "chatgpt@cloud", "toLabel": "Reviewer"},
                {"from": "cloud:*", "to": "*", "access": "later", "levels": [], "label": null, "toLabel": null},
                {"from": 5, "to": "*"},
                "not a row"]},
              {"kind": "someday", "rows": [{"from": "x", "to": "*", "access": "allow"}]},
              {"kind": "session", "rows": [{"from": "session:*", "to": "*", "access": "auto"},
                {"from": "session:billing-claude", "to": "infra-codex", "access": "deny"}]},
              {"kind": "app", "rows": [{"from": "app:a1", "to": "*", "access": "allow", "label": "Laptop agent"},
                {"from": "app:b2", "to": "*", "access": "ask"}]},
              {"rows": []},
              {"kind": "computer", "network": "network", "name": "home", "levels": ["deny", "ask", "auto", "allow"], "defaultAccess": "auto",
               "rows": [{"from": "lead@laptop", "to": "*", "access": "ask", "network": "network"}]}]}
        """))
        assertEquals(listOf("cloud", "session", "app", "computer"), read.accessRules.map { it.kind })
        val lines = read.accessRules.map { group -> group.rows.map { "${it.describe { word -> word }}: ${it.levelName}" } }
        assertEquals(listOf(
            listOf("chatgpt@cloud → Reviewer: Read only", "Any assistant → any bot: Deny"),
            listOf("Any session → any bot: Auto", "billing-claude → infra-codex: Deny"),
            listOf("Laptop agent → any bot: Allow", "b2 → any bot: Ask for every request"),
            listOf("lead@laptop → any bot: Ask for every request"),
        ), lines)
        assertEquals("the cloud, session and app rows in one card", 6, read.accessRules.listedRows().size)
        assertTrue("the user's rules alone are worth showing", read.shown)
        fun shown(json: String) = NetworkView.decode(WireJson.parseToJsonElement(json)).shown
        val defaults = """{"kind": "cloud", "rows": [{"from": "cloud:*", "to": "*", "access": "deny", "default": true}]},
            {"kind": "session", "rows": [{"from": "session:*", "to": "*", "access": "auto", "default": true}]}"""
        assertFalse("the catch-alls at their defaults alone aren't", shown("""{"joined": false, "accessRules": [$defaults]}"""))
        val denied = """{"kind": "cloud", "rows": [{"from": "cloud:*", "to": "b1", "access": "deny"}]}"""
        assertTrue("a bot's deny row alone is", shown("""{"joined": false, "accessRules": [$denied]}"""))
        val app = """{"kind": "app", "rows": [{"from": "app:a1", "to": "*", "access": "auto"}]}"""
        assertTrue("a token app alone is", shown("""{"joined": false, "accessRules": [$app]}"""))
        // Each word is translated; names stay as they are.
        assertEquals("任何助理 → Reviewer", read.accessRules[0].rows[1].copy(toLabel = "Reviewer", to = "r").describe { mapOf("Any assistant" to "任何助理")[it] ?: it })
        // Hosts before the table send none, or something this app can't read: nothing new to show, and the view still reads.
        assertEquals(emptyList<AccessGroup>(), NetworkView.decode(WireJson.parseToJsonElement("""{"joined": true}""")).accessRules)
        val odd = NetworkView.decode(WireJson.parseToJsonElement("""{"joined": true, "accessRules": {"kind": "cloud"}}"""))
        assertTrue(odd.joined && odd.accessRules.isEmpty())
        assertTrue(NetworkView.decode(WireJson.parseToJsonElement("""{"joined": true, "accessRules": null}""")).accessRules.isEmpty())
    }

    @Test fun `cloud assistants read what the host says`() {
        val read = NetworkView.decode(WireJson.parseToJsonElement("""
            {"joined": false, "cloudAssistants": [
              {"clientId": "https://chatgpt.com/c.json", "address": "chatgpt", "label": "ChatGPT", "domain": "chatgpt.com", "lastSeenAt": 1, "unread": 3},
              {"clientId": "zUoJne5k", "address": "assistant", "label": "Cloud assistant", "domain": null}]}
        """))
        assertTrue("the account's assistant apps alone are worth showing", read.shown)
        assertEquals(listOf("chatgpt@cloud · chatgpt.com", "assistant@cloud"), read.cloudAssistants.map { it.detail })
        assertEquals("a host before mailboxes sends no count", listOf(3, 0), read.cloudAssistants.map { it.unread })
        assertFalse(NetworkView.decode(WireJson.parseToJsonElement("""{"joined": false, "cloudAssistants": []}""")).shown)
    }

    @Test fun `a rule from one app to another names both and says so`() {
        val rule = AccessRule("app:z", "app:c", "ask", label = "Zed", toLabel = "Cursor", toKind = "app")
        assertEquals("Zed → Cursor", rule.describe { it })
        assertEquals(listOf(true, false), listOf(rule, rule.copy(to = "b1", toKind = null)).map { it.goesToApp })
    }

    @Test fun `the defaults come after the rules and say the level they come with`() {
        val view = """{"joined":true,"accessRules":[{"kind":"cloud","rows":[{"from":"cloud:*","to":"*","access":"auto","defaultLevel":"deny"}]},{"kind":"app","targets":[{"id":"app:z","label":"Zed"},{"id":"app:c","label":"Cursor"}],"rows":[{"from":"app:z","to":"*","access":"ask","label":"Zed"},{"from":"app:c","to":"*","access":"auto","label":"Cursor","inherited":true},{"from":"app:*","to":"app:*","access":"allow","toKind":"app","default":true,"defaultLevel":"allow"},{"from":"app:*","to":"*","access":"auto","default":true,"defaultLevel":"auto"}]},{"kind":"computer","network":"n1","rows":[],"defaultAccess":"ask","defaultLevel":"auto"},{"kind":"local","rows":[],"access":"allow","defaultLevel":"allow","detail":"What it covers."}]}"""
        val groups = NetworkView.decode(WireJson.parseToJsonElement(view)).accessRules
        val rows = groups.listedRows()
        assertEquals("an app that follows the default isn't listed",
            listOf("Zed → any bot", "Any assistant → any bot", "Any app → Any app", "Any app → any bot"), rows.map { r -> r.describe { it } })
        assertEquals(listOf(null, "Default: Deny", "Default", "Default"), rows.map { r -> r.defaultNote { it } })
        assertEquals(listOf("Ask for every request", "Auto", "As the sending app", "Auto"), rows.map { it.levelName })
        assertEquals("Default" to "What it covers.", groups.local()?.let { d -> d.note { it } to d.detail })
        assertEquals("Default: Auto", groups.networkDefault("n1")?.note { it })
        assertEquals(null, groups.networkDefault("n2"))
        // One app alone sends to no other.
        val one = view.replace(""",{"id":"app:c","label":"Cursor"}""", "")
        assertEquals(3, NetworkView.decode(WireJson.parseToJsonElement(one)).accessRules.listedRows().size)
    }
}
