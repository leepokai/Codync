package com.codync.android

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentAuth
import com.codync.android.core.AgentAuthMethod
import com.codync.android.core.AgentBackend
import com.codync.android.core.AgentSetup
import com.codync.android.core.LinkState
import com.codync.android.core.LoginProfile
import com.codync.android.core.LoginProfileKind
import com.codync.android.core.WireJson
import com.codync.android.core.latest
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.serialization.json.decodeFromJsonElement

/** A step inside the agent's sheet (iOS `SetupRoute`). */
private sealed interface SetupRoute {
    data object Install : SetupRoute
    data object Node : SetupRoute
    /** A sign-in terminal, of [loginProfile] when it's one's. */
    data class Login(val method: AgentAuthMethod? = null, val loginProfile: String? = null) : SetupRoute
    data class Keys(val method: AgentAuthMethod) : SetupRoute
    /** An API key login profile's keys, as it was when its form opened: a just added one isn't in the agent list this sheet drew yet. */
    data class ProfileKeys(val profile: LoginProfile) : SetupRoute
    data object Logins : SetupRoute
}

/** The computer's agents, live: an install or sign-in updates the host's list. */
internal fun agentBackends(state: AppState): List<AgentBackend> =
    state.hello?.get("backends")?.let { runCatching { WireJson.decodeFromJsonElement<List<AgentBackend>>(it) }.getOrNull() }.orEmpty()

/** The ACP registry id an agent's logo is under (`AgentIcon`). */
internal fun agentRegistry(state: AppState, agent: String) = agentBackends(state).firstOrNull { it.id == agent }?.registry ?: agent

/**
 * Getting an agent ready on the computer (iOS `AgentSheet`): install it, add Node.js when it runs
 * on Node and the computer has none, then sign in. `recheck` (a chat's sign-in request) asks the
 * agent again however signed in it looked. `openLoginProfile`: the request is for that login profile, so its
 * sign-in opens (a terminal, or the agent's own browser sign-in) or, for an API key one, its key form, not a check of the
 * computer's own login. `opensInstall`: it opens on its install's progress (a notice in Extensions).
 */
@Composable internal fun AgentSheet(initial: AgentBackend, state: AppState, store: AppStore, recheck: Boolean = false, openLoginProfile: String? = null,
    opensLogins: Boolean = false, opensInstall: Boolean = false, startLogin: String = "") {
    val scope = rememberCoroutineScope()
    val backend = agentBackends(state).firstOrNull { it.id == initial.id } ?: initial
    // One this app hasn't heard of yet (added from another app) opens nothing: its kind isn't known.
    val asked = initial.loginProfiles?.firstOrNull { it.id == openLoginProfile }
    val opensKeys = asked?.kind == LoginProfileKind.ApiKey
    var route by remember {
        mutableStateOf<SetupRoute?>(asked?.let { if (opensKeys) SetupRoute.ProfileKeys(it) else if (initial.signsInBrowser) null else SetupRoute.Login(loginProfile = it.id) }
            ?: SetupRoute.Logins.takeIf { opensLogins && initial.loginProfiles != null }
            ?: (if (initial.needsNode && state.agentSetups.latest("install", initial.id) == null) SetupRoute.Node else SetupRoute.Install)
                .takeIf { opensInstall })
    }
    val installing = state.agentSetups.latest("install", backend.id)
    val addingNode = state.agentSetups.latest("node", backend.id)
    // The login profile whose browser sign-in this sheet was opened for, until that has started.
    var signInNow by remember { mutableStateOf(asked?.id?.takeIf { initial.signsInBrowser && !opensKeys }) }
    var auth by remember { mutableStateOf<AgentAuth?>(null) }
    var checking by remember { mutableStateOf(false) }
    var authenticating by remember { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    /// Who still uses this agent, by name, while the disable warning shows.
    var confirmDisable by remember { mutableStateOf<List<String>?>(null) }
    var confirmUninstall by remember { mutableStateOf(false) }
    var uninstalling by remember { mutableStateOf(false) }
    fun applyEnabled(on: Boolean) {
        scope.launch {
            try { store.setAgentEnabled(backend.id, on); error = null }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { error = failure.message ?: "Couldn't change this agent." }
        }
    }
    // Turning an agent off is allowed while bots use it (they keep running on it), but says who they are first.
    fun toggleEnabled(on: Boolean) {
        if (on) { applyEnabled(true); return }
        scope.launch {
            try {
                val users = store.agentUsage(backend.id)
                if (users.isNotEmpty()) confirmDisable = users else applyEnabled(false)
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { error = failure.message ?: "Couldn't check this agent." }
        }
    }
    fun uninstall() {
        scope.launch {
            uninstalling = true
            try { store.uninstallAgent(backend.id); error = null }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { error = failure.message ?: "Couldn't uninstall this agent." }
            finally { uninstalling = false }
        }
    }
    fun check() {
        if (checking) return
        checking = true
        scope.launch {
            try { auth = store.agentAuth(backend.id); error = null }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { error = failure.message ?: "Couldn't check this agent." }
            finally { checking = false }
        }
    }
    // A known "signed in" needs no agent start; one set up asks the agent (which can't start without its Node.js).
    // Opening never downloads one: that waits for Set up.
    LaunchedEffect(Unit) { if ((recheck || (setUp(backend, auth) && backend.signedIn != true)) && !backend.needsNode) check() }
    fun checkLoginProfile(loginProfile: String) {
        scope.launch {
            try { store.checkLoginProfile(backend.id, loginProfile) }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { error = failure.message ?: "Couldn't check this agent." }
        }
    }
    // Back from a terminal or key form: see what changed, for the login it was about.
    // The login profiles page checks its own.
    val back = {
        val left = route
        route = null
        when (left) {
            is SetupRoute.Login -> if (left.loginProfile != null) checkLoginProfile(left.loginProfile) else check()
            SetupRoute.Logins, is SetupRoute.ProfileKeys -> {}
            // An install still running has changed nothing yet; its end reads the agents again.
            SetupRoute.Install -> if (installing?.isLive != true) check()
            SetupRoute.Node -> if (addingNode?.isLive != true) check()
            null, is SetupRoute.Keys -> check()
        }
    }
    AnimatedContent(route, transitionSpec = {
        val forward = targetState != null
        (slideInHorizontally(Motion.layoutOffset) { if (forward) it else -it } + fadeIn(Motion.fade())) togetherWith
            (slideOutHorizontally(Motion.layoutOffset) { if (forward) -it else it } + fadeOut(Motion.fade()))
    }, label = "Agent setup") { shown ->
        when (shown) {
            null -> Column(Modifier.fillMaxSize().background(Palette.background)) {
                ModalHeader(backend.name)
                Overview(backend, auth, checking, authenticating, error, state, store, installing, addingNode, { route = it }, ::check, asked?.id, signInNow, { signInNow = null },
                    onToggleEnabled = ::toggleEnabled, onUninstall = { confirmUninstall = true }, uninstalling = uninstalling) { method ->
                    authenticating = method.id
                    scope.launch {
                        try { auth = store.agentAuthenticate(backend.id, method.id); error = null }
                        catch (cancelled: CancellationException) { throw cancelled }
                        catch (failure: Exception) { error = failure.message ?: "Sign-in didn't finish." }
                        finally { authenticating = null }
                    }
                }
            }
            // Its save already brought the new agent list: nothing to check on the way back.
            is SetupRoute.ProfileKeys -> LoginProfileKeysForm(backend, shown.profile, state, store) { route = null }
            SetupRoute.Logins -> Column(Modifier.fillMaxSize().background(Palette.background)) {
                BackHandler(onBack = back)
                ScreenHeader({ BackButton(back) }, { Text(tr("Login profiles"), style = Type.body.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis) })
                CardForm(Modifier.weight(1f)) { AgentLogins(backend, state, store, back, startLogin = startLogin) }
            }
            is SetupRoute.Keys -> AgentKeysForm(backend, shown.method, auth?.savedEnv.orEmpty(), state, store, back) { auth = it }
            SetupRoute.Install -> InstallSheet(backend, "install", state, store, back)
            SetupRoute.Node -> InstallSheet(null, "node", state, store, back)
            is SetupRoute.Login -> SetupTerminal(backend, shown.method, state, store, shown.loginProfile, back)
        }
    }
    CodyncDialog(tr("Disable {name}?").replace("{name}", backend.name), confirmDisable != null, { confirmDisable = null },
        message = confirmDisable?.let { tr("{name} is still used by {users}. Bots already set to it keep running it.")
            .replace("{name}", backend.name).replace("{users}", it.joinToString(", ")) }) {
        listOf(DialogAction(tr("Disable")) { confirmDisable = null; applyEnabled(false) })
    }
    CodyncDialog(tr("Uninstall {name}?").replace("{name}", backend.name), confirmUninstall, { confirmUninstall = false },
        message = tr("This removes what Codync installed for {name} on {host}. Its sign-ins stay on this computer.")
            .replace("{name}", backend.name).replace("{host}", state.hostName)) {
        listOf(DialogAction(tr("Uninstall"), destructive = true) { confirmUninstall = false; uninstall() })
    }
}

@Composable private fun Overview(backend: AgentBackend, auth: AgentAuth?, checking: Boolean, authenticating: String?, error: String?, state: AppState,
    store: AppStore, installing: AgentSetup?, addingNode: AgentSetup?, go: (SetupRoute) -> Unit, check: () -> Unit, asked: String?, signInNow: String?, signInStarted: () -> Unit,
    onToggleEnabled: (Boolean) -> Unit, onUninstall: () -> Unit, uninstalling: Boolean, authenticate: (AgentAuthMethod) -> Unit) {
    val host = state.hostName
    val context = androidx.compose.ui.platform.LocalContext.current
    var pinned by remember(backend.id, state.computer.id) { mutableStateOf(AgentPins.contains(context, state.computer.id, backend.id)) }
    val signedIn = auth?.signedIn ?: backend.signedIn
    val curated = backend.curated
    val setUp = setUp(backend, auth)
    CardForm {
        CardSection {
            row {
                Row(Modifier.padding(vertical = Space.s4), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s14)) {
                    Box(Modifier.size(52.dp).clip(RoundedRectangle(Radius.tile(52.dp))).background(Palette.bubbleAgent), contentAlignment = Alignment.Center) {
                        AgentIcon(backend.registry ?: backend.id, 30.dp)
                    }
                    Column(verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                        Text(backend.name, style = Type.title3.semibold, color = Palette.text)
                        backend.description?.takeIf(String::isNotEmpty)?.let {
                            Text(tr(it), style = Type.subheadline, color = Palette.secondary, maxLines = 3, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
        }
        if (curated) CardSection {
            row {
                val detail = if (backend.installed) "Installed on $host."
                    else installing?.statusPhrase ?: if (backend.canInstall) "Runs the official installer on $host." else backend.installHint
                val label = if (installing?.isLive == true) "Show" else if (installing?.state == AgentSetup.State.Failed) "Details" else "Install"
                SetupStepRow(1, "Install", detail, backend.installed, (label to { go(SetupRoute.Install) }).takeIf { !backend.installed && backend.canInstall })
            }
        }
        if (backend.node != null) CardSection {
            row {
                val detail = if (!backend.needsNode) "Added on $host."
                    else addingNode?.takeIf { it.isLive }?.statusPhrase ?: "${backend.name} runs on Node.js. Codync adds its own copy."
                SetupStepRow(if (curated) 2 else 1, "Node.js", detail, !backend.needsNode,
                    ((if (addingNode?.isLive == true) "Show" else "Add") to { go(SetupRoute.Node) }).takeIf { backend.needsNode })
            }
        }
        val agentMethods = auth?.methods.orEmpty().any { it.kind == "agent" || it.kind == null }
        val browserNote = if (signedIn != true && agentMethods) "Browser sign-ins open on $host itself. Away from it? Use Remote screen to finish there." else null
        val status = statusText(backend, setUp, auth, signedIn, checking, host)
        // The computer's own login: what the agent said of it, then the ways to sign it in.
        val signInRows: CardRows.() -> Unit = {
            val detail = auth?.detail
            if (signedIn != true && !detail.isNullOrEmpty()) row { SelectionContainer { Text(detail, style = Type.footnote, color = Palette.secondary) } }
            // A registry agent downloads on its first start; an app's own CLI comes from Install above.
            if (!setUp && !curated && !checking && !backend.needsNode) row {
                OptionRow("Set up", "Downloads ${backend.name} on $host if it needs to, then checks its sign-in.", "arrow.down.circle",
                    enabled = authenticating == null, action = check)
            }
            // Some CLIs drop the current sign-in the moment a new one starts: no options once signed in.
            if (signedIn != true && !checking) {
                if (auth?.login == true) row {
                    OptionRow("Sign in", "In a terminal on $host. Links open here.", "terminal", enabled = authenticating == null) { go(SetupRoute.Login()) }
                }
                for (method in auth?.methods.orEmpty()) row {
                    when (method.kind) {
                        "terminal" -> OptionRow(method.name, method.description ?: "In a terminal on $host.", "terminal", enabled = authenticating == null) {
                            go(SetupRoute.Login(method))
                        }
                        "envVar" -> OptionRow(method.name, method.description ?: "Saved on $host only.", "key", enabled = authenticating == null) {
                            go(SetupRoute.Keys(method))
                        }
                        "agent", null -> OptionRow(method.name, if (authenticating == method.id) "Finish signing in in the browser on $host…"
                            else method.description ?: "Opens a browser on $host.", "safari", busy = authenticating == method.id, enabled = authenticating == null) { authenticate(method) }
                        else -> OptionRow(method.name, "This sign-in needs a newer app. Sign in on $host for now.", "exclamationmark.circle", enabled = false) {}
                    }
                }
            }
        }
        CardSection {
            if (state.offersAgentManagement) row {
                SwitchRow("Enabled", "When off, it's hidden from the agent pickers. Bots already set to it keep running it.", backend.isEnabled, onToggleEnabled)
            }
            row {
                OptionRow(if (pinned) "Unpin agent" else "Pin agent", "Shown first in Extensions on this device.", if (pinned) "pin.slash" else "pin") {
                    pinned = AgentPins.toggle(context, state.computer.id, backend.id).contains(backend.id)
                }
            }
            if (state.offersAgentManagement && backend.canUninstall) row {
                OptionRow("Uninstall", "Removes what Codync installed for it on $host. Sign-ins stay.", "trash", busy = uninstalling, enabled = !uninstalling) { onUninstall() }
            }
        }
        // Opened for a login profile, its sign-in shows among the agent's login profiles; otherwise as its Sign in step,
        // the login profiles a page of their own.
        if (asked != null && backend.loginProfiles != null) LoginProfiles(backend, host, store, OwnLogin(status, checking, check),
            { go(SetupRoute.Login(loginProfile = it)) }, { go(SetupRoute.ProfileKeys(it)) }, signInNow, signInStarted) {
            signInRows()
            browserNote?.let { row { Text(tr(it), style = Type.footnote, color = Palette.secondary) } }
        } else CardSection(footer = browserNote) {
            row {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.weight(1f)) {
                        SetupStepRow(1 + (if (curated) 1 else 0) + (if (backend.node != null) 1 else 0), "Sign in", status, signedIn == true, null)
                    }
                    CheckAgain(checking, check)
                }
            }
            signInRows()
        }
        backend.loginProfiles?.takeIf { asked == null }?.let { profiles ->
            CardSection(footer = "Other accounts or API keys this agent can run on. A bot picks one under Agent in its settings.") {
                row { OptionRow("Login profiles", tr("{count} besides the default one").replace("{count}", "${profiles.size}"), "person.2") { go(SetupRoute.Logins) } }
            }
        }
        // An agent with login profiles shows what it brings under its default login, on Login profiles.
        if (backend.loginProfiles == null) AgentBrings(backend.id, store, state.connection is LinkState.Ready)
        error?.let { CardSection { row { SelectionContainer { ErrorRow(it) } } } }
    }
}

/** It has run on this computer: its CLI is there, or an earlier check started it. Until then, a check can download it. */
private fun setUp(backend: AgentBackend, auth: AgentAuth?) = backend.installed || backend.signedIn != null || auth != null

private fun statusText(backend: AgentBackend, setUp: Boolean, auth: AgentAuth?, signedIn: Boolean?, checking: Boolean, host: String) = when {
    checking -> if (auth == null) "Checking with ${backend.name}… The first check can download it." else "Checking…"
    signedIn == true -> "Signed in."
    backend.needsNode -> "Add Node.js first."
    !setUp -> if (backend.curated) "Install it first." else "Not set up on $host yet."
    signedIn == false -> "Not signed in yet."
    else -> "Couldn't tell. Skip this if you've already signed in on $host."
}

@Composable internal fun OptionRow(title: String, detail: String, icon: String, busy: Boolean = false, enabled: Boolean = true, action: () -> Unit) {
    Row(Modifier.fillMaxWidth().plainButton(enabled = enabled, action = action), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Box(Modifier.width(26.dp), contentAlignment = Alignment.Center) { Symbol(icon, size = 20.dp, tint = Palette.secondary) }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(tr(title), style = Type.body.medium, color = Palette.text)
            Text(tr(detail), style = Type.subheadline, color = Palette.secondary, maxLines = 3, overflow = TextOverflow.Ellipsis)
        }
        if (busy) ThinkingOrb(size = 16.dp, color = Palette.secondary) else Symbol("chevron.right", size = 13.dp, tint = Palette.tertiary)
    }
}

/** A numbered setup step: done shows a check; an action sits on the right. */
/** Asks the agent about its sign-in again; an orb, in the button's place, while it's asked. */
@Composable internal fun CheckAgain(checking: Boolean, check: () -> Unit) {
    if (checking) Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) { ThinkingOrb(ThinkingOrbState.Connecting, 16.dp, Palette.secondary) }
    else IconButton("Check again", "arrow.clockwise", action = check)
}

@Composable private fun SetupStepRow(number: Int, title: String, detail: String, done: Boolean, action: Pair<String, () -> Unit>?) {
    val doneLabel = tr("Done")
    Row(Modifier.padding(vertical = Space.s4).semantics(mergeDescendants = true) { stateDescription = if (done) doneLabel else "" },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Box(Modifier.size(26.dp).clip(Capsule()).background(if (done) Palette.accentFill else Palette.bubbleAgent), contentAlignment = Alignment.Center) {
            if (done) Symbol("checkmark", size = 13.dp, tint = Palette.onAccent)
            else Text("$number", style = Type.caption.semibold, color = Palette.secondary)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(tr(title), style = Type.body.medium, color = Palette.text)
            Text(tr(detail), style = Type.subheadline, color = Palette.secondary)
        }
        action?.let { (label, run) -> StepAction(label, action = run) }
    }
}

/** The capsule action at the end of a setup row. */
@Composable internal fun StepAction(label: String, enabled: Boolean = true, action: () -> Unit) =
    Text(tr(label), Modifier.clip(Capsule()).background(Palette.bubbleAgent).plainButton(enabled = enabled, action = action).padding(horizontal = Space.s14, vertical = Space.s8),
        style = Type.subheadline.semibold, color = Palette.text)

/** Keys an agent reads from its environment, kept on the computer (iOS `AgentKeysForm`). */
@Composable private fun AgentKeysForm(backend: AgentBackend, method: AgentAuthMethod, saved: List<String>, state: AppState, store: AppStore,
    back: () -> Unit, done: (AgentAuth) -> Unit) {
    val scope = rememberCoroutineScope()
    var values by remember { mutableStateOf(emptyMap<String, String>()) }
    var saving by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    fun save(vars: Map<String, String>) {
        saving = true; error = null
        scope.launch {
            try { done(store.setAgentEnv(backend.id, vars)); back() }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { error = failure.message ?: "Couldn't update these keys." }
            finally { saving = false }
        }
    }
    val savedHere = method.vars.any { it.name in saved }
    Column(Modifier.fillMaxSize().background(Palette.background)) {
        ScreenHeader({ BackButton(back) }, { Text(tr(method.name), style = Type.body.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis) }) {
            if (saving) Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) { Spinner() }
            else IconButton("Save", "checkmark", enabled = method.complete(values, saved)) { save(values.filterValues(String::isNotEmpty)) }
        }
        CardForm(Modifier.weight(1f)) {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s6)) {
                CardSection(method.name) {
                    for (v in method.vars) row {
                        NotedInput(values[v.name].orEmpty(), { values = values + (v.name to it) }, if (v.name in saved) "Saved (type to replace)" else v.name,
                            tr(v.label) + if (v.optional) tr(" (optional)") else "", secret = v.secret)
                    }
                }
                Column(Modifier.padding(horizontal = Space.s4), verticalArrangement = Arrangement.spacedBy(Space.s6)) {
                    method.description?.let { Text(tr(it), style = Type.caption, color = Palette.tertiary) }
                    Text("Saved on ${state.hostName} only and given to ${backend.name} when it starts.", style = Type.caption, color = Palette.tertiary)
                    method.link?.let { WebLink("Get a key", it, Type.caption) }
                }
            }
            if (savedHere) CardSection {
                row { LinkButton("Remove saved keys", enabled = !saving, color = Palette.danger) { save(method.vars.associate { it.name to "" }) } }
            }
            error?.let { CardSection { row { ErrorRow(it) } } }
        }
    }
}
