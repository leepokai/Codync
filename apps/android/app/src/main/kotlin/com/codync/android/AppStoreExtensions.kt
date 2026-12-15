package com.codync.android

import java.io.IOException
import com.codync.android.core.*
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import kotlinx.serialization.json.*

// Extensions on the computer: agent setup, connectors, skills, credentials and Composio apps.

suspend fun AppStore.agentAuth(backend: String): AgentAuth {
    val response = hostQuery("agentAuth", body("backend" to backend), 300_000)
    refreshBackends()
    return WireJson.decodeFromJsonElement(response)
}
suspend fun AppStore.agentAuthenticate(backend: String, method: String): AgentAuth {
    val response = hostQuery("agentAuthenticate", body("backend" to backend, "method" to method), 660_000)
    refreshBackends()
    return WireJson.decodeFromJsonElement(response)
}
suspend fun AppStore.setAgentEnv(backend: String, values: Map<String, String>): AgentAuth {
    val response = hostQuery("setAgentEnv", buildJsonObject { put("backend", backend); put("vars", WireJson.encodeToJsonElement(values)) }, 300_000)
    refreshBackends()
    return WireJson.decodeFromJsonElement(response)
}
/** `attach`: a run the computer already has (an install, ended or not), shown instead of starting one. */
internal fun AppStore.setupTerminal(owner: String, backend: String, step: String, method: String?, loginProfile: String? = null, attach: String? = null): SetupTerminalSession {
    require(step in listOf("install", "login", "node"))
    return setupTerminals.getOrPut(owner) {
        val generation = state.value.generation
        val transport = object : SetupTerminalTransport {
            var last: EncryptedChannel? = null
            suspend fun connection(): EncryptedChannel {
                check(state.value.generation == generation) { "The active account changed." }
                val active = ready()
                last = active
                return active
            }
            override suspend fun setup(cols: Int, rows: Int): String {
                if (attach != null) return attach
                val active = connection()
                val response = active.call("agentSetup", buildJsonObject { put("backend", backend); put("step", step);
                    method?.let { put("method", it) }; loginProfile?.let { put("loginProfile", it) }; put("cols", cols); put("rows", rows) }, 300_000)
                return response.jsonObject.getValue("term").jsonPrimitive.content
            }
            override suspend fun awaitActive() { foregroundState.first { it } }
            override fun output(term: String): Flow<TerminalEvent> = flow {
                val active = connection()
                emitAll(active.subscribe("term", body("term" to term)).map(TerminalEvent::decode))
            }
            override suspend fun input(term: String, bytes: ByteArray) {
                val active = connection()
                active.call("termInput", body("term" to term, "data" to java.util.Base64.getEncoder().encodeToString(bytes)), 10_000)
            }
            override suspend fun resize(term: String, cols: Int, rows: Int) {
                val active = connection()
                active.call("termResize", buildJsonObject { put("term", term); put("cols", cols); put("rows", rows) }, 10_000)
            }
            override suspend fun close(term: String) { last?.takeIf { it.state.value is LinkState.Ready }?.call("termClose", body("term" to term), 2_000) }
        }
        // An install runs on the computer on its own: leaving its sheet leaves it running (not on a computer before that).
        SetupTerminalSession(contextScope, transport, keepsRunning = step != "login" && state.value.runsSetups)
    }
}
internal fun AppStore.closeSetupTerminal(owner: String) { setupTerminals.remove(owner)?.close(); refreshBackends() }
/** Leaving an install's sheet: this phone stops watching it, and it runs on. */
internal fun AppStore.leaveSetupTerminal(owner: String) { setupTerminals.remove(owner)?.close() }
fun AppStore.refreshPlugins() {
    if ("plugins" in state.value.busy) { pluginsRefreshAgain = true; return }
    action("plugins") {
        do {
            pluginsRefreshAgain = false
            val connectors = hostQuery("connectors", JsonObject(emptyMap()))
            val skills = hostQuery("skills", JsonObject(emptyMap()))
            val listing = PluginListing(WireJson.decodeFromJsonElement(connectors.jsonObject.getValue("items")),
                WireJson.decodeFromJsonElement(skills.jsonObject.getValue("items")))
            mutableState.update { it.copy(plugins = listing) }
        } while (pluginsRefreshAgain)
    }
}
suspend fun AppStore.marketConnectors(search: String, cursor: String?): MarketConnectors {
    val response = hostQuery("marketConnectors", body("search" to search, "cursor" to cursor.orEmpty()), 60_000)
    return WireJson.decodeFromJsonElement(response)
}
suspend fun AppStore.marketSkills(): List<MarketSkill> {
    val response = hostQuery("marketSkills", JsonObject(emptyMap()), 60_000)
    return WireJson.decodeFromJsonElement(response.jsonObject.getValue("items"))
}
suspend fun AppStore.connectorInfo(name: String): MarketConnector {
    val response = hostQuery("connectorInfo", body("registryName" to name), 60_000)
    return WireJson.decodeFromJsonElement(response)
}
suspend fun AppStore.installedConnectors(): List<InstalledConnector> {
    val response = hostQuery("connectors", JsonObject(emptyMap()), 60_000)
    return WireJson.decodeFromJsonElement(response.jsonObject.getValue("items"))
}
/** An installed connector's page; the host starts it to list its tools, which can take a minute and a half. */
suspend fun AppStore.connectorDetails(id: String): ConnectorDetails {
    val response = hostQuery("connectorDetails", body("id" to id), 120_000)
    return WireJson.decodeFromJsonElement(response)
}
suspend fun AppStore.verifyConnector(id: String) {
    hostQuery("connectorVerify", body("id" to id), 120_000)
    refreshPlugins()
}
suspend fun AppStore.importConnectors(config: String): List<InstalledConnector> {
    val response = hostQuery("importConnectors", body("config" to config), 60_000)
    refreshPlugins()
    return WireJson.decodeFromJsonElement(response.jsonObject.getValue("items"))
}
suspend fun AppStore.credentialStatus(): CredentialStatus {
    val response = hostQuery("credentialStatus", JsonObject(emptyMap()), 60_000)
    return WireJson.decodeFromJsonElement(response)
}
suspend fun AppStore.savedLogins(): List<SavedLogin> {
    val response = hostQuery("credentialLogins", JsonObject(emptyMap()), 60_000)
    return WireJson.decodeFromJsonElement(response.jsonObject.getValue("items"))
}
suspend fun AppStore.saveLogin(site: String, username: String, password: String): SavedLogin {
    val response = hostQuery("credentialSaveLogin", body("site" to site, "username" to username, "password" to password), 60_000)
    return WireJson.decodeFromJsonElement(response.jsonObject.getValue("login"))
}
suspend fun AppStore.removeLogin(id: String) { hostQuery("credentialRemoveLogin", body("id" to id), 60_000) }
suspend fun AppStore.onePasswordToken(token: String): CredentialStatus {
    val response = hostQuery("credentialSetOnePassword", body("token" to token), 60_000)
    return WireJson.decodeFromJsonElement(response)
}
suspend fun AppStore.updateConnectorCredentials(connector: InstalledConnector, values: Map<String, String>) {
    val fields = credentialReplacements(connector, values)
    require(fields.isNotEmpty()) { "Enter a value to replace." }
    hostQuery("credentialUpdateConnector", buildJsonObject { put("id", connector.id); put("fields", WireJson.encodeToJsonElement(fields)) }, 120_000)
    refreshPlugins()
}
suspend fun AppStore.composioStatus(): ComposioStatus {
    val response = hostQuery("composioStatus", JsonObject(emptyMap()), 60_000)
    return WireJson.decodeFromJsonElement(response)
}
suspend fun AppStore.composioKey(key: String): ComposioStatus {
    val response = hostQuery("setComposioKey", body("key" to key), 60_000)
    refreshPlugins()
    return WireJson.decodeFromJsonElement(response)
}
suspend fun AppStore.composioApps(search: String, cursor: String?): ComposioApps {
    val response = hostQuery("composioToolkits", body("search" to search, "cursor" to cursor.orEmpty()), 60_000)
    return WireJson.decodeFromJsonElement(response)
}
internal fun AppStore.appConnection(owner: String, slug: String, resumeId: String? = null): AppConnectionSession = appConnections.getOrPut(owner) {
    val generation = state.value.generation
    val transport = object : AppConnectionTransport {
        override suspend fun awaitActive() {
            combine(foregroundState, state) { visible, current ->
                visible && current.generation == generation && current.actualConnection is LinkState.Ready
            }.first { it }
        }
        override suspend fun start(): ComposioConnect {
            val response = hostQuery("composioConnect", body("toolkit" to slug), 60_000, generation)
            return WireJson.decodeFromJsonElement(response)
        }
        override suspend fun state(id: String): ComposioConnectionState {
            val response = hostQuery("composioConnection", body("id" to id), 30_000, generation)
            return WireJson.decodeFromJsonElement(response)
        }
        override suspend fun submit(mode: String, fields: Map<String, String>): ComposioConnectionState {
            val response = hostQuery("composioConnectFields", buildJsonObject { put("toolkit", slug); put("mode", mode); put("fields", WireJson.encodeToJsonElement(fields)) }, 60_000, generation)
            return WireJson.decodeFromJsonElement(response)
        }
    }
    AppConnectionSession(contextScope, transport, resumeId)
}
internal fun AppStore.closeAppConnection(owner: String) { appConnections.remove(owner)?.close(); refreshPlugins() }
fun AppStore.completeConnectionRequest(entryId: String, connectorId: String? = null, value: String? = null,
    username: String? = null, cancel: Boolean = false) = action("connection:$entryId") {
    try {
        finishConnectionRequest(entryId, connectorId, value, username, cancel)
        if (cancel) cancelOAuthPending(entryId)
    } catch (cancelled: CancellationException) { throw cancelled }
    catch (_: Exception) { throw IOException(if (cancel) "Cancellation wasn't confirmed. Reconnect and check this request."
        else "Connection wasn't confirmed. Check its setup and refresh before trying again.") }
}
suspend fun AppStore.finishConnectionRequest(entryId: String, connectorId: String? = null, value: String? = null,
    username: String? = null, cancel: Boolean = false, expectedGeneration: Int = state.value.generation) {
    // Own the API reply and its mirror write together; retirement joins both.
    val request = contextScope.async {
        check(state.value.generation == expectedGeneration) { "The active account changed." }
        val active = ready()
        check(state.value.generation == expectedGeneration) { "The active account changed." }
        val payload = buildJsonObject { put("entryId", entryId); put("cancel", cancel)
            connectorId?.let { put("connectorId", it) }; value?.let { put("value", it) }; username?.let { put("username", it) } }
        val response = active.call("connectorRequestFinish", payload, 120_000)
        val entry = Entry.decode(response.jsonObject.getValue("entry").jsonObject)
        withContext(Dispatchers.IO) { requireNotNull(database).receive(listOf(entry)) }
        refresh()
    }
    try { request.await() } finally { request.cancel() }
}
fun AppStore.refreshBackends() = action("backends") {
    showBackends(hostQuery("refreshBackends", JsonObject(emptyMap()), 60_000))
}
/** The agent list a reply carries (`backends`) replaces the one on screen. */
private fun AppStore.showBackends(response: JsonElement) =
    mutableState.update { it.copy(hello = JsonObject(it.hello.orEmpty() + ("backends" to response.jsonObject.getValue("backends")))) }
/** A new login profile for the agent: an account (signed out: its sign-in follows) or an API key (its key form follows). */
suspend fun AppStore.addLoginProfile(backend: String, kind: LoginProfileKind): LoginProfile {
    val response = hostQuery("addLoginProfile", body("backend" to backend, "kind" to kind.wire), 60_000)
    showBackends(response)
    return WireJson.decodeFromJsonElement(response.jsonObject.getValue("loginProfile"))
}
/** Asks the login profile's agent whether its sign-in went through, and as whom. */
suspend fun AppStore.checkLoginProfile(backend: String, loginProfile: String) =
    showBackends(hostQuery("agentAuth", body("backend" to backend, "loginProfile" to loginProfile), 60_000))
/** Signs a login profile in through its agent, in a browser on the computer; the host answers once that's done (or given up on). */
suspend fun AppStore.signInLoginProfile(backend: String, loginProfile: String) =
    showBackends(hostQuery("agentAuthenticate", body("backend" to backend, "loginProfile" to loginProfile), 660_000))
/** Names a login profile, or without one the default (the login the computer already has); an empty name clears it. */
suspend fun AppStore.renameLoginProfile(backend: String, loginProfile: String?, name: String) =
    showBackends(hostQuery("renameLoginProfile", body("backend" to backend, "loginProfile" to loginProfile, "name" to name)))
/** The host refuses while a bot still uses the login profile, and says so. */
suspend fun AppStore.removeLoginProfile(loginProfile: String) = showBackends(hostQuery("removeLoginProfile", body("loginProfile" to loginProfile), 60_000))
/** Offers an agent for new picks, or hides it from the pickers (bots already set to it keep running). */
suspend fun AppStore.setAgentEnabled(backend: String, enabled: Boolean) =
    showBackends(hostQuery("setAgentEnabled", buildJsonObject { put("backend", backend); put("enabled", enabled) }))
/** Who still uses an agent, by name: the warning before disabling one. */
suspend fun AppStore.agentUsage(backend: String): List<String> =
    WireJson.decodeFromJsonElement(hostQuery("agentUsage", body("backend" to backend)).jsonObject.getValue("users"))
/** Removes everything Codync installed for an agent on this computer; the host refuses while still used, and says so. */
suspend fun AppStore.uninstallAgent(backend: String) =
    showBackends(hostQuery("uninstallAgent", body("backend" to backend), 180_000))
/** An API key profile's variables: [vars] as typed ("" removes one), [import] the names whose values the host copies from the login shell now. */
suspend fun AppStore.setLoginProfileKeys(loginProfile: String, vars: Map<String, String> = emptyMap(), import: List<String> = emptyList()) =
    showBackends(hostQuery("setLoginProfileKeys", buildJsonObject { put("loginProfile", loginProfile); put("vars", WireJson.encodeToJsonElement(vars))
        put("import", WireJson.encodeToJsonElement(import)) }, 60_000))
/** The names (never values) of the login shell's variables, to import from. */
suspend fun AppStore.loginShellVariables(): List<String> =
    WireJson.decodeFromJsonElement(hostQuery("loginShellVariables", JsonObject(emptyMap()), 60_000).jsonObject.getValue("names"))
suspend fun AppStore.installConnector(item: MarketConnector, option: InstallOption, inputs: Map<String, String>): InstalledConnector {
    require(option in item.options && option.complete(inputs)) { "Complete the required connector fields." }
    val response = hostQuery("installConnector", buildJsonObject { put("registryName", item.name); put("option", option.id); put("inputs", WireJson.encodeToJsonElement(inputs)) }, 45_000)
    val connector = WireJson.decodeFromJsonElement<InstalledConnector>(response.jsonObject.getValue("connector"))
    refreshPlugins()
    return connector
}
fun AppStore.pluginAction(method: String, payload: JsonObject, done: () -> Unit = {}) = action("plugin") {
    require(method in listOf("installConnector", "importConnectors", "removeConnector", "installSkill", "removeSkill", "connectorSignOut", "credentialUpdateConnector"))
    hostQuery(method, payload, 120_000)
    refreshPlugins()
    done()
}
