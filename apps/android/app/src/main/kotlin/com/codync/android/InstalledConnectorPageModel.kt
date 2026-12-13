package com.codync.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.codync.android.core.ConnectorDetails
import com.codync.android.core.InstalledConnector
import java.io.IOException
import kotlinx.coroutines.CancellationException

/**
 * An installed connector's page's host work (iOS `InstalledConnectorPage`, desktop `InstalledConnectorPage`): asking for
 * `connectorDetails`, Reconnect, a new key, and Remove. The page renders this state and launches these intents.
 */
internal class InstalledConnectorPageModel(private val connector: InstalledConnector, private val store: AppStore) {
    /** `connectorDetails`' answer, null until it comes. */
    var details by mutableStateOf<ConnectorDetails?>(null); private set
    var loading by mutableStateOf(true); private set
    /** A sign-in from Reconnect is under way. */
    var busy by mutableStateOf(false); private set
    /** Why `connectorDetails` failed: the Connection card reads it as a problem. */
    var requestError by mutableStateOf<String?>(null); private set
    /** Why Reconnect or Remove failed, under the Connection card. */
    var actionError by mutableStateOf<String?>(null); private set
    /** Reconnect on a connector with saved keys opens the key editor. */
    var editingKeys by mutableStateOf(false)
    private var request = 0

    /** The installed list's copy, so a sign-in or new keys show at once. */
    private val installed: InstalledConnector
        get() = store.state.value.plugins?.connectors?.firstOrNull { it.id == connector.id } ?: connector

    /** Asks the computer for the page; this starts the connector to list its tools. */
    suspend fun load() {
        val asked = ++request
        loading = true
        try {
            val loaded = store.connectorDetails(connector.id)
            if (asked != request) return
            details = loaded; requestError = null
            // Its check may have just recorded a refused key: the library's row follows.
            if (loaded.needsReconnect != installed.needsReconnect) store.refreshPlugins()
        }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { if (asked == request) requestError = failure.message ?: "That didn't go through." }
        finally { if (asked == request) loading = false }
    }

    /** Signs in again, opens the key editor, or checks again, by what the connector needs. */
    suspend fun reconnect() {
        when (Reconnect.of(details ?: provisionalDetails(installed))) {
            Reconnect.SignIn -> attempt {
                busy = true
                try { if (!store.signInConnector(connector.id)) throw IOException("Sign-in to ${installed.name} wasn't confirmed.") }
                finally { busy = false }
                reload()
            }
            Reconnect.EnterKeys -> editingKeys = true
            Reconnect.CheckAgain -> { actionError = null; reload() }
        }
    }

    /** The key editor saved new keys: the listing and the page follow. */
    suspend fun keySaved() { actionError = null; reload() }

    /** Removes it from the computer; true once removed, so the page closes. */
    suspend fun remove(): Boolean {
        var removed = false
        attempt { store.removePlugin("removeConnector", connector.id); removed = true }
        return removed
    }

    /** `loading` first: a second Check again tap while the plugin refresh is out is already held. */
    private suspend fun reload() { loading = true; store.refreshPlugins(); load() }

    private suspend fun attempt(work: suspend () -> Unit) {
        actionError = null
        try { work() }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { actionError = failure.message ?: "That didn't go through." }
    }
}
