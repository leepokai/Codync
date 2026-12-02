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
}
