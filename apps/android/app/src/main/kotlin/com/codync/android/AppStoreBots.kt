package com.codync.android

import com.codync.android.core.*
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.*
import kotlinx.serialization.json.*

// Bots and groups, their routines, usage, and the host queries the screens make.

/** [onFailure] runs when the computer didn't take it (unreachable or refused, before the error shows) or it never went (still loading, or [key] under way). */
fun AppStore.command(method: String, body: JsonObject = JsonObject(emptyMap()), key: String = method, onFailure: () -> Unit = {},
    onSuccess: () -> Unit = {}) {
    val started = action(key) {
        val response = try { callHost(method, body) }
            catch (error: CancellationException) { throw error }
            catch (error: Exception) { onFailure(); throw error }
        receiveReply(response)
        onSuccess()
    }
    if (!started) onFailure()
}

/** Takes in the bot or entry a command's reply carries, then shows it. */
private suspend fun AppStore.receiveReply(response: JsonElement) {
    response.jsonObject["bot"]?.let { value ->
        withContext(Dispatchers.IO) { requireNotNull(database).receive(HostClient.decode(value.jsonObject)) }
    }
    response.jsonObject["entry"]?.let { value ->
        withContext(Dispatchers.IO) { requireNotNull(database).receive(listOf(Entry.decode(value.jsonObject))) }
    }
    refresh()
}

/** Moves a bot into the roster section [section], or out of any (null). */
fun AppStore.setSection(botId: String, section: String?) = moveSections(listOf(botId), section, "updateBot", sectionUpdate(botId, section))

/**
 * Moves every bot of the section [from] into [to] (merging into a section of that name), or out of any (null: removes the section);
 * [onRefused] when the computer doesn't take it.
 */
fun AppStore.renameSection(from: String, to: String?, onRefused: () -> Unit) =
    moveSections(state.value.bots.filter { it.section == from }.map(Bot::id), to, "renameSection", sectionRename(from, to), onRefused)

/**
 * Shows bots [ids] in [section] at once, then sends [method] (iOS `BotStore.show`): each move shows over the mirror until it's
 * answered, so a refused one leaves the bot where the computer has it, or where a later move put it.
 */
private fun AppStore.moveSections(ids: List<String>, section: String?, method: String, body: JsonObject, onRefused: () -> Unit = {}) {
    val moves = ids.map { SectionMove(it, section) }
    pendingSectionMoves += moves
    showSectionMoves()
    // A key of its own: a later move of the same bot goes while this one is answered.
    command(method, body, "section:" + java.util.UUID.randomUUID(), onFailure = {
        pendingSectionMoves.removeAll(moves)
        // The bots and the caller's folds go back in one update.
        showSectionMoves()
        onRefused()
    }) { pendingSectionMoves.removeAll(moves) }
}

private fun AppStore.showSectionMoves() = mutableState.update { it.copy(bots = withSeenThreads(withMoves(mirrorBots, pendingSectionMoves), seenThreads)) }

fun AppStore.saveBot(draft: BotDraft, onSaved: () -> Unit) = action("editor") {
    val result = callHost(if (draft.id == null) "createBot" else "updateBot", draft.body(saved(draft)))
    val bot = HostClient.decode(result.jsonObject.getValue("bot").jsonObject)
    withContext(Dispatchers.IO) { requireNotNull(database).receive(bot) }
    refresh()
    // A new bot or group opens its chat; an edit stays where it was made (iOS `BotEditorView.save`).
    if (draft.id == null) openBot(bot.id)
    onSaved()
}

/** The bot [draft] edits as the host has it; null for a new one. */
private fun AppStore.saved(draft: BotDraft): Bot? = draft.id?.let { id -> state.value.bots.firstOrNull { it.id == id } }

/** What [AppStore.action] is busy with while a bot's settings are saved. */
internal fun settingsKey(botId: String?) = "settings:$botId"

/** A saved bot's settings from its details, saved as they're edited; [done] gets the error, or null once it took. */
fun AppStore.saveSettings(draft: BotDraft, done: (String?) -> Unit) = action(settingsKey(draft.id)) {
    try {
        receiveReply(callHost("updateBot", draft.body(saved(draft))))
        done(null)
    } catch (cancelled: CancellationException) { throw cancelled }
    catch (error: Exception) { done(error.message ?: "Couldn't save the changes.") }
}

fun AppStore.saveGroup(draft: GroupDraft, failed: () -> Unit = {}, onSaved: () -> Unit) = action("editor") {
    val payload = draft.body(state.value.bots)
    val bot = try {
        val result = ready().call(if (draft.id == null) "createBot" else "updateBot", payload)
        HostClient.decode(result.jsonObject.getValue("bot").jsonObject)
    } catch (cancelled: CancellationException) { throw cancelled }
    catch (error: Exception) { failed(); throw error }
    withContext(Dispatchers.IO) { requireNotNull(database).receive(bot) }
    refresh()
    // A new bot or group opens its chat; an edit stays where it was made (iOS `BotEditorView.save`).
    if (draft.id == null) openBot(bot.id)
    onSaved()
}

/** Whether the bot's chat uses its default project's agent settings (`setProjectSettings`); [fromOffer]: answered on the chat's
 *  offer, which the host then marks answered. */
fun AppStore.setProjectSettings(bot: Bot, on: Boolean, fromOffer: Boolean = false) = command("setProjectSettings",
    buildJsonObject { put("botId", bot.id); put("on", on); if (fromOffer) put("via", "offer") }, projectSettingsKey(bot))

/** Saves a change to the bot's Sandbox setting at once (a null field stays); the host refuses what can't be held, with the reason. */
fun AppStore.setBotSandbox(bot: Bot, hold: BotSandbox.Holder? = null, writable: List<String>? = null, isolateApps: Boolean? = null,
    network: BotSandbox.Network? = null, domains: List<String>? = null, localPorts: List<Int>? = null) =
    command("setBotSandbox", sandboxChange(bot) {
        hold?.let { put("hold", WireJson.encodeToJsonElement(it)) }
        writable?.let { put("writable", WireJson.encodeToJsonElement(it)) }
        isolateApps?.let { put("isolateApps", it) }
        network?.let { put("network", WireJson.encodeToJsonElement(it)) }
        domains?.let { put("domains", WireJson.encodeToJsonElement(it)) }
        localPorts?.let { put("localPorts", WireJson.encodeToJsonElement(it)) }
    }, sandboxKey(bot))

/** Saves a list the user types into ([domains] or [localPorts]). Throws when the computer didn't take it, so the prompt says why. */
suspend fun AppStore.saveSandboxList(bot: Bot, domains: List<String>? = null, localPorts: List<Int>? = null) =
    receiveReply(callHost("setBotSandbox", sandboxChange(bot) {
        domains?.let { put("domains", WireJson.encodeToJsonElement(it)) }
        localPorts?.let { put("localPorts", WireJson.encodeToJsonElement(it)) }
    }))

private fun sandboxChange(bot: Bot, change: JsonObjectBuilder.() -> Unit) = buildJsonObject {
    put("botId", bot.id)
    putJsonObject("change", change)
}

/** Reads the bot's sandbox again: the agent's own settings change without the host knowing. */
fun AppStore.refreshBotSandbox(bot: Bot) = command("botSandbox", body("botId" to bot.id), sandboxKey(bot))

/** The busy key of [setBotSandbox] for [bot]. */
internal fun sandboxKey(bot: Bot) = "sandbox:" + bot.id

/** Answers the chat's folder trust card [entryId] (`answerFolderTrust`): the host trusts the folder (or not) and returns the
 *  card's entry. Throws when the computer didn't take it, so the card shows why. */
suspend fun AppStore.answerFolderTrust(entryId: String, trust: Boolean) =
    receiveReply(callHost("answerFolderTrust", buildJsonObject { put("entryId", entryId); put("trust", trust) }))

/** The busy key of [setProjectSettings] for [bot]. */
internal fun projectSettingsKey(bot: Bot) = "projectSettings:" + bot.id

/** The head of the chain again while the bot's chat, or with [taskId] that task's thread, runs on a fallback: now if idle,
 *  else from its next turn. The host posts the chat line. */
fun AppStore.switchBack(botId: String, taskId: String? = null) =
    command("switchBack", body("botId" to botId, "taskId" to taskId), switchBackKey(botId, taskId))

/** The mode that waits for the next turn of the bot's chat, or with [taskId] of that task's thread, applies now: the running
 *  turn stops and goes on in it. */
fun AppStore.applyModeNow(botId: String, taskId: String? = null) =
    command("applyModeNow", body("botId" to botId, "taskId" to taskId), applyModeKey(botId, taskId))

/** Busy while the bot's chat's mode, or its task [taskId]'s thread's, is applied. */
internal fun applyModeKey(botId: String, taskId: String? = null) = "applyMode:" + botId + (taskId?.let { "/$it" } ?: "")

/** Busy while the bot's chat, or its task [taskId]'s thread, is switched back. */
internal fun switchBackKey(botId: String, taskId: String? = null) = "switchBack:" + botId + (taskId?.let { "/$it" } ?: "")

/**
 * The agent, login and model picked in the bot's chat's message box (`setChatModel`): it becomes the bot's own, the one
 * it ran on moves to the front of its fallbacks, and the bot moves to it now if idle. [done] gets null, or why it didn't take.
 */
internal fun AppStore.setChatModel(bot: Bot, pick: ThreadPick, done: (String?) -> Unit) = action(chatModelKey(bot.id)) {
    try {
        receiveReply(callHost("setChatModel", buildJsonObject {
            put("botId", bot.id); put("backend", pick.login.backend); put("loginProfile", pick.login.loginProfile?.let { JsonPrimitive(it) } ?: JsonNull)
            put("model", pick.model.body())
        }))
        done(null)
    } catch (cancelled: CancellationException) { throw cancelled }
    catch (error: Exception) { done(error.message ?: "Couldn't save the changes.") }
}

/** Busy while a pick in the bot's chat's message box is being saved. */
internal fun chatModelKey(botId: String) = "chatModel:$botId"

/** Keeps a turn waiting for a usage limit to reset (a notice's `resend`) from going out again: the bot's chat's, or with
 *  [taskId] that task's thread's. */
fun AppStore.cancelResend(botId: String, taskId: String? = null) =
    command("cancelResend", body("botId" to botId, "taskId" to taskId), cancelResendKey(botId, taskId))

/** Busy while a waiting turn of the bot's chat, or of its task [taskId]'s thread, is being cancelled. */
internal fun cancelResendKey(botId: String, taskId: String? = null) = "cancelResend:" + botId + (taskId?.let { "/$it" } ?: "")

/** Where the user started a bot's new session (`newSession`'s `via`, iOS `NewSessionVia`). */
enum class NewSessionVia(val wire: String) {
    /** New session in the bot's menu, after its confirm. */
    Menu("menu"),
    /** `/new` sent alone in the bot's chat. */
    Command("command"),
}

/** The bot's agent starts over with a fresh context; the chat stays, with a *New session* divider. */
fun AppStore.newSession(bot: Bot, via: NewSessionVia = NewSessionVia.Menu) =
    command("newSession", body("botId" to bot.id, "via" to via.wire), "newSession:" + bot.id)

fun AppStore.deleteBot(bot: Bot, onDeleted: () -> Unit) = action("delete:" + bot.id) {
    val active = ready()
    active.call("deleteBot", body("botId" to bot.id))
    // Its chat's draft, its artifacts' (`artifactDraftKey`) and its threads' (`threadDraftKey`).
    mutableState.update { it.copy(drafts = it.drafts.filterKeys { key -> key != bot.id && !key.startsWith("${bot.id}/") }) }
    persistDrafts()
    onDeleted()
}

/** A refusal shows; the bot's next update shows the rest. */
fun AppStore.devServerAction(action: DevServerAction, botId: String, id: String) = command(action.method, body("botId" to botId, "id" to id), action.method + ":" + id)

suspend fun AppStore.devServerLogs(botId: String, id: String): String =
    hostQuery("devServerLogs", body("botId" to botId, "id" to id)).jsonObject["text"]?.jsonPrimitive?.content.orEmpty()

/** A host call for the screens that keep their own state (memory): waits for the connection first. */
internal suspend fun AppStore.hostCall(method: String, body: JsonObject, timeoutMillis: Long = 240_000): JsonElement = callHost(method, body, timeoutMillis)

internal suspend fun AppStore.callHost(method: String, body: JsonObject, timeoutMillis: Long = 20_000): JsonElement =
    ready().call(method, body, timeoutMillis)
internal suspend fun AppStore.hostFiles(): HostFiles = HostFiles(ready())

fun AppStore.loadRoutines(botId: String) = action("routines:$botId") { receiveRoutines(botId) }
private suspend fun AppStore.receiveRoutines(botId: String) {
    val active = ready()
    val response = active.call("routines", body("botId" to botId))
    val listing = WireJson.decodeFromJsonElement<RoutineListing>(response)
    mutableState.update { it.copy(routines = it.routines + (botId to listing)) }
}
fun AppStore.saveRoutine(botId: String, draft: RoutineDraft, saved: (Routine) -> Unit) = action("routines:$botId") {
    val active = ready()
    val response = active.call("saveRoutine", draft.body(botId))
    val routine = WireJson.decodeFromJsonElement<Routine>(response.jsonObject.getValue("routine"))
    receiveRoutines(botId)
    saved(routine)
}
fun AppStore.routineAction(botId: String, id: String, method: String, enabled: Boolean? = null, done: () -> Unit = {}) = action("routines:$botId") {
    require(method in listOf("setRoutineEnabled", "deleteRoutine", "runRoutine"))
    val active = ready()
    active.call(method, buildJsonObject { put("botId", botId); put("id", id); enabled?.let { put("enabled", it) } })
    receiveRoutines(botId)
    done()
}
/** Drops a follow-up of the bot's that hasn't happened yet. */
fun AppStore.cancelFollowUp(botId: String, id: String) = action("routines:$botId") {
    ready().call("cancelFollowUp", body("botId" to botId, "id" to id))
    receiveRoutines(botId)
}
/** Runs a failed routine run's work again, from its notice; the notice's update drops the button. */
fun AppStore.retryRoutineRun(entry: Entry) = action("retry:" + entry.id) {
    val runId = requireNotNull(entry.data.text("runId")) { "This run can't be retried." }
    ready().call("retryRoutineRun", body("botId" to entry.botId, "runId" to runId))
}
/** Queries belong to the account runtime as well as their screen; retiring either cancels them. */
internal suspend fun AppStore.hostQuery(method: String, payload: JsonObject, timeoutMillis: Long = 20_000,
    expectedGeneration: Int = state.value.generation): JsonElement {
    val request = contextScope.async {
        check(state.value.generation == expectedGeneration) { "The active account changed." }
        val active = ready()
        check(state.value.generation == expectedGeneration) { "The active account changed." }
        active.call(method, payload, timeoutMillis = timeoutMillis)
    }
    try { return request.await() } finally { request.cancel() }
}
/**
 * [loginProfile]: the login profile to list them for; null for the default login. The computer answers with the list it
 * kept when it has one; [refresh] waits for a new one. [botId] asks for the permission modes of one saved bot
 * (Antigravity's Turbo), which the computer only offers where that bot is eligible. A reply with that mode is not
 * kept in [AppState.modelLists]: those lists belong to an agent login, not a bot. An older host's shared reply still is.
 */
suspend fun AppStore.agentModels(backend: String, loginProfile: String?, refresh: Boolean = false, botId: String? = null): AgentModels {
    val request = body("backend" to backend, "loginProfile" to loginProfile, "botId" to botId)
        .let { if (refresh) JsonObject(it + ("refresh" to JsonPrimitive(true))) else it }
    val models = WireJson.decodeFromJsonElement<AgentModels>(hostQuery("agentModels", request, timeoutMillis = 300_000))
    // A host before bot-scoped lists ignores `botId`; its answer is the shared list and belongs in the cache. Only
    // Antigravity's has Turbo, under the id of a mode that never asks; another agent's bot-scoped list is its shared one.
    val turbo = backend == "antigravity" && models.modes?.any { it.id == "bypassPermissions" } == true
    if (botId == null || !turbo) keepModels(backend, loginProfile, models)
    return models
}
/** The `models` events: a list the computer read that differs from the one it kept. */
internal fun AppStore.receiveModels(events: List<MirrorEvent>) {
    for (event in events.filterIsInstance<MirrorEvent.Models>()) keepModels(event.backend, event.loginProfile, event.models)
}
private fun AppStore.keepModels(backend: String, loginProfile: String?, models: AgentModels) =
    mutableState.update { it.copy(modelLists = it.modelLists + (modelListKey(backend, loginProfile) to models)) }
/** Where [AppState.modelLists] keeps an agent login's list. */
internal fun modelListKey(backend: String, loginProfile: String?) = "$backend/${loginProfile.orEmpty()}"
/** A forced usage read that returns when it's done, for pull to refresh. */
suspend fun AppStore.reloadUsage() { refreshUsage(true); actions["usage"]?.join() }
fun AppStore.refreshUsage(force: Boolean = true) = action("usage") {
    val active = ready()
    // The host answers within a minute: an agent that reads slower lands through its events.
    landUsage(active.call("usage", buildJsonObject { put("refresh", force) }, timeoutMillis = 75_000).jsonObject)
}
/** Whether this computer lists one agent's limits. */
fun AppStore.setUsageShown(id: String, shown: Boolean) = action("usageShown.$id") {
    landUsage(ready().call("setUsageShown", buildJsonObject { put("id", id); put("shown", shown) }).jsonObject)
}
/**
 * The order this computer lists its agents in, back once the host has answered. A host older than this refuses the call:
 * the error shows and the order stays. Drops while one is on its way replace each other, so only the last goes out next.
 */
suspend fun AppStore.setUsageOrder(ids: List<String>) {
    usageOrders.trySend(ids)
    action("usageOrder") {
        usageOrders.sendEach { order -> landUsage(ready().call("setUsageOrder", buildJsonObject { putJsonArray("ids") { order.forEach(::add) } }).jsonObject) }
    }
    actions["usageOrder"]?.join()
}
/** Hands over what waits in this conflated channel, one at a time, until nothing does. */
internal suspend fun <T : Any> Channel<T>.sendEach(deliver: suspend (T) -> Unit) {
    while (true) deliver(tryReceive().getOrNull() ?: return)
}
private suspend fun AppStore.landUsage(response: JsonObject) {
    UsageReport.decode(response)
    withContext(Dispatchers.IO) { requireNotNull(database).apply(MirrorEvent.Usage(response)) }
    refresh()
    usageRead(this)
}
suspend fun AppStore.selectWorkspace(path: String): String {
    return hostQuery("selectWorkspace", body("path" to path)).jsonObject["path"]?.jsonPrimitive?.content
        ?: error("Missing selected folder")
}

suspend fun AppStore.listDirs(path: String?): DirListing {
    val response = hostQuery("listDirs", body("path" to path))
    return WireJson.decodeFromJsonElement(response)
}
suspend fun AppStore.routineSchedule(triggers: List<JsonObject>, zone: String): RoutineSchedulePreview {
    val response = hostQuery("routineSchedule", buildJsonObject { put("triggers", JsonArray(triggers)); put("timeZone", zone) })
    return WireJson.decodeFromJsonElement(response)
}
suspend fun AppStore.routineSchedule(draft: RoutineScheduleDraft): RoutineSchedulePreview {
    val response = hostQuery("routineSchedule", buildJsonObject { put("draft", WireJson.encodeToJsonElement(draft)) })
    return WireJson.decodeFromJsonElement(response)
}
suspend fun AppStore.routineWebhook(botId: String, id: String, rotate: Boolean = false): RoutineWebhook {
    val response = hostQuery("routineWebhook", buildJsonObject { put("botId", botId); put("id", id); put("rotate", rotate) })
    return WireJson.decodeFromJsonElement(response)
}

/**
 * Saves the order the user moved bots into (the host syncs it to every device); one the host already has sends nothing. Of the moves
 * made while one is on its way, the last goes out next, as with [setUsageOrder]. [refused]: the host doesn't have this one. [send] tells the host.
 */
internal fun AppStore.reorder(ids: List<String>, refused: () -> Unit, send: suspend (List<String>) -> Unit = { sendOrder(it) }) {
    if ("reorder" !in state.value.busy && ids == roster(state.value.bots).map(Bot::id)) return
    rosterOrders.trySend(ids to refused)
    action("reorder") {
        rosterOrders.sendEach { (order, refused) ->
            try { send(order) }
            catch (error: CancellationException) { throw error }
            catch (error: Exception) { refused(); showError(error) }
        }
    }
}

private suspend fun AppStore.sendOrder(ids: List<String>) =
    receiveReply(callHost("reorderBots", buildJsonObject { putJsonArray("ids") { ids.forEach(::add) } }))

/** Whether a bot with a new message moves to the top of this computer's roster (iOS `autoOrder`); missing from older hosts. */
internal fun autoOrder(hello: JsonObject?): Boolean? = hello?.get("autoOrder")?.jsonPrimitive?.booleanOrNull

/** The user's name for this computer, empty for its hostname (iOS `setComputerName`); its `name` event shows it. */
internal fun AppStore.setComputerName(name: String) = command("setComputerName", buildJsonObject { put("name", name) }, "computerName")

/** Whether the user names this computer here: a cloud computer is named in Codync Cloud (iOS `canRename`). */
internal fun canRename(state: AppState): Boolean {
    val hello = state.hello ?: return false
    return state.hostSupported && state.connection is LinkState.Ready && hello.text("device") != "cloud"
}

/** Turns automatic roster order on or off, shown at once and put back if the computer refuses (iOS `setAutoOrder`). */
internal fun AppStore.setAutoOrder(on: Boolean) {
    showAutoOrder(on)
    command("setAutoOrder", buildJsonObject { put("enabled", on) }, "autoOrder", onFailure = { showAutoOrder(!on) })
}

/** The automatic order switch as the computer has it: switched here, or its `autoOrder` event (switched from another device). */
internal fun AppStore.showAutoOrder(on: Boolean) =
    mutableState.update { state -> state.hello?.let { state.copy(hello = JsonObject(it + ("autoOrder" to JsonPrimitive(on)))) } ?: state }

/** The browser this computer's bots can get (iOS `hello.browser`); missing from older hosts, which have none. */
internal fun browserState(hello: JsonObject?): BrowserState? = BrowserState.decode(hello?.get("browser"))

internal fun AppStore.showBrowser(browser: BrowserState) = mutableState.update { state ->
    state.hello?.let { state.copy(hello = JsonObject(it + ("browser" to WireJson.encodeToJsonElement(BrowserState.serializer(), browser)))) } ?: state
}

internal fun AppStore.setBrowserReminders(id: String, on: Boolean) = command("browserPreferences",
    buildJsonObject { put("botId", id); put("reminders", on) }, "browserReminders:$id")

internal fun AppStore.setBrowserIdle(minutes: Int) = command("browserPreferences",
    buildJsonObject { put("idleMinutes", minutes) }, "browserIdle")

/** Tries the browser's download again. */
internal fun AppStore.installBrowser() = command("browserInstall")

/** Deletes what [bot] kept in its browser: sign-ins, cookies, downloads. */
internal fun AppStore.deleteBrowserData(bot: Bot) = command("browserDeleteData", body("botId" to bot.id), "browserData:" + bot.id)

/** The tabs chat or thread [id] has open in its bot's browser. */
internal fun AppState.openBrowser(id: String): BrowserState.Open? = browserState(hello)?.open?.firstOrNull { it.botId == id }

/** Opens [botId]'s browser for the user, who has it from the start, then [done] with whether it did. */
internal fun AppStore.startBrowser(botId: String, done: (Boolean) -> Unit) = action("browserOpen:$botId") {
    try {
        val reply = callHost("browserOpen", buildJsonObject {
            put("botId", botId)
            put("leased", true)
            (browserGrants[botId] ?: interruptedBrowsers[botId])?.takeIf { it.isNotEmpty() }?.let { put("lease", it) }
        }, 60_000)
        interruptedBrowsers.remove(botId)
        browserGrants[botId] = reply.jsonObject["lease"]?.jsonPrimitive?.content.orEmpty()
    }
    catch (cancelled: CancellationException) { throw cancelled }
    catch (failure: Exception) { done(false); throw failure }
    done(true)
}

/** The user takes the browser over in chat or thread [id], or gives it back. */
internal fun AppStore.controlBrowser(id: String, take: Boolean, instance: String? = null) {
    val active = channel?.takeIf { it.state.value is LinkState.Ready } ?: return
    if (id in browserTaking) {
        if (!take) browserLeaving.add(id)
        return
    }
    val grant = browserGrants[id]
    if (take != (grant == null)) return
    browserTaking.add(id)
    val started = action("browserControl:$id:$take") {
        try {
            val reply = active.call("browserControl", buildJsonObject {
                put("botId", id)
                put("take", take)
                instance?.let { put("instance", it) }
                (grant ?: interruptedBrowsers[id])?.takeIf { it.isNotEmpty() }?.let { put("lease", it) }
            }, 20_000)
            interruptedBrowsers.remove(id)
            if (take) browserGrants[id] = reply.jsonObject["lease"]?.jsonPrimitive?.content.orEmpty()
            else browserGrants.remove(id)
        } finally {
            browserTaking.remove(id)
            if (browserLeaving.remove(id) && take && id in browserGrants) controlBrowser(id, false)
        }
    }
    if (!started) browserTaking.remove(id)
}

internal fun AppStore.stopBrowser(id: String, rows: List<BrowserState.Open>) = command("browserStop", buildJsonObject {
    put("botId", id)
    if (rows.firstOrNull()?.instance != null) putJsonObject("instances") {
        for (row in rows) put(row.botId, row.instance.orEmpty())
    }
}, "browserStop:$id")

internal fun AppStore.closeBrowserTab(id: String, instance: String, tab: String, refresh: () -> Unit) =
    command("browserCloseTab", body("botId" to id, "instance" to instance, "tab" to tab), "browserCloseTab:$id", onSuccess = refresh)

/** *Show bot threads' status* as this computer keeps it for the account (iOS `hello.botThreadStatus`); missing from older hosts. */
internal fun botThreadStatus(hello: JsonObject?): Boolean? = hello?.get("botThreadStatus")?.jsonPrimitive?.booleanOrNull

/** Whether this computer's bot-started threads show their status marks (iOS `showsBotThreadStatus`): its switch, always on an
 *  older host, which has none and hides nothing; before its hello, as the mirror last kept it ([cached]), else hidden. */
internal fun showsBotThreadStatus(hello: JsonObject?, cached: Boolean? = null): Boolean = knownBotThreadStatus(hello, cached) ?: false

/** *Show bot threads' status* as far as known: [showsBotThreadStatus]'s answer, null while neither the hello nor the mirror's copy says. */
private fun knownBotThreadStatus(hello: JsonObject?, cached: Boolean?): Boolean? = hello?.let { botThreadStatus(it) ?: true } ?: cached

/** [showsBotThreadStatus] for this computer: its hello's, or the mirror's copy until one comes, so the Threads list opens in its last order. */
internal val AppState.showsBotThreadStatus: Boolean get() = knownBotThreadStatus ?: false

/** This computer's switch as far as known, which the mirror keeps (iOS `knownBotThreadStatus`): null while unknown. */
internal val AppState.knownBotThreadStatus: Boolean? get() = knownBotThreadStatus(hello, cachedBotThreadStatus)

/** Turns *Show bot threads' status* on or off for every device of the account, shown at once and put back if the computer refuses. */
internal fun AppStore.setBotThreadStatus(on: Boolean) {
    val was = botThreadStatus(state.value.hello) ?: return
    if (was == on) return
    showBotThreadStatus(on)
    command("setBotThreadStatus", buildJsonObject { put("enabled", on) }, "botThreadStatus", onFailure = { showBotThreadStatus(was) })
}

/** The switch as the computer has it: switched here, or its `botThreadStatus` event (switched from another device). */
internal fun AppStore.showBotThreadStatus(on: Boolean) = mutableState.update { it.withBotThreadStatus(on) }

/** This state with the computer's *Show bot threads' status* at [on]; unchanged before its `hello`. */
internal fun AppState.withBotThreadStatus(on: Boolean): AppState =
    hello?.let { copy(hello = JsonObject(it + ("botThreadStatus" to JsonPrimitive(on)))) } ?: this

/** *Resend when the limit resets* as this computer keeps it (iOS `hello.autoResend`): a turn every agent rests for goes out
 *  again once the first resets. Missing from older hosts. */
internal fun autoResend(hello: JsonObject?): Boolean? = hello?.get("autoResend")?.jsonPrimitive?.booleanOrNull

/** Turns *Resend when the limit resets* on or off for the computer, shown at once and put back if the computer refuses. */
internal fun AppStore.setAutoResend(on: Boolean) {
    val was = autoResend(state.value.hello) ?: return
    if (was == on) return
    showAutoResend(on)
    command("setAutoResend", buildJsonObject { put("enabled", on) }, "autoResend", onFailure = { showAutoResend(was) })
}

/** The switch as the computer has it: switched here, or its `autoResend` event (switched from another device). */
internal fun AppStore.showAutoResend(on: Boolean) = mutableState.update { it.withAutoResend(on) }

/** This state with the computer's *Resend when the limit resets* at [on]; unchanged before its `hello`. */
internal fun AppState.withAutoResend(on: Boolean): AppState =
    hello?.let { copy(hello = JsonObject(it + ("autoResend" to JsonPrimitive(on)))) } ?: this

/** How many days after a thread last finished the computer deletes it, 0 for never (iOS `threadKeepDays`); missing from older hosts. */
internal fun threadKeepDays(hello: JsonObject?): Int? = hello?.get("threadKeepDays")?.jsonPrimitive?.intOrNull

/** The choices of Delete old threads: never or after so many days, with a number the computer has that they don't. */
internal fun threadKeepChoices(days: Int): List<Pair<Int, String>> =
    (listOf(0, 7, 30, 90) + days).distinct().sorted().map { it to if (it == 0) "Keep forever" else "After $it days" }

/** Sets how long the computer keeps ended threads, shown at once and put back if the computer refuses (iOS `setThreadKeepDays`). */
internal fun AppStore.setThreadKeepDays(days: Int) {
    val was = threadKeepDays(state.value.hello) ?: return
    if (was == days) return
    showThreadKeepDays(days)
    command("setThreadKeepDays", buildJsonObject { put("days", days) }, "threadKeepDays", onFailure = { showThreadKeepDays(was) })
}

/** Delete old threads as chosen here. A new choice may have deleted older threads, so they're read again. */
internal fun AppStore.showThreadKeepDays(days: Int) = mutableState.update { it.withThreadKeepDays(days) }

/** The computer's `threadKeepDays` event: sent once it deleted threads, the choice the same or not. */
internal fun AppStore.heardThreadKeepDays(days: Int) = mutableState.update { it.heardThreadKeepDays(days) }

internal fun AppState.withThreadKeepDays(days: Int): AppState {
    val hello = hello ?: return this
    return if (threadKeepDays(hello) == days) this
    else copy(hello = JsonObject(hello + ("threadKeepDays" to JsonPrimitive(days)))).droppingOlderThreads()
}

internal fun AppState.heardThreadKeepDays(days: Int): AppState = withThreadKeepDays(days).droppingOlderThreads()

/** Whether the bot's harness keeps its own memory on beside Codync's (iOS `setHarnessMemory`). */
internal fun AppStore.setHarnessMemory(bot: Bot, on: Boolean) =
    command("updateBot", buildJsonObject { put("id", bot.id); put("harnessMemory", on) }, "memory:" + bot.id)

/** One of the bot's memory settings (iOS `setMemorySetting`): `codyncMemory`, `rememberPerson`, `dreamAgent` (null: the
 * bot's own), `dreamModelRule`, `dreamModels` (the whole map), `dreamIdleMinutes` or `dreamBatch`. */
internal fun AppStore.setMemorySetting(bot: Bot, key: String, value: JsonElement) =
    command("updateBot", buildJsonObject { put("id", bot.id); put(key, value) }, "memory:" + bot.id)

/** Whether the bot uses what all the user's bots share (iOS `setSharedMemory`). */
internal fun AppStore.setSharedMemory(bot: Bot, shared: Boolean) =
    command("updateBot", buildJsonObject { put("id", bot.id); put("sharedMemory", shared) }, "memory:" + bot.id)
