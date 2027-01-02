package com.codync.android

import com.codync.android.core.InstallOption
import com.codync.android.core.InstalledConnector
import com.codync.android.core.MarketConnector
import com.codync.android.core.MarketInput
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

// Mirrors the desktop's connector-detail.test.ts.
class ConnectorDetailStateTest {
    private fun option(id: String, missing: String? = null, inputs: List<MarketInput> = emptyList()) =
        InstallOption(id, "npm", id, inputs, missing)
    private fun item(vararg options: InstallOption) = MarketConnector("io.example/server", "Example", options = options.toList())
    private fun installed(auth: String? = null) = InstalledConnector("c1", "Example", registryName = "io.example/server", kind = "remote", auth = auth)

    @Test fun `the sheet starts on a way to run this computer can run`() {
        assertEquals("npm", firstRunnable(item(option("oci", missing = "docker"), option("npm"))))
        assertEquals("oci", firstRunnable(item(option("oci", missing = "docker"))))
        assertEquals("", firstRunnable(item()))
    }

    @Test fun `the card reads what is installed, never what a check would find`() {
        assertEquals(ConnectorStatus.Connected, ConnectorStatus.of(installed(), option("npm")))
        assertEquals(ConnectorStatus.NeedsSignIn, ConnectorStatus.of(installed("signedOut"), option("npm")))
        assertEquals(ConnectorStatus.NeedsRuntime("docker"), ConnectorStatus.of(null, option("oci", missing = "docker")))
        assertEquals(ConnectorStatus.NotConnected, ConnectorStatus.of(null, option("npm")))
        assertEquals(ConnectorState.NeedsRuntime, ConnectorStatus.NeedsRuntime("docker").event)
    }

    @Test fun `after a failed Connect, a connector it saved is not called Connected`() {
        assertEquals(ConnectorStatus.NotConnected, ConnectorStatus.of(installed(), option("npm"), failed = true))
        assertEquals(ConnectorStatus.NeedsSignIn, ConnectorStatus.of(installed("signedOut"), option("npm"), failed = true))
    }

    @Test fun `Connect shows the setup first only when there is a choice or keys to fill in`() {
        val key = listOf(MarketInput("KEY", secret = true, required = true))
        assertFalse(needsSetup(item(option("npm")), option("npm")))
        assertTrue(needsSetup(item(option("npm"), option("remote")), option("npm")))
        assertTrue(needsSetup(item(option("npm", inputs = key)), option("npm", inputs = key)))
    }

    @Test fun `only the catalog entry it was installed from counts as installed`() {
        assertEquals("c1", installedFor(item(), listOf(installed()))?.id)
        assertNull(installedFor(item(), listOf(installed().copy(registryName = "io.other/server"))))
    }

    @Test fun `a Connect tap sets up, installs, or finishes the saved connector`() {
        val keyed = option("npm", inputs = listOf(MarketInput("KEY", secret = true, required = true)))
        assertEquals(ConnectAction.SetUp, connectAction(item(keyed), null, keyed, settingUp = false, reinstall = false))
        assertEquals(ConnectAction.Install(keyed), connectAction(item(keyed), null, keyed, settingUp = true, reinstall = false))
        assertEquals(ConnectAction.Install(option("npm")), connectAction(item(option("npm")), null, option("npm"), settingUp = false, reinstall = false))
        assertEquals(ConnectAction.Settle(installed()), connectAction(item(keyed), installed(), keyed, settingUp = false, reinstall = false))
        // A failed try that installed it installs again, so typed keys replace the saved ones.
        assertEquals(ConnectAction.Install(keyed), connectAction(item(keyed), installed(), keyed, settingUp = true, reinstall = true))
        // One installed before the sheet opened only settles again after a failed try, whatever way the sheet shows.
        assertEquals(ConnectAction.Settle(installed()), connectAction(item(keyed, option("remote")), installed(), keyed, settingUp = true, reinstall = false))
        assertNull(connectAction(item(), null, null, settingUp = false, reinstall = false))
        assertEquals(ConnectStep.Setup, ConnectAction.SetUp.step)
        assertEquals(ConnectStep.SignIn, ConnectAction.Settle(installed("signedOut")).step)
        assertEquals(ConnectStep.Install, ConnectAction.Settle(installed()).step)
    }

    @Test fun `Connect signs in again once the server refused the sign-in the connector holds`() {
        assertEquals(ConnectStep.SignIn, ConnectAction.Settle(installed("signedIn").copy(needsReconnect = true)).step)
        assertEquals(ConnectStep.Install, ConnectAction.Settle(installed("signedIn")).step)
        // A refused key has no sign-in page.
        assertEquals(ConnectStep.Install, ConnectAction.Settle(installed("none").copy(needsReconnect = true)).step)
    }

    @Test fun `Connect waits for required keys, except to retry a saved connector`() {
        val keyed = option("npm", inputs = listOf(MarketInput("KEY", secret = true, required = true),
            MarketInput("URL", required = true, defaultValue = "x")))
        val none = ConnectorStatus.NotConnected
        assertTrue(connectBlocked(none, keyed, emptyMap(), settingUp = true, installed = null))
        assertFalse(connectBlocked(none, keyed, emptyMap(), settingUp = false, installed = null))
        assertFalse(connectBlocked(none, keyed, emptyMap(), settingUp = true, installed = installed()))
        assertTrue(connectBlocked(none, keyed, mapOf("KEY" to "", "URL" to "y"), settingUp = true, installed = installed()))
        assertTrue(connectBlocked(ConnectorStatus.NeedsRuntime("docker"), keyed, mapOf("KEY" to "k"), settingUp = true, installed = null))
    }
}
