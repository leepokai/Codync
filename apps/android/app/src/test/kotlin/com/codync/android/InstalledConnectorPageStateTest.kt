package com.codync.android

import com.codync.android.core.Computer
import com.codync.android.core.ConnectorDetails
import com.codync.android.core.ConnectorHealth
import com.codync.android.core.InstalledConnector
import com.codync.android.core.WireJson
import kotlinx.serialization.decodeFromString
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class InstalledConnectorPageStateTest {
    private val refused = ConnectorHealth("rejected", 401, "401 Unauthorized", 1_700_000_000)
    private fun installed(auth: String? = "none", keys: List<String> = emptyList(), needsReconnect: Boolean = false,
        health: ConnectorHealth? = null, canSignIn: Boolean = false) =
        InstalledConnector("c1", "Example", kind = "remote", url = "https://example.com/mcp", keys = keys, auth = auth,
            canSignIn = canSignIn, needsReconnect = needsReconnect, health = health)
    private fun details(signIn: String = "none", auth: String = "none", needsReconnect: Boolean = false, health: ConnectorHealth? = null,
        error: String? = null, source: String = "remote") =
        ConnectorDetails("c1", "Example", source = source, url = "https://example.com/mcp", signIn = signIn, auth = auth,
            needsReconnect = needsReconnect, health = health, error = error)

    @Test fun `Reconnect signs in again, replaces the keys, or checks again`() {
        assertEquals(Reconnect.SignIn, Reconnect.of(details(signIn = "oauth", auth = "signedOut")))
        assertEquals(Reconnect.SignIn, Reconnect.of(installed(auth = "signedOut")))
        assertEquals(Reconnect.EnterKeys, Reconnect.of(installed(keys = listOf("Authorization"))))
        assertEquals(Reconnect.EnterKeys, Reconnect.of(details(signIn = "key")))
        assertEquals(Reconnect.CheckAgain, Reconnect.of(details()))
        assertEquals("Check again", Reconnect.CheckAgain.title)
        assertEquals("Reconnect", Reconnect.EnterKeys.title)
    }

    @Test fun `a refused key reads Needs reconnecting with the server's words, even while checking`() {
        val c = installed(keys = listOf("Authorization"), needsReconnect = true, health = refused)
        assertEquals(ConnectionHealth.NeedsReconnect("401 Unauthorized"), ConnectionHealth.of(c, null, loading = true))
        val ended = ConnectionHealth.of(installed(auth = "signedOut"), details(signIn = "oauth", auth = "signedOut", needsReconnect = true), false)
        assertEquals("Needs reconnecting" to "The sign-in ended. Reconnect so bots can use it.", ended.lines)
    }

    @Test fun `the card checks, then reads a problem or Connected`() {
        assertEquals(ConnectionHealth.Checking, ConnectionHealth.of(installed(), null, loading = true))
        assertEquals(ConnectionHealth.Problem("spawn failed"), ConnectionHealth.of(installed(), details(error = "spawn failed"), false))
        val failed = details(health = ConnectorHealth("failed", error = "timed out"))
        assertEquals(ConnectionHealth.Problem("timed out"), ConnectionHealth.of(installed(), failed, false))
        assertEquals(ConnectionHealth.Connected, ConnectionHealth.of(installed(), details(), false))
        assertEquals("Connected", ConnectionHealth.Connected.lines.first)
    }

    @Test fun `a failed request reads as a problem, not Connected, after reconnect and the first check`() {
        assertEquals(ConnectionHealth.Problem("timed out"), ConnectionHealth.of(installed(), null, loading = false, requestError = "timed out"))
        // Asking again shows the earlier answer's state, not Checking.
        assertEquals(ConnectionHealth.Connected, ConnectionHealth.of(installed(), details(), loading = true))
        assertEquals(ConnectionHealth.Checking, ConnectionHealth.of(installed(), null, loading = true, requestError = "timed out"))
        // The details' own error and Reconnect come first.
        assertEquals(ConnectionHealth.Problem("spawn failed"), ConnectionHealth.of(installed(), details(error = "spawn failed"), false, "timed out"))
        val refused = installed(keys = listOf("Authorization"), needsReconnect = true, health = refused)
        assertEquals(ConnectionHealth.NeedsReconnect("401 Unauthorized"), ConnectionHealth.of(refused, null, false, "timed out"))
    }

    @Test fun `a sign-in finishes once it's signed in and no longer needs reconnecting`() {
        assertEquals(false, signInFinished(installed(auth = "signedIn", needsReconnect = true, health = refused)))
        assertEquals(true, signInFinished(installed(auth = "signedIn")))
        assertEquals(false, signInFinished(installed(auth = "signedOut")))
        // An older host leaves `needsReconnect` out: signed in is enough.
        val older = WireJson.decodeFromString<InstalledConnector>("""{"id":"c1","name":"Example","kind":"remote","auth":"signedIn"}""")
        assertEquals(true, signInFinished(older))
    }

    @Test fun `the details' answer wins over the installed list once it comes`() {
        // A new key cleared the health: the list loaded before still has it.
        val stale = installed(keys = listOf("Authorization"), needsReconnect = true, health = refused)
        assertEquals(ConnectionHealth.Connected, ConnectionHealth.of(stale.copy(needsReconnect = false), details(signIn = "key"), false))
        assertNull(lastError(stale, details(signIn = "key")))
        assertEquals("401 Unauthorized", lastError(stale, null))
    }

    @Test fun `the last error shows each message once`() {
        assertEquals("boom", lastError(installed(), details(health = ConnectorHealth("failed", error = "boom"), error = "boom")))
        assertEquals("refused\nboom", lastError(installed(), details(health = ConnectorHealth("rejected", error = "refused"), error = "boom")))
        assertNull(lastError(installed(), details()))
    }

    @Test fun `a library row offers Reconnect in place of Sign in`() {
        val signedOut = installed(auth = "signedOut", needsReconnect = true)
        assertEquals(RowAction.Reconnect, rowAction(signedOut))
        assertEquals("Reconnect so bots can use it", installedSubtitle(signedOut))
        assertEquals(RowAction.SignIn, rowAction(installed(auth = "signedOut")))
        assertEquals(RowAction.SignIn, rowAction(installed(canSignIn = true)))
        assertEquals(RowAction.None, rowAction(installed()))
        assertEquals("https://example.com/mcp", installedSubtitle(installed()))
    }

    @Test fun `the setup card says where it came from, where it runs and how it signs in`() {
        val registry = details(signIn = "oauth", auth = "signedIn", source = "registry").copy(registryName = "com.notion/mcp")
        assertEquals(listOf(SetupLine("Installed from", "MCP Registry", "com.notion/mcp"), SetupLine("Address", "https://example.com/mcp"),
            SetupLine("Sign-in", "OAuth sign-in", "Signed in")), setupLines(registry))
        val local = details(signIn = "key", source = "local").copy(url = null, command = "npx", keys = listOf("API_KEY", "REGION"))
        assertEquals(listOf(SetupLine("Installed from", "Command on this computer"), SetupLine("Command", "npx"),
            SetupLine("Sign-in", "Saved keys", "API_KEY, REGION")), setupLines(local))
        val composio = details(source = "composio").copy(url = null)
        assertEquals(listOf(SetupLine("Installed from", "Through Composio"), SetupLine("Sign-in", "No sign-in")), setupLines(composio))
        assertEquals("Custom URL", setupLines(details()).first().value)
    }

    @Test fun `before the details answer, the page reads the installed list`() {
        val page = provisionalDetails(installed(keys = listOf("Authorization"), needsReconnect = true, health = refused))
        assertEquals("remote", page.source)
        assertEquals("key", page.signIn)
        assertEquals(refused, page.health)
        assertEquals("registry", provisionalDetails(installed().copy(registryName = "io.example/x")).source)
        assertEquals("composio", provisionalDetails(installed().copy(kind = "composio")).source)
    }

    @Test fun `an older host's rows open no page and keep Sign in`() {
        fun on(version: String) = AppState(Computer("fixture", "Studio", "fixture"),
            hello = WireJson.parseToJsonElement("""{"version":"$version"}""").jsonObject)
        assertEquals(false, on("2.61.3").opensConnectorPage)
        assertEquals(true, on("2.62.0").opensConnectorPage)
        assertEquals(false, AppState(Computer("fixture", "Studio", "fixture")).opensConnectorPage)
        assertEquals(RowAction.SignIn, rowAction(installed(auth = "signedOut")))
    }
}
