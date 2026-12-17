package com.codync.android

import com.codync.android.core.*
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.coroutines.flow.update

// The computer's installs as Extensions shows them (iOS `BotStore+Setups`): beside each agent, and as a notice once one
// ends or asks something.

/** The stream's hello says where they stand (a run that ended while this app was away is no news); `agentSetups` events change it. */
internal fun AppStore.receiveSetups(events: List<MirrorEvent>) {
    for (event in events) when (event) {
        // A run that ended while away is no news; a notice whose run moved on meanwhile goes.
        is MirrorEvent.Hello -> mutableState.update { current ->
            val next = event.agentSetups.orEmpty()
            current.copy(agentSetups = next, runsSetups = event.agentSetups != null,
                setupNotices = current.setupNotices.filter { n -> next.any { it.term == n.term && it.state == n.state } })
        }
        is MirrorEvent.AgentSetups -> applyAgentSetups(event.setups)
        is MirrorEvent.Backends -> mutableState.update { current ->
            // An agent was enabled, disabled or uninstalled on another device: the pickers here follow at once.
            current.copy(hello = JsonObject(current.hello.orEmpty() + ("backends" to WireJson.encodeToJsonElement(event.backends))))
        }
        else -> {}
    }
}

private fun AppStore.applyAgentSetups(next: List<AgentSetup>) {
    var ended = false
    mutableState.update { current ->
        val noticed = next.noticed(current.agentSetups)
        val kept = current.setupNotices.filter { n -> next.any { it.term == n.term && it.state == n.state } && noticed.none { it.term == n.term } }
        ended = noticed.any { it.state == AgentSetup.State.Done || it.state == AgentSetup.State.Failed }
        current.copy(setupNotices = kept + noticed, agentSetups = next)
    }
    // An install that ended changed what is on the computer.
    if (ended) refreshBackends()
}

/** The user saw how install [term] went (opened it, or put the notice away). */
internal fun AppStore.dismissSetupNotice(term: String) =
    mutableState.update { state -> state.copy(setupNotices = state.setupNotices.filterNot { it.term == term }) }

