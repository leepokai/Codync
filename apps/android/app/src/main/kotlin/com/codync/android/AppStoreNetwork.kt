package com.codync.android

import com.codync.android.core.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.serialization.json.jsonObject

// The computer's network as this phone sees it: read-only, from the stream's hello, kept current by its event.

/**
 * Reads `networkView` again (the sheet opening): the host asks the other computers when what it heard is stale, and
 * the `network` event brings what they answer. A failed read keeps what is shown.
 */
internal fun AppStore.refreshNetwork() {
    val active = channel?.takeIf { it.state.value is LinkState.Ready } ?: return
    contextScope.launch {
        val view = try { NetworkView.decode(active.call("networkView")) }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (error: Exception) { android.util.Log.i("Codync", "Network view failed: ${error.message}"); return@launch }
        mutableState.update { it.copy(network = view) }
    }
}

/** Gives one of the account's cloud assistants the address [name] makes, on every computer; the view is read again. */
internal fun AppStore.renameAssistant(clientId: String, name: String) = action("assistant:$clientId") {
    hostQuery("renameAssistant", body("clientId" to clientId, "name" to name))
    receiveNetworkView()
}

/** Takes one of the account's cloud assistants off the account; its address is never used again. */
internal fun AppStore.forgetAssistant(clientId: String) = action("assistant:$clientId") {
    hostQuery("forgetAssistant", body("clientId" to clientId))
    receiveNetworkView()
}

/** The computer's limit on a session's wakes by push, shown at once and set on the host (`setSessionWakes`); put back if it refuses. */
internal fun AppStore.setSessionWakes(limit: Limit) {
    val before = state.value.network?.sessionWakes
    mutableState.update { it.copy(network = it.network?.copy(sessionWakes = limit)) }
    action("sessionWakes") {
        try { hostQuery("setSessionWakes", WireJson.encodeToJsonElement(limit).jsonObject) }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (error: Exception) {
            mutableState.update { it.copy(network = it.network?.copy(sessionWakes = before)) }
            throw error
        }
    }
}

private suspend fun AppStore.receiveNetworkView() {
    val view = NetworkView.decode(hostQuery("networkView", body()))
    mutableState.update { it.copy(network = view) }
}

/** The stream's hello carries the view (null from hosts before it); `network` events change it. */
internal fun AppStore.receiveNetwork(events: List<MirrorEvent>) {
    when (val last = events.lastOrNull { it is MirrorEvent.Hello || it is MirrorEvent.Network }) {
        is MirrorEvent.Hello -> mutableState.update { it.copy(network = last.network) }
        is MirrorEvent.Network -> mutableState.update { it.copy(network = last.view) }
        else -> {}
    }
}
