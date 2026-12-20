package com.codync.android

import java.io.IOException
import java.util.UUID
import com.codync.android.core.*
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.json.*

// Pairing, the encrypted link to the computer and the mirror's event stream.

fun AppStore.setRoute(route: ConnectionRoute) = action("route") {
    changeComputer { it.copy(route = route) }
    reconnect().join()
}

/** The computer's badge color, picked on this phone (an `AvatarPalette` id). */
fun AppStore.setColor(color: String) = action("color") { changeComputer { it.copy(color = color) } }

fun AppStore.clearError() { mutableState.update { it.copy(error = null) } }

/**
 * Changes this computer's latest copy, saved and then shown, one change at a time: a switch flipped
 * while a link's `hello` runs isn't undone by the copy that link saves.
 */
internal suspend fun AppStore.changeComputer(change: (Computer) -> Computer): Computer = computerChanges.withLock {
    val changed = change(state.value.computer)
    save(changed)
    changed
}

/**
 * Drop the link and dial again at once (iOS `restartStream`), not after the backoff. It runs in the
 * account's scope, so a caller that goes away can't leave the link down.
 */
fun AppStore.reconnect(): Job = contextScope.launch { connectionJob?.cancelAndJoin(); connect() }

/** The computer's current roster, asked for outright (a link to a bot this phone hasn't seen yet). */
internal suspend fun AppStore.loadRoster() {
    val bots = HostClient.bots(ready())
    withContext(Dispatchers.IO) { requireNotNull(database).receive(bots) }
    refresh()
}

/** A pull to refresh in a chat: reconnect, and hold until the link is back or has failed (the header says why). */
suspend fun AppStore.refreshConnection() {
    reconnect().join()
    withTimeoutOrNull(20_000) { state.first { it.actualConnection !is LinkState.Connecting } }
}

/** Waits until the app is in front, still on account [generation], and the computer is reachable. */
internal suspend fun AppStore.awaitReachable(generation: Int) {
    combine(foregroundState, state) { visible, current ->
        visible && current.generation == generation && current.actualConnection is LinkState.Ready
    }.first { it }
}

/** The app is in front and the computer is reachable right now. */
internal val AppStore.reachable: Boolean get() = foregroundState.value && state.value.actualConnection is LinkState.Ready

fun AppStore.setForeground(active: Boolean) {
    foreground = active
    foregroundState.value = active
    if (active && !state.value.loading) {
        connect()
        acknowledgeVisible()
    }
    if (!active && !transportRequired) {
        connectionJob?.cancel()
        graceJob?.cancel()
        channel?.close()
    }
}

fun AppStore.connect() {
    if (connectionJob?.isActive == true || !transportRequired) return
    val previous = connectionJob
    connectionJob = contextScope.launch {
        previous?.cancelAndJoin()
        var backoff = 1_000L
        var reportedRefusal: VersionRefusal? = null
        while (transportRequired) {
            var connected: EncryptedChannel? = null
            try {
                // Keep showing the update notice while rechecking whether the computer (or cloud computer) finished updating.
                if ((state.value.connection as? LinkState.Failed)?.refusal == null) showConnection(LinkState.Connecting)
                val identity = withContext(Dispatchers.IO) { local.identity() }
                val target = state.value.computer
                // With no relay, a changed address can only be found on the network.
                val found = if (target.cloud == null) LocalDiscovery.urls(application, target.id).filter { it !in target.urls } else emptyList()
                val active = HostConnector.connect(target, identity, BuildConfig.VERSION_NAME, found)
                if (found.isNotEmpty()) Analytics.capture(AnalyticsEvent.ComputerFoundOnNetwork)
                connected = active
                channel = active
                coroutineScope {
                    launch {
                        active.mailbox.collect { event ->
                            val nonce = event["nonce"]?.jsonPrimitive?.content ?: return@collect
                            val send = state.value.pending.firstOrNull { it.nonce == nonce } ?: return@collect
                            val status = if (event["t"]?.jsonPrimitive?.content == "mbox.delivered") SendStatus.Delivering else SendStatus.Failed
                            savePending(send.copy(status = status))
                        }
                    }
                    launch {
                        active.state.collectLatest { link ->
                            val connectionEpoch = if (link is LinkState.Ready) {
                                withContext(Dispatchers.IO) { requireNotNull(database).beginIconConnection() }
                            } else null
                            showConnection(link, connectionEpoch)
                            if (link is LinkState.ComputerOffline) {
                                reconcileMailbox(active)
                            }
                            if (link is LinkState.Ready) {
                                reportedRefusal = null
                                val fromHost = HostClient.hello(active, state.value.computer)
                                val hello = active.call("hello").jsonObject
                                // This phone's picks (color, route, push) may have changed during those calls.
                                changeComputer { current -> if (current.id == fromHost.id) fromHost.keepingDevicePicks(current) else current }
                                adoptHello(active, hello, requireNotNull(connectionEpoch))
                                refresh()
                                backoff = 1_000
                                reconcileMailbox(active)
                                acknowledgeVisible()
                                syncPush()
                                while (isActive) {
                                    if (state.value.mismatch != null) { awaitUpdate(active); continue }
                                    try {
                                        consumeEvents(link, active::events)
                                    } catch (_: Resync) { /* The cursor remains the last committed event. */ }
                                }
                            }
                        }
                    }
                    throw (active.state.first { it is LinkState.Failed } as LinkState.Failed).error
                }
            } catch (error: CancellationException) { throw error }
            catch (error: Exception) {
                if (BuildConfig.DEBUG) android.util.Log.d("CodyncSync", "Sync failed: ${error.javaClass.simpleName}")
                if (error is SecurityException || error is HostError && error.status == 403) resetArtifacts()
                showConnection(LinkState.Failed.of(error))
                if (error is VersionRefused && error.refusal != reportedRefusal) {
                    reportedRefusal = error.refusal
                    Analytics.capture(AnalyticsEvent.ChannelVersionRefused.of(error.refusal))
                }
                if (error is SecurityException || (error is HostError && error !is VersionRefused && error.isTerminal)) return@launch
            } finally {
                connected?.close()
                if (channel === connected) channel = null
            }
            delay(backoff)
            backoff = minOf(backoff * 2, 30_000)
        }
    }
}

/** What the conversation held was synced under: the host's store schema, or its version before it sent one. */
internal fun conversationStamp(hello: JsonObject): String = hello.text("schema")?.let { "schema $it" } ?: hello.text("version").orEmpty()

/** A new link's hello: the mirror lets go of what another host database or store schema left, and holds the current bots. */
private suspend fun AppStore.adoptHello(active: EncryptedChannel, hello: JsonObject, iconEpoch: Long) {
    val mirror = requireNotNull(database)
    val hostVersion = hello.text("version")
    val versions = BuildConfig.VERSION_NAME + "/" + hostVersion.orEmpty()
    commitMirrorUpdate {
        val (dropped, otherHost) = withContext(Dispatchers.IO) {
            val changed = mirror.setStamp(requireNotNull(hello.text("hostId")), conversationStamp(hello), hostVersion)
            changed to mirror.tookReset()
        }
        if (dropped) {
            resetArtifacts()
            resetThreadHistoryIfNeeded()
        }
        if (otherHost) mutableState.update { it.forgettingOlderThreads() }
    }
    withContext(Dispatchers.IO) {
        mirror.applyIconReply(MirrorEvent.Icons(hello["icons"]?.let(::decodeCustomIcons).orEmpty(),
            hello["iconsRevision"]?.jsonPrimitive?.longOrNull ?: 0), iconEpoch)
    }
    noteHello(hello)
    // The event catch-up is ordered by revision; bot revisions can follow hundreds of historical entries. Load the
    // current roster without moving the event cursor before consuming that stream. After an app or host update
    // the bots held are read again; the conversation stays.
    if (state.value.bots.isEmpty() || withContext(Dispatchers.IO) { mirror.rosterStale(versions) }) {
        val roster = HostClient.bots(active)
        if (BuildConfig.DEBUG) android.util.Log.d("CodyncSync", "Roster: ${roster.size} bots")
        withContext(Dispatchers.IO) { mirror.receiveRoster(roster, versions) }
    }
    mutableState.update { it.copy(rosterLoaded = true) }
}

internal suspend fun AppStore.consumeEvents(link: LinkState.Ready? = null, events: (Long) -> Flow<JsonObject>) {
    // A history reply after subscribing can be newer than a healthy stream's opening hello.
    val checkpoint = withContext(Dispatchers.IO) { requireNotNull(database).checkpoint() }
    val knownThreadRevision = state.value.threadRevisionForHello
    var hostId: String? = null
    try {
        collectMirrorEvents(events(checkpoint.since), ::decode, caughtUp = {
            val stream = UUID.randomUUID()
            historyLink = link
            mutableState.update { it.copy(historyStream = stream, historyHostId = hostId) }
        }, apply = { batch ->
            batch.filterIsInstance<MirrorEvent.Hello>().lastOrNull()?.let { hostId = it.hostId }
            applyEventBatch(batch, checkpoint.historyRevision, knownThreadRevision)
        })
    } finally {
        historyLink = null
        mutableState.update { it.copy(historyStream = null, historyHostId = null) }
    }
}

private suspend fun AppStore.applyEventBatch(batch: List<MirrorEvent>, knownHistoryRevision: Long, knownThreadRevision: Long): Boolean {
    val rewound = applyMirrorBatch(batch, knownHistoryRevision, knownThreadRevision)
    forgetSeenThreads(batch)
    // A reset emptied the roster. Check whether the open chat still exists before publishing it.
    if (rewound && state.value.selectedBot != null) loadRoster() else refresh()
    receiveArtifacts(batch, capture = if (state.value.historyStream == null) Analytics::capture else null)
    receiveNetwork(batch)
    receiveBotComputers(batch)
    receiveSetups(batch)
    receiveModels(batch)
    receiveThreads(batch)
    batch.filterIsInstance<MirrorEvent.Name>().lastOrNull()?.let { setHostName(it.name) }
    batch.filterIsInstance<MirrorEvent.AutoOrder>().lastOrNull()?.let { showAutoOrder(it.enabled) }
    batch.filterIsInstance<MirrorEvent.BotThreadStatus>().lastOrNull()?.let { showBotThreadStatus(it.enabled) }
    batch.filterIsInstance<MirrorEvent.AutoResend>().lastOrNull()?.let { showAutoResend(it.enabled) }
    batch.filterIsInstance<MirrorEvent.ThreadKeepDays>().lastOrNull()?.let { heardThreadKeepDays(it.days) }
    receiveWorkflows(batch)
    hearCalls(batch)
    acknowledgeVisible(readAfter(batch, reading))
    readChats(batch, NotificationDisplay.alertKinds(application, local.referenceId, id)).forEach { NotificationDisplay.cancelAlert(application, local.referenceId, id, it) }
    return rewound
}

internal suspend fun AppStore.applyMirrorBatch(
    batch: List<MirrorEvent>,
    knownHistoryRevision: Long? = null,
    knownThreadRevision: Long? = null,
    capture: (AnalyticsEvent) -> Unit = { Analytics.capture(it) },
): Boolean = commitMirrorUpdate {
    val (reset, startedOver) = withContext(Dispatchers.IO) {
        requireNotNull(database).run { apply(batch, knownHistoryRevision) to tookReset() }
    }
    val rewound = reset != MirrorReset.None
    if (reset == MirrorReset.ChatPageRestore) capture(AnalyticsEvent.ChatPageRestoreReset)
    if (startedOver) mutableState.update { it.forgettingOlderThreads() }
    val hello = batch.filterIsInstance<MirrorEvent.Hello>().lastOrNull()
    if (rewound || hello != null && state.value.artifacts.details.values.any { it.rev > hello.rev }) resetArtifacts()
    if (rewound || hello != null) resetThreadHistoryIfNeeded(if (rewound) null else hello?.rev, knownThreadRevision, capture)
    rewound
}

// Publish the reset epoch even if the link is cancelled while SQLite commits the reset.
private suspend fun <T> AppStore.commitMirrorUpdate(commit: suspend () -> T): T = historyChanges.withLock {
    currentCoroutineContext().ensureActive()
    withContext(NonCancellable) { commit() }
}

/** Drain available catch-up in bounded transactions, without delaying a lone live event. */
internal suspend fun collectMirrorEvents(
    events: Flow<JsonObject>,
    decode: suspend (JsonObject) -> MirrorEvent?,
    caughtUp: () -> Unit = {},
    apply: suspend (List<MirrorEvent>) -> Boolean,
): Unit = coroutineScope {
    val source = events.produceIn(this)
    var catchUpLeft: Long? = null
    try {
        while (isActive) {
            val batch = mutableListOf<MirrorEvent>()
            var next: JsonObject? = source.receiveCatching().getOrThrow()
            var resync = false
            while (next != null && batch.size < 64) {
                // Count wire events, even those this client does not apply.
                catchUpLeft = catchUpLeft?.let { (it - 1).coerceAtLeast(0) }
                when (val event = decode(next)) {
                    null -> {}
                    MirrorEvent.Resync -> { resync = true; break }
                    is MirrorEvent.Hello -> {
                        catchUpLeft = next["catchUp"]?.jsonPrimitive?.longOrNull ?: 0L
                        batch.add(event)
                        break
                    }
                    else -> batch.add(event)
                }
                next = if (batch.size < 64) source.tryReceive().getOrNull() else null
            }
            val rewound = apply(batch)
            if (rewound || resync) return@coroutineScope
            if (catchUpLeft == 0L) {
                caughtUp()
                catchUpLeft = null
            }
        }
    } finally { source.cancel() }
    throw IOException("The event subscription ended.")
}

/** What an event this app can't decode leads to, as on iOS: never skip data unread while fetching everything again can help. */
internal enum class Undecodable { Rewind, AwaitUpdate, Skip }

internal fun undecodable(alreadyRewound: Boolean, hostNewer: Boolean): Undecodable = when {
    !alreadyRewound -> Undecodable.Rewind
    // A newer host this app can't follow: stop syncing until one side updates.
    hostNewer -> Undecodable.AwaitUpdate
    else -> Undecodable.Skip
}

/** An event, or null when it can't be read and is passed over; a rewind or a wait restarts the stream. */
private suspend fun AppStore.decode(event: JsonObject): MirrorEvent? {
    try { return MirrorEvent.decode(event) }
    catch (error: Exception) {
        if (BuildConfig.DEBUG) android.util.Log.d("CodyncSync", "Undecodable event: ${error.javaClass.simpleName}")
        val version = state.value.hello?.text("version").orEmpty()
        when (undecodable(rewoundFor == version, AppVersion.isBelow(BuildConfig.VERSION_NAME, version))) {
            Undecodable.Rewind -> {
                rewoundFor = version
                withContext(Dispatchers.IO) { requireNotNull(database).rewind() }
                throw Resync()
            }
            Undecodable.AwaitUpdate -> { mutableState.update { it.copy(unreadable = true) }; throw Resync() }
            Undecodable.Skip -> { mutableState.update { it.copy(unreadable = true) }; return null }
        }
    }
}

/**
 * Reached, but nothing to sync until one side updates: ask again every 30 s (a host update restarts
 * the link anyway), every 5 s while an update this phone asked for runs, so the card goes soon.
 */
private suspend fun AppStore.awaitUpdate(active: EncryptedChannel) {
    delay(if (state.value.hostUpdate.updating(System.currentTimeMillis())) 5_000 else 30_000)
    noteHello(active.call("hello").jsonObject)
}

/** A different host version may read fine: forget that its data was unreadable and any update asked of the old one (iOS `noteHostVersion`). */
private fun AppStore.noteHello(hello: JsonObject) {
    val was = state.value
    mutableState.update {
        val same = it.hello?.text("version") == hello.text("version")
        // Its older threads are read again from this hello's computer.
        it.copy(hello = hello, unreadable = it.unreadable && same, hostUpdate = it.hostUpdate.takeIf { same }).droppingOlderThreads()
    }
    // The Threads list opened sorted by another switch than the computer's: it moves now.
    if (was.hello == null) {
        ThreadListMove.status(was.showsBotThreadStatus, was.cachedBotThreadStatus, showsBotThreadStatus(hello))?.let { Analytics.capture(AnalyticsEvent.ThreadListMovedOnOpen(it)) }
    }
    val offered = hello["workflows"]?.jsonPrimitive?.booleanOrNull == true
    if (!offered) {
        mutableState.update { it.copy(workflows = emptyList(), workflow = null, workflowsSupported = true) }
        return
    }
    contextScope.launch {
        try { refreshWorkflows() }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Exception) { }
    }
}

/** The computer could join an account, so a signed-in phone may offer to add it (iOS `Hello.canJoinAccount`). */
internal fun canJoinAccount(hello: JsonObject?): Boolean = hello?.get("canJoinAccount")?.jsonPrimitive?.booleanOrNull == true

/** Whether this phone can offer to add a computer it reaches to its account (iOS `AccountStore.canAddToAccount`). */
internal fun canAddToAccount(signedIn: Boolean, state: AppState): Boolean =
    signedIn && state.connection is LinkState.Ready && canJoinAccount(state.hello)

private fun AppStore.showConnection(link: LinkState, connectionEpoch: Long? = null) {
    mutableState.update { it.copy(actualConnection = link, connectionEpoch = connectionEpoch ?: it.connectionEpoch) }
    val immediate = link is LinkState.Ready || link is LinkState.Failed && link.isTerminal
    if (immediate) {
        graceJob?.cancel()
        mutableState.update { it.copy(connection = link) }
    } else if (graceJob?.isActive != true) {
        val grace = if (state.value.connection is LinkState.Ready) 5_000L else 1_000L
        graceJob = contextScope.launch {
            delay(grace)
            mutableState.update { it.copy(connection = it.actualConnection) }
        }
    }
}

/**
 * What waited on this phone, ready to go with the same nonces, oldest first. With no relay now ([cloud] is null), what a
 * relay held can't be asked about, so it goes too.
 */
internal fun readyToSend(pending: List<PendingSend>, cloud: String?): List<PendingSend> =
    pending.filter { it.status == SendStatus.Held || (it.status == SendStatus.Waiting && cloud == null) }
        .sortedBy { it.createdAt }.map { it.copy(status = SendStatus.Sending) }

/** Delivers [ready] one at a time, leaving out what was taken back while an earlier one was on its way ([stillPending]). */
internal suspend fun deliverInTurn(ready: List<PendingSend>, stillPending: suspend (PendingSend) -> Boolean, deliver: suspend (PendingSend) -> Unit) {
    for (send in ready) if (stillPending(send)) deliver(send)
}

private suspend fun AppStore.reconcileMailbox(active: EncryptedChannel) {
    // What waited on this phone goes now, with the same nonces, also when the computer has joined an account since.
    val cloud = state.value.computer.cloud
    deliverInTurn(readyToSend(state.value.pending, cloud), { send ->
        refresh() // A take-back may have reached the database and not yet the state.
        state.value.pending.any { it.nonce == send.nonce }
    }) { deliver(it) }
    if (cloud == null) return
    if (active.route != HostRoute.Relay || state.value.pending.none { it.status in listOf(SendStatus.Waiting, SendStatus.Delivering) }) return
    try {
        val response = active.queued()
        val inRelay = response.getValue("items").jsonArray.associate { it.jsonObject.getValue("nonce").jsonPrimitive.content to it.jsonObject.getValue("state").jsonPrimitive.content }
        for (send in state.value.pending.filter { it.status in listOf(SendStatus.Waiting, SendStatus.Delivering) }) {
            savePending(send.copy(status = when (inRelay[send.nonce]) {
                "queued" -> SendStatus.Waiting
                "delivering" -> SendStatus.Delivering
                else -> SendStatus.Failed
            }))
        }
    } catch (error: CancellationException) { throw error }
    catch (_: IOException) { /* Reconcile when the relay connection recovers. */ }
}

/** The host asked for the stream to start over from the mirror's cursor (or the mirror rewound). */
private class Resync : IOException()
