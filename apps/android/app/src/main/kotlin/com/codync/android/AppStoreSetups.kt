package com.codync.android

import com.codync.android.core.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

// The computer's installs as Extensions shows them (iOS `BotStore+Setups`): beside each agent, and as a notice once one
// ends or asks something.

/** The stream's hello says where they stand (a run that ended while this app was away is no news); `agentSetups` events change it. */
internal fun AppStore.receiveSetups(events: List<MirrorEvent>) {
    for (event in events) when (event) {
        is MirrorEvent.Hello -> mutableState.update { it.copy(agentSetups = event.agentSetups.orEmpty(), runsSetups = event.agentSetups != null) }
        is MirrorEvent.AgentSetups -> applyAgentSetups(event.setups)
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

/** Ends install [term] on the computer: the only way one stops, since closing its sheet leaves it running. */
internal fun AppStore.stopSetup(term: String) {
    contextScope.launch {
        try { hostQuery("termClose", body("term" to term), 10_000) }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Exception) { }
    }
}
