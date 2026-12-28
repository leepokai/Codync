package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentBackend
import com.codync.android.core.LinkState
import com.codync.android.design.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** What a login profile's sheet shows: its sign-in terminal (an account) or its key form (an API key). */
private sealed interface LoginProfileStep {
    val id: String
    data class SignIn(override val id: String) : LoginProfileStep
    data class Keys(override val id: String) : LoginProfileStep
}

/**
 * One agent's login profiles, apart from its setup (iOS `AgentLogins`): the default login with its state, the others
 * with their sign-in and keys, and what every login brings. Extensions' Login profiles section lists one per agent; an
 * agent's sheet opens it as a page. The agent's own setup (install, the default sign-in) stays in its sheet, which
 * [openSetup] opens. [startLogin]: the login its MCP card opens on (a bot's own profile id; "": the default login).
 */
@Composable internal fun AgentLogins(backend: AgentBackend, state: AppState, store: AppStore, openSetup: () -> Unit, startLogin: String = "") {
    val scope = rememberCoroutineScope()
    var step by remember { mutableStateOf<LoginProfileStep?>(null) }
    var checking by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val host = state.hostName
    val status = when {
        checking -> "Checking…"
        backend.signedIn == true -> "Signed in."
        backend.signedIn == false -> "Not signed in yet."
        else -> "Couldn't tell. Skip this if you've already signed in on $host."
    }
    fun check() {
        if (checking) return
        checking = true
        scope.launch {
            try { store.agentAuth(backend.id); store.refreshBackends(); error = null }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { error = failure.message ?: "Couldn't check this agent." }
            finally { checking = false }
        }
    }
    // Back from a sign-in terminal: ask the agent whether it went through, and as whom.
    fun close() {
        val closed = step
        step = null
        if (closed is LoginProfileStep.SignIn) scope.launch {
            try { store.checkLoginProfile(backend.id, closed.id) }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { error = failure.message ?: "Couldn't check this agent." }
        }
    }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        LoginProfiles(backend, host, store, OwnLogin(status, checking, ::check), { step = LoginProfileStep.SignIn(it) },
            { step = LoginProfileStep.Keys(it.id) }, null, {}, title = backend.name, footer = null) {
            // The default login signs in where the agent is set up.
            if (backend.signedIn != true && !checking) row { OptionRow("Sign in", "Opens the agent’s setup.", "person.crop.circle", action = openSetup) }
            error?.let { row { ErrorRow(it) } }
        }
        // Read from the user's home: an account login profile's folder shares that setup, and an API key one runs on
        // the home itself, so every login brings the same.
        AgentBrings(backend.id, store, state.connection is LinkState.Ready, title = "Brought in by default", login = backend, startLogin = startLogin)
    }
    CodyncSheet(step, { close() }) { shown ->
        when (shown) {
            is LoginProfileStep.SignIn -> SetupTerminal(backend, null, state, store, shown.id, ::close)
            // A just added one isn't in the list this card drew yet: the live list has it.
            is LoginProfileStep.Keys -> agentBackends(state).firstOrNull { it.id == backend.id }?.loginProfiles?.firstOrNull { it.id == shown.id }
                ?.let { LoginProfileKeysForm(backend, it, state, store, ::close) }
        }
    }
}
