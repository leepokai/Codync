package com.codync.android

import java.io.IOException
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
    val bots = readReportedRoster(ready())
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
                val active = HostConnector.connect(target, identity, BuildConfig.VERSION_NAME, found, lastRoute)
                lastRoute = active.route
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
                            val iconEpoch = if (link is LinkState.Ready) {
                                withContext(Dispatchers.IO) { requireNotNull(database).beginIconConnection() }
                            } else null
                            showConnection(link)
                            if (link is LinkState.ComputerOffline) {
                                reconcileMailbox(active)
                            }
                            if (link is LinkState.Ready) {
                                reportedRefusal = null
                                val hello = active.call("hello").jsonObject
                                val fromHost = HostClient.updatedComputer(hello, state.value.computer)
                                // This phone's picks (color, route, push) may have changed during the call.
                                changeComputer { current -> if (current.id == fromHost.id) fromHost.keepingDevicePicks(current) else current }
                                val rosterOwed = adoptHello(active, hello, requireNotNull(iconEpoch))
                                backoff = 1_000
                                reconcileMailbox(active)
                                acknowledgeVisible()
                                syncPush()
                                coroutineScope {
                                    // A stale roster's long read runs beside the chat catch-up, never ahead of it.
                                    rosterOwed?.let { versions -> launch { readRoster(active, versions) } }
                                    while (isActive) {
                                        if (state.value.mismatch != null) { awaitUpdate(active); continue }
                                        val cursor = withContext(Dispatchers.IO) { requireNotNull(database).revision() }
                                        try {
                                            consumeEvents(active, cursor)
                                        } catch (_: StartedOver) {
                                            // The mirror is back at rev 0: its whole roster first (a bot later in the
                                            // batch is not all of it), then the catch-up from there.
                                            readRoster(active, rosterVersions(hello))
                                        } catch (_: Resync) { /* The cursor remains the last committed event. */ }
                                    }
                                }
                            }
                        }
                    }
                    throw (active.state.first { it is LinkState.Failed } as LinkState.Failed).error
                }
            } catch (error: CancellationException) { throw error }
            catch (error: Exception) {
                if (BuildConfig.DEBUG) android.util.Log.d("CodyncSync", "Sync failed: ${error.javaClass.simpleName}")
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

/**
 * A new link's hello: the mirror lets go of what another host database or store schema left, and holds the current
 * bots. Returns the versions a roster held from before must still be read again under, for the caller to read beside
 * the chat catch-up; null when the roster is current.
 */
private suspend fun AppStore.adoptHello(active: EncryptedChannel, hello: JsonObject, iconEpoch: Long): String? {
    val mirror = requireNotNull(database)
    val hostVersion = hello.text("version")
    val versions = rosterVersions(hello)
    val (dropped, reset) = withContext(Dispatchers.IO) {
        val changed = mirror.setStamp(requireNotNull(hello.text("hostId")), conversationStamp(hello), hostVersion)
        mirror.applyIconReply(MirrorEvent.Icons(hello["icons"]?.let(::decodeCustomIcons).orEmpty(),
            hello["iconsRevision"]?.jsonPrimitive?.longOrNull ?: 0), iconEpoch)
        changed to mirror.tookReset()
    }
    reset?.let { Analytics.capture(AnalyticsEvent.MirrorStartedOver(it, MirrorResetMoment.Connect)) }
    // Dropped chats page their earlier messages again; another host's older threads go.
    mutableState.update { it.copy(historyEnd = if (dropped) emptyMap() else it.historyEnd).let { s -> if (reset != null) s.forgettingOlderThreads() else s } }
    noteHello(hello)
    // The stamp may have emptied the mirror: what it holds now decides, not the bots shown before (#1391).
    refresh()
    // The event catch-up is ordered by revision; bot revisions can follow hundreds of historical entries. With no bot
    // the Bots list shows, load the current roster without moving the event cursor before consuming that stream. After
    // an app or host update the bots held are read again beside the catch-up; the conversation stays.
    when {
        showsNoBots(state.value.bots) -> readRoster(active, versions)
        withContext(Dispatchers.IO) { mirror.rosterStale(versions) } -> return versions
        else -> mutableState.update { it.copy(rosterLoaded = true) }
    }
    return null
}

/** The app and host versions a roster read is held under: an update to either reads it again. */
private fun rosterVersions(hello: JsonObject): String = BuildConfig.VERSION_NAME + "/" + hello.text("version").orEmpty()

/**
 * Whether the Bots list would say "No bots yet" with [bots]: none it lists, hidden ones included (a mirror that kept only
 * conversations between bots shows none either).
 */
internal fun showsNoBots(bots: List<Bot>): Boolean = roster(bots).isEmpty() && hiddenBots(bots).isEmpty()

/** What it has to say is waited for; not of a computer that is offline, turned this phone away, sleeps or needs an update (iOS `BotStore.answers`). */
internal val AppState.answers: Boolean get() = mismatch == null && (connection is LinkState.Ready || connection == LinkState.Connecting && !unanswered)

/** Its bots are on their way for the first time (iOS `BotStore.awaitsBots`). */
internal val AppState.awaitsBots: Boolean get() = answers && !rosterLoaded && showsNoBots(bots)

/** The Bots list says *No bots yet* of this computer. One that doesn't answer isn't noted: nobody can know there (iOS `BotStore.listedEmpty`). */
internal fun AppStore.listedEmpty() { if (state.value.answers) listedEmptyAt = System.currentTimeMillis() }

/** Whether one of [bots] was there when the list [said] that there is none. A minute is for the computer's clock. */
internal fun listedEmptyEarly(said: Long?, bots: List<Bot>): Boolean = said != null && roster(bots).any { it.createdAt < said - 60_000 }

/** The computer's whole roster, read without moving the event cursor (bot writes keep the newer rev), under [versions]. */
private suspend fun AppStore.readRoster(active: EncryptedChannel, versions: String) {
    val roster = readReportedRoster(active)
    if (BuildConfig.DEBUG) android.util.Log.d("CodyncSync", "Roster: ${roster.size} bots")
    withContext(Dispatchers.IO) { requireNotNull(database).receiveRoster(roster, versions) }
    // Its bots first: loaded and none here means that it has none ([awaitsBots]).
    refresh()
    mutableState.update { it.copy(rosterLoaded = true) }
}

/** Drain available catch-up in bounded transactions, without delaying a lone live event. */
private suspend fun AppStore.consumeEvents(active: EncryptedChannel, cursor: Long): Unit = coroutineScope {
    val source = active.events(cursor).produceIn(this)
    try {
        while (isActive) {
            val batch = mutableListOf<MirrorEvent>()
            var next: JsonObject? = source.receiveCatching().getOrThrow()
            var resync = false
            while (next != null && batch.size < 64) {
                when (val event = decode(next)) {
                    null -> {}
                    MirrorEvent.Resync -> { resync = true; break }
                    else -> batch.add(event)
                }
                next = if (batch.size < 64) source.tryReceive().getOrNull() else null
            }
            val startedOver = withContext(Dispatchers.IO) { requireNotNull(database).applyStream(batch) }
            startedOver?.let {
                Analytics.capture(AnalyticsEvent.MirrorStartedOver(it, MirrorResetMoment.Stream))
                mutableState.update { s -> s.forgettingOlderThreads() }
            }
            forgetSeenThreads(batch)
            refresh()
            receiveArtifacts(batch)
            receiveNetwork(batch)
            receiveBotComputers(batch)
            receiveSetups(batch)
            receiveModels(batch)
            receiveThreads(batch)
            batch.filterIsInstance<MirrorEvent.Name>().lastOrNull()?.let { setHostName(it.name) }
            batch.filterIsInstance<MirrorEvent.AutoOrder>().lastOrNull()?.let { showAutoOrder(it.enabled) }
            batch.filterIsInstance<MirrorEvent.Browser>().lastOrNull()?.let { showBrowser(it.state) }
            batch.filterIsInstance<MirrorEvent.BotThreadStatus>().lastOrNull()?.let { showBotThreadStatus(it.enabled) }
            batch.filterIsInstance<MirrorEvent.AutoResend>().lastOrNull()?.let { showAutoResend(it.enabled) }
            batch.filterIsInstance<MirrorEvent.ThreadKeepDays>().lastOrNull()?.let { heardThreadKeepDays(it.days) }
            receiveWorkflows(batch)
            hearCalls(batch)
            acknowledgeVisible(readAfter(batch, reading))
            readChats(batch, NotificationDisplay.alertKinds(application, local.referenceId, id)).forEach { NotificationDisplay.cancelAlert(application, local.referenceId, id, it) }
            // This stream was opened at the old cursor and brings nothing below it: the bots the reset dropped come back
            // only from a stream at rev 0, where `applyStream` left the cursor (#1391).
            if (startedOver != null) throw StartedOver()
            if (resync) throw Resync()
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
        mutableState.update { it.copy(workflows = emptyList(), workflow = WorkflowRoute(), workflowsSupported = true) }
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

/** This computer with [link] as the connection it shows. */
internal fun AppState.showing(link: LinkState): AppState =
    copy(connection = link, unanswered = if (link == LinkState.Connecting) unanswered else link !is LinkState.Ready)

private fun AppStore.showConnection(link: LinkState) {
    mutableState.update { it.copy(actualConnection = link) }
    val immediate = link is LinkState.Ready || link is LinkState.Failed && link.isTerminal
    if (immediate) {
        graceJob?.cancel()
        mutableState.update { it.showing(link) }
    } else if (graceJob?.isActive != true) {
        val grace = if (state.value.connection is LinkState.Ready) 5_000L else 1_000L
        graceJob = contextScope.launch {
            delay(grace)
            mutableState.update { it.showing(it.actualConnection) }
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

/** The mirror started over in the middle of the stream: subscribe again from rev 0. */
private class StartedOver : IOException()
