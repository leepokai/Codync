package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.InstallOption
import com.codync.android.core.InstalledConnector
import com.codync.android.core.MarketConnector
import com.codync.android.core.fill
import com.codync.android.design.*
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/** What the sheet is waiting for. */
private enum class Busy { Connect, SignIn, Disconnect }

/** A failed step of Connect, so the outcome event can say which. */
private class StepFailed(val step: ConnectFailure, cause: Exception) : Exception(cause.message, cause)

private suspend fun <T> step(name: ConnectFailure, run: suspend () -> T): T =
    try { run() }
    catch (cancelled: CancellationException) { throw cancelled }
    catch (failure: Exception) { throw StepFailed(name, failure) }

/**
 * Signs [id] in, the browser finishing it: true signed in, false not confirmed; null when the code's Cancel ended it (the
 * sheet stays as it was). The store finishes a chat's [requestId] itself once the sign-in comes back.
 */
private suspend fun AppStore.signInOrCancel(id: String, requestId: String?): Boolean? =
    try { signInConnector(id, requestId) }
    catch (cancelled: CancellationException) {
        // The sheet closing cancels this coroutine too: only a Cancel while it runs on is the user's.
        if (currentCoroutineContext().isActive) null else throw cancelled
    }

/**
 * A catalog connector's page (desktop `ConnectorDetailSheet`, iOS `ConnectorDetailSheet`): its logo, name and what it
 * does, the connection's state, and one button at the bottom. Opening it does nothing: Connect installs it (after showing
 * where it runs and its keys, when there is a choice or something to fill in), then signs in where the service wants
 * that; Disconnect removes it. [requestId]: the chat's connection request it answers.
 */
@Composable internal fun ConnectorDetailSheet(item: MarketConnector, state: AppState, store: AppStore, from: ConnectorFrom,
    requestId: String? = null, done: () -> Unit = {}) {
    val dismiss = LocalDismissModal.current
    val scope = rememberCoroutineScope()
    var optionId by remember(item.name) { mutableStateOf(firstRunnable(item)) }
    var values by remember(item.name) { mutableStateOf(emptyMap<String, String>()) }
    var settingUp by remember(item.name) { mutableStateOf(false) }
    var busy by remember { mutableStateOf<Busy?>(null) }
    var running by remember { mutableStateOf<Job?>(null) }
    var disconnecting by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    // A Connect here failed: a connector it saved keeps its Runs and Setup and isn't called Connected.
    var failed by remember(item.name) { mutableStateOf(false) }
    // This sheet's Connect installed it: after a failure, the next Connect installs again rather than only settling.
    var installedHere by remember(item.name) { mutableStateOf(false) }
    val option = item.options.firstOrNull { it.id == optionId } ?: item.options.firstOrNull()
    val installed = installedFor(item, state.plugins?.connectors.orEmpty())
    val status = ConnectorStatus.of(installed, option, failed)
    val host = state.hostName

    // Once, as it opens.
    LaunchedEffect(Unit) {
        // Opened from a chat before Extensions ever loaded: load the installed list, so the card and the event read what is there.
        if (state.plugins == null) store.refreshPlugins()
        val loaded = store.state.first { "plugins" !in it.busy }
        Analytics.capture(AnalyticsEvent.ConnectorDetailOpened(from, ConnectorStatus.of(installedFor(item, loaded.plugins?.connectors.orEmpty()), option).event))
    }

    fun finish(outcome: ConnectOutcome) = Analytics.capture(AnalyticsEvent.ConnectorConnectFinished(from, outcome))

    /** Signs [c] in when it waits for that, then hands it to the chat's request or checks it starts; false: the sign-in was cancelled. */
    suspend fun settle(c: InstalledConnector): Boolean {
        var signedIn = false
        if (c.connectSignsIn) {
            busy = Busy.SignIn
            val answer = store.signInOrCancel(c.id, requestId) ?: return false
            if (!answer) throw StepFailed(ConnectFailure.SignIn, IOException("Sign-in wasn't confirmed. Connect again to retry."))
            signedIn = true
        }
        busy = Busy.Connect
        when {
            requestId == null -> step(ConnectFailure.Verify) { store.verifyConnector(c.id) }
            // A sign-in has answered the request already.
            !signedIn -> step(ConnectFailure.Verify) { store.finishConnectionRequest(requestId, connectorId = c.id) }
        }
        return true
    }

    fun attempt(work: suspend () -> Boolean) {
        val earlier = running
        running = scope.launch {
            earlier?.cancelAndJoin()
            busy = Busy.Connect; error = null
            try {
                if (work()) {
                    finish(ConnectOutcome.Connected)
                    failed = false
                    settingUp = false
                    done()
                    // A chat's request is answered: back to the chat. From Extensions the page stays, now Connected.
                    if (requestId != null) dismiss()
                } else finish(ConnectOutcome.Cancelled)
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) {
                finish(ConnectOutcome.Failed((failure as? StepFailed)?.step ?: ConnectFailure.Other))
                failed = true
                error = failure.message ?: "Couldn't add this connector."
            } finally { busy = null }
        }
    }

    fun connect() {
        val action = connectAction(item, installed, option, settingUp, failed && installedHere) ?: return
        Analytics.capture(AnalyticsEvent.ConnectorConnectTapped(from, action.step))
        when (action) {
            ConnectAction.SetUp -> settingUp = true
            is ConnectAction.Settle -> attempt { settle(action.connector) }
            is ConnectAction.Install -> attempt {
                val c = step(ConnectFailure.Install) { store.installConnector(item, action.option, values) }
                installedHere = true
                values = emptyMap()
                settle(c)
            }
        }
    }

    fun disconnect() {
        val c = installed ?: return
        busy = Busy.Disconnect; error = null
        scope.launch {
            try { store.removePlugin("removeConnector", c.id); done() }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { error = failure.message ?: "Couldn't remove this connector." }
            finally { busy = null }
        }
    }

    // Connected outside a chat's request: the one thing left to do is take it away.
    val disconnects = status == ConnectorStatus.Connected && requestId == null
    val (head, detail) = statusLines(status, busy, option, item.title, host)
    val blocked = connectBlocked(status, option, values, settingUp, installed)
    Column(Modifier.fillMaxSize().background(Palette.background)) {
        ModalHeader(title = {})
        CardForm(Modifier.weight(1f)) {
            Hero(item)
            ConnectionSection(head, detail, busy != null, error)
            AnimatedVisibility(settingUp && (installed == null || failed), enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
                exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
                Column(verticalArrangement = Arrangement.spacedBy(Space.s32)) {
                    if (item.options.size > 1) RunsSection(item, optionId, host) { optionId = it; values = emptyMap() }
                    if (option != null && option.inputs.isNotEmpty() && option.missing == null) {
                        SetupSection(option, values, host) { name, value -> values = values + (name to value) }
                    }
                }
            }
        }
        Box(Modifier.fillMaxWidth().padding(start = Space.s20, end = Space.s20, top = Space.s12, bottom = Space.s20), contentAlignment = Alignment.Center) {
            if (disconnects) SecondaryButton("Disconnect", Modifier.widthIn(min = 160.dp), enabled = busy == null) { disconnecting = true }
            // While its sign-in waits for the browser, Connect opens the page again, for whoever came back without finishing.
            else PrimaryButton("Connect", Modifier.widthIn(min = 160.dp), enabled = (busy == null || busy == Busy.SignIn) && !blocked, action = ::connect)
        }
    }
    ConfirmationDialog(fill(tr("Disconnect {name}?"), "name" to item.title), disconnecting, { disconnecting = false },
        message = "Bots lose this connector, and the keys saved for it are deleted.") {
        listOf(DialogAction("Disconnect", destructive = true) { disconnect() })
    }
}

/** The connector's logo, name and what it does, centered over the card. */
@Composable private fun Hero(item: MarketConnector) {
    Column(Modifier.fillMaxWidth().padding(horizontal = Space.s16).padding(top = Space.s4), horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.s8)) {
        ServiceLogo(item.website, item.title, item.name, 72.dp)
        Text(item.title, style = Type.title2.semibold, color = Palette.text, textAlign = TextAlign.Center)
        item.description?.takeIf { it.isNotBlank() }?.let {
            Text(it, Modifier.widthIn(max = 400.dp), style = Type.body, color = Palette.secondary, textAlign = TextAlign.Center,
                maxLines = 4, overflow = TextOverflow.Ellipsis)
        }
        item.website?.takeIf { it.isNotBlank() }?.let { WebLink(it, it, Type.footnote) }
    }
}

/** The connection's state in two lines, a spinner while Connect or Disconnect runs, and what went wrong. */
@Composable private fun ConnectionSection(head: String, detail: String, busy: Boolean, error: String?) {
    CardSection("Connection") {
        row {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                    Text(head, style = Type.body.medium, color = Palette.text)
                    Text(detail, style = Type.callout, color = Palette.secondary)
                }
                if (busy) Spinner()
            }
        }
        error?.let { row { ErrorRow(it) } }
    }
}

/** The keys [option] takes, kept on the computer. */
@Composable private fun SetupSection(option: InstallOption, values: Map<String, String>, host: String, edit: (String, String) -> Unit) {
    CardSection("Setup", fill(tr("Keys are saved on {name} only."), "name" to host)) {
        for (input in option.inputs) row {
            NotedInput(values[input.name].orEmpty(), { edit(input.name, it) },
                if (input.secret) input.name else input.defaultValue ?: input.placeholder ?: input.name,
                input.description?.let { it + if (input.required) "" else tr(" (optional)") }, secret = input.secret)
        }
    }
}

/** Where it runs: hosted by the service, or on the computer with the runtime it needs. */
@Composable private fun RunsSection(item: MarketConnector, selection: String, host: String, select: (String) -> Unit) {
    CardSection("Runs") {
        row {
            val hosted = tr("Hosted by {name}")
            val onComputer = tr("On {name} ({kind})")
            val needs = tr("Needs {runtime}")
            ChoiceList(selection, item.options.map {
                // interface-text-ok: a package registry's name (npm)
                Triple(it.id, if (it.kind == "remote") fill(hosted, "name" to item.title) else fill(onComputer, "name" to host, "kind" to it.kind),
                    it.missing?.let { r -> fill(needs, "runtime" to r) })
            }, select)
        }
    }
}

/** The card's two lines: the connection's state, and what it means or what Connect does next. */
@Composable private fun statusLines(status: ConnectorStatus, busy: Busy?, option: InstallOption?, title: String, host: String): Pair<String, String> {
    val connecting = tr("Connecting…")
    if (busy == Busy.SignIn) return connecting to fill(tr("Finish signing in to {name} in the browser…"), "name" to title)
    val (head, detail) = when (status) {
        ConnectorStatus.Connected -> tr("Connected") to tr("A bot can use it once you turn it on in the bot's settings.")
        ConnectorStatus.NeedsSignIn -> tr("Not signed in") to tr("Sign in so bots can use it")
        is ConnectorStatus.NeedsRuntime -> fill(tr("Needs {runtime}"), "runtime" to status.runtime) to
            fill(tr("Runs with {runtime}, which isn't installed on {name}."), "runtime" to status.runtime, "name" to host)
        ConnectorStatus.NotConnected -> tr("Not connected") to setupNote(option, title, host)
    }
    return (if (busy == Busy.Connect) connecting else head) to detail
}

/** What Connect asks for: keys (kept on the computer), a sign-in on the service's page, or nothing. */
@Composable private fun setupNote(option: InstallOption?, title: String, host: String): String = when {
    option != null && option.inputs.isNotEmpty() -> fill(tr("Keys are saved on {name} only."), "name" to host)
    option?.kind == "remote" -> fill(tr("No keys needed here. If {name} wants you to sign in, its sign-in page opens next."), "name" to title)
    else -> tr("No setup needed.")
}
