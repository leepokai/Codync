package com.codync.android.core

import org.junit.Assert.*
import org.junit.Test

class MarketTest {
    @Test fun disabledAndUninstalledAgentsStayHiddenDuringSearchUntilRevealed() {
        val agents = listOf(
            AgentBackend("ready", "Ready agent", available = true, installed = true),
            AgentBackend("off", "Disabled agent", available = true, installed = true, enabled = false),
            AgentBackend("catalog", "Catalog agent", available = true, curated = true),
        )
        assertEquals(listOf("ready"), visibleMarketplaceAgents(agents, "", false).map { it.id })
        assertTrue(visibleMarketplaceAgents(agents, "disabled", false).isEmpty())
        assertEquals(listOf("off"), visibleMarketplaceAgents(agents, "disabled", true).map { it.id })
        assertTrue(visibleMarketplaceAgents(agents, "catalog", false).isEmpty())
        assertEquals(listOf("catalog"), visibleMarketplaceAgents(agents, "catalog", true).map { it.id })
    }

    @Test fun catalogPagesDeduplicate() {
        val page = CatalogPage<String>().append((1..25).map(Int::toString)) { it }
        assertEquals(25, page.items.size)
        val next = page.append(listOf("2", "26", "26")) { it }
        assertEquals(26, next.items.size)
    }

    @Test fun connectorInputsRetainHostDefaultsAndUnknownAuthorizationDoesNotClaimSignIn() {
        val input = WireJson.decodeFromString<MarketInput>("""{"name":"REGION","required":true,"default":"provided-by-host","future":true}""")
        val option = InstallOption("local", "npm", "On computer", listOf(input))
        assertTrue(option.complete(emptyMap()))
        assertFalse(option.complete(mapOf("REGION" to "")))
        assertTrue(InstalledConnector("c", "Connector", kind = "remote", auth = "signedOut").needsSignIn)
        assertFalse(InstalledConnector("c", "Connector", kind = "remote", auth = "future").needsSignIn)
    }

    @Test fun tokenConnectorsOfferSignInOnlyWhenTheHostSaysSo() {
        val older = """{"id":"github","name":"GitHub","kind":"remote","keys":["Authorization"],"auth":"none"}"""
        assertFalse(WireJson.decodeFromString<InstalledConnector>(older).canSignIn)
        val newer = """{"id":"github","name":"GitHub","kind":"remote","keys":["Authorization"],"auth":"none","canSignIn":true}"""
        assertTrue(WireJson.decodeFromString<InstalledConnector>(newer).canSignIn)
    }

    @Test fun reconnectAndHealthDecodeWithDefaultsFromOlderHosts() {
        val older = WireJson.decodeFromString<InstalledConnector>("""{"id":"n","name":"Notion","kind":"remote","auth":"none"}""")
        assertFalse(older.needsReconnect)
        assertEquals(null, older.health)
        val refused = WireJson.decodeFromString<InstalledConnector>(
            """{"id":"n","name":"Notion","kind":"remote","keys":["Authorization"],"auth":"none","needsReconnect":true,
               "health":{"state":"rejected","status":401,"error":"401 Unauthorized","at":1700000000}}""")
        assertTrue(refused.needsReconnect)
        assertEquals(ConnectorHealth("rejected", 401, "401 Unauthorized", 1_700_000_000), refused.health)
        assertEquals("key", refused.signIn)
        assertEquals("oauth", InstalledConnector("c", "C", kind = "remote", auth = "signedOut").signIn)
        assertEquals("none", InstalledConnector("c", "C", kind = "remote", auth = "none").signIn)
    }

    @Test fun aConnectorPageDecodesNullsAndAComposioAppsShortPage() {
        val page = WireJson.decodeFromString<ConnectorDetails>(
            """{"id":"composio:slack","name":"Slack","source":"composio","registryName":null,"url":null,"command":null,"signIn":"none",
               "keys":[],"auth":"none","needsReconnect":false,"health":null,"tools":[],"toolCount":null,"error":null}""")
        assertEquals("composio", page.source)
        assertEquals(null, page.canSignIn)
        assertEquals(null, page.toolCount)
        val tools = WireJson.decodeFromString<ConnectorDetails>(
            """{"id":"g","name":"GitHub","description":"Repos","source":"registry","signIn":"oauth","auth":"signedIn","canSignIn":false,
               "needsReconnect":false,"tools":[{"name":"search","description":"Search code"}],"toolCount":1,"error":null}""")
        assertEquals(listOf(ConnectorTool("search", "Search code")), tools.tools)
        assertEquals(1, tools.toolCount)
    }

    @Test fun catalogRowsReadAddedFromTheInstalledLists() {
        val github = "io.github.github/github-mcp-server"
        val skill = WireJson.decodeFromString<MarketSkill>("""{"source":"doc_coauthoring","installedId":"doc-coauthoring","name":"Doc"}""")
        // A host before 2.56.2 sends no id: the lowercased folder.
        assertEquals("pdf", WireJson.decodeFromString<MarketSkill>("""{"source":"PDF","name":"PDF"}""").installedSkillId)
        val listing = PluginListing(listOf(InstalledConnector("github", "GitHub", registryName = github, kind = "local")),
            listOf(InstalledSkill("doc-coauthoring", "Doc", source = "anthropics/skills", path = "")))
        assertTrue(listing.hasConnector(github))
        assertTrue(listing.hasSkill(skill))
        val removed = PluginListing(emptyList(), emptyList())
        assertFalse(removed.hasConnector(github))
        assertFalse(removed.hasSkill(skill))
    }
}
