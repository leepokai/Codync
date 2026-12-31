package com.codync.android

import android.net.Uri
import android.os.Build
import java.io.IOException
import androidx.lifecycle.viewModelScope
import com.codync.android.core.*
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

// Pairing and the links notifications, widgets and other apps open.

/**
 * Pairs with the computer in a `codync://pair` link: scanned or pasted ([PairedVia.Qr]), or opened from outside and agreed to ([PairedVia.Link]).
 * A short code typed from the computer ([Pairing.shortCode]) is turned into its link by the cloud first.
 */
internal fun AccountStore.pair(text: String, via: PairedVia) {
    if (pairingJob?.isActive == true) return
    pairingJob = contextScope.launch {
        state.first { !it.loading }
        mutableState.update { it.copy(pairing = true, error = null) }
        try {
            val link = Pairing.shortCode(text)?.let { code -> (cloud ?: throw PairingStop(PairingCause.ShortCodeNeedsAccount, SIGN_IN_FOR_SHORT_CODE)).pairingLink(code) } ?: text
            val client = cloud
            // Signed out: not over the Codync relay, and only a computer in no account lets it in (iOS `AccountStore.pair`).
            val pairing = Pairing.parse(link, BuildConfig.URL_SCHEME).let { if (client == null && relayHost(it.computer.cloud) == null) it.withoutRelay else it }
            if (pairing.computer.urls.isEmpty() && pairing.computer.cloud == null) throw PairingStop(PairingCause.NoDirectAddress, NO_DIRECT_ADDRESS)
            val old = state.value.computers.firstOrNull { it.id == pairing.computer.id }
            // Turned away as the computer would (iOS: `unauthorized`).
            if (old != null && old.signKey != pairing.computer.signKey) throw SecurityException("This computer's identity changed. Start over before pairing again.")
            val identity = withContext(Dispatchers.IO) { local.identity() }
            mutableState.update { it.copy(pairingCheck = pairing.checkCode(identity)) }
            val certificate = client?.let { accountProof() }
            // Without a claim a computer in no account still lets the phone in and stays out of the account.
            val claim = client?.let { bestEffort("start a claim") { it.createClaim() } }
            val paired = HostConnector.pair(pairing, identity, Build.MODEL.take(100), certificate, claim, BuildConfig.VERSION_NAME)
            // Picked on this phone: pairing again keeps them (iOS `AccountStore.pair`).
            val computer = paired.computer.keepingDevicePicks(old)
            transitions.withLock { addComputer(computer) }
            withContext(Dispatchers.IO) { local.completeSetup() }
            mutableState.update { it.copy(setupComplete = true) }
            Analytics.capture(AnalyticsEvent.ComputerPaired(via, computer.id))
            Analytics.completeOnboarding(OnboardingVia.Paired)
            // The computer signed this account's claim: the account takes it in.
            val signed = paired.claim
            if (claim != null && signed != null) contextScope.launch {
                bestEffort("join the account") { joinAccount(computer.id) { claim to signed } }
            }
        } catch (error: CancellationException) { throw error }
        catch (error: Exception) {
            pairingFailed(error)
        }
        finally { mutableState.update { it.copy(pairing = false, pairingCheck = null) } }
    }
}

/** Records why pairing failed and shows it. */
private fun AccountStore.pairingFailed(error: Exception) {
    val failed = AnalyticsEvent.PairingFailed.of(error)
    Analytics.capture(failed)
    mutableState.update { it.copy(pairingUnreachable = failed.reason == PairingFailure.Unreachable || failed.reason == PairingFailure.Timeout) }
    showError(error)
}

/**
 * A pairing link opened from outside the app (a page, a message, the camera app) pairs only once the user says so (iOS
 * `AccountStore.askToPair`). It asks once the account has loaded: loading another one drops the question.
 */
internal fun AccountStore.askToPair(link: String) {
    linkJob?.cancel()
    linkJob = viewModelScope.launch {
        // Offline, the account may not load in time: the question then stands over the one that is there.
        withTimeoutOrNull(30_000) { activated() } ?: state.first { !it.loading }
        try {
            val asked = PairingLink(link, Pairing.parse(link, BuildConfig.URL_SCHEME))
            mutableState.update { it.asking(asked) }
        } catch (error: PairingProblem) { pairingFailed(error) }
    }
}

/** The answer to [askToPair]'s question. */
internal fun AccountStore.answerPairingLink(answer: PairingLinkAnswer) {
    val asked = mutableState.getAndUpdate { it.copy(pairingLink = null) }.pairingLink ?: return
    Analytics.capture(AnalyticsEvent.PairingLinkAnswered(answer))
    if (answer == PairingLinkAnswer.Pair) pair(asked.link, PairedVia.Link)
}

/**
 * The certificate `pair` sends: the one kept for this account while more than a day is left, else a new one; with the
 * cloud out of reach, the kept one while it's valid at all. Pairing needs the account's word, so without one it fails.
 */
private suspend fun AccountStore.accountProof(): DeviceCertificate {
    val cached = deviceCertificate
    val fresh = try { cloud?.certificate(cached, Build.MODEL.take(100)) }
    catch (error: CancellationException) { throw error }
    catch (error: IOException) {
        if (error is CloudError && !error.isTransient) throw error
        android.util.Log.i("Codync", "Couldn't get a device certificate: ${error.message}")
        null
    }
    val proof = fresh ?: cached?.takeIf { it.expiresAt > System.currentTimeMillis() }
        ?: throw PairingStop(PairingCause.NoCertificate, NO_PROOF)
    deviceCertificate = proof
    return proof
}

private const val NO_PROOF = "Connect to the internet to pair, so Codync can confirm your account."
private const val NO_DIRECT_ADDRESS = "This computer shows no Wi-Fi or Tailscale address. Connect it to a network, or sign in to pair through Cloudflare."
private const val SIGN_IN_FOR_SHORT_CODE = "Short codes need an account. Scan the computer's QR code instead, or sign in."

/**
 * Add to account: the computer asks its user, then signs the claim (iOS `AccountStore.addToAccount`). Without it, the
 * computer stays reachable only over Wi-Fi or Tailscale.
 */
internal fun AccountStore.addToAccount(store: AppStore) {
    val active = store.channel ?: return
    val id = store.id
    if (id in state.value.addingToAccount || id in joining || cloud == null) return
    Analytics.capture(AnalyticsEvent.AddToAccountAsked)
    contextScope.launch {
        try {
            val code = withContext(Dispatchers.IO) { store.state.value.computer.checkCode(local.identity()) }
            mutableState.update { it.copy(addingToAccount = it.addingToAccount + (id to code)) }
            joinAccount(id) { client ->
                val certificate = accountProof()
                val claim = client.createClaim()
                val body = buildJsonObject {
                    put("claimId", claim.claimId); put("nonce", claim.nonce); put("certificate", certificate.json)
                }
                // The computer may be waiting for its user to answer (up to 90 seconds).
                claim to active.call("joinAccount", body, timeoutMillis = 120_000).jsonObject
            }
            Analytics.capture(AnalyticsEvent.AddToAccountCompleted)
        } catch (error: CancellationException) { throw error }
        catch (error: Exception) {
            android.util.Log.i("Codync", "Couldn't join the account: ${error.message}")
            Analytics.capture(AnalyticsEvent.AddToAccountFailed(AddToAccountFailure.of(error)))
            showError(error)
        } finally { mutableState.update { it.copy(addingToAccount = it.addingToAccount - id) } }
    }
}

/**
 * The computer signs this account's claim ([sign]: while letting this phone in, or later when asked to from here), and
 * the phone, which holds the account's session, completes it (iOS `AccountStore.joinAccount`). One at a time per computer.
 */
private suspend fun AccountStore.joinAccount(id: String, sign: suspend (CloudClient) -> Pair<PairingClaim, JsonObject>) {
    val client = cloud
    if (client == null || !joining.add(id)) return
    try {
        val (claim, signed) = sign(client)
        client.completeClaim(claim.claimId, signed)
        refreshCloud()
    } finally { joining.remove(id) }
}

/** [step] of joining the account, which pairing goes on without: a failure is only logged. */
private suspend fun <T> bestEffort(what: String, step: suspend () -> T): T? = try { step() }
    catch (error: CancellationException) { throw error }
    catch (error: Exception) { android.util.Log.i("Codync", "Couldn't $what: ${error.message}"); null }

/** The state once the signed-in (or local) account has loaded: where a link can be opened. */
internal suspend fun AccountStore.activated(): AccountContext = state.first { current -> !current.loading &&
    (current.account.ready || !current.account.configured || current.account.error != null) &&
    current.contextId == LocalStore.referenceId(current.account.userId ?: "local") }

/** Opens one computer's Workflows page on workflow [id], its run or a step run on its own. */
internal fun AccountStore.focusWorkflows(computerId: String, id: String, runId: String? = null, stepId: String? = null) {
    store(computerId)?.showWorkflow(id, runId, stepId)
    navigate(LinkPage.Workflows, computerId)
}

/** Opens a notification's `codync://bot` [uri] once its account is active: checks it names this account and a paired
 *  computer, then, unless the account changed meanwhile, runs [then] with where it points. Each failure shows why. */
internal fun AccountStore.openNotification(uri: Uri, then: (BotDestination) -> Unit) {
    linkJob?.cancel()
    linkJob = viewModelScope.launch {
        val completed = withTimeoutOrNull(30_000) {
            val ready = activated()
            val destination = try { BotDestination.parse(uri.toString(), BuildConfig.URL_SCHEME) }
            catch (_: Exception) {
                mutableState.update { it.copy(error = "This notification has an invalid destination.") }
                return@withTimeoutOrNull true
            }
            if (destination.scope != ready.contextId) {
                mutableState.update { it.copy(error = "Switch to the account used by this notification to open its bot.") }
                return@withTimeoutOrNull true
            }
            if (store(destination.computerId) == null) {
                mutableState.update { it.copy(error = "This notification's computer is no longer paired here.") }
                return@withTimeoutOrNull true
            }
            if (state.value.generation == ready.generation) then(destination)
            true
        }
        if (completed == null) mutableState.update { it.copy(error = "Couldn't open this notification yet. Reconnect and try again.") }
    }
}

/** A thread's alert ([threadId] in its bot's `codync://bot` link): the Threads tab, which opens the thread once its
 *  computer's roster has it (iOS `pendingThread`). */
fun AccountStore.openThreadLink(uri: Uri, threadId: String) = openNotification(uri) { destination ->
    navigate(LinkPage.Threads)
    mutableState.update { it.copy(threadLink = ThreadLink(destination.computerId, destination.botId, threadId)) }
}

/** The Threads tab opened the notification's thread. */
internal fun AccountStore.threadLinkOpened() = mutableState.update { it.copy(threadLink = null) }

/** Shows what a link asks for. What opens on a tab closes what stands over the Bots tab's chat, on that tab the chat's own sheets too. */
private fun AccountStore.navigate(page: LinkPage, computer: String? = null) {
    val own = state.value.chats.take(1)
    when (page) {
        LinkPage.Usage, LinkPage.Computers -> {}
        LinkPage.Bots -> showChats(own.map { it.copy(opening = it.opening + 1) })
        else -> showChats(own)
    }
    show(page, computer)
}

/** Brings [page] to the front, [computer]'s where it is about one: the open sheets and the drawer close first. */
internal fun AccountStore.show(page: LinkPage, computer: String? = null) =
    mutableState.update { it.copy(error = null, navigationRequest = it.navigationRequest + 1, navigationPage = page, navigationComputer = computer) }

/** A notification's or widget's `codync://bot` or `codync://usage` link: its bot's chat, or that computer's usage. */
fun AccountStore.openLink(uri: Uri) {
    linkJob?.cancel()
    linkJob = viewModelScope.launch {
        val completed = withTimeoutOrNull(30_000) {
            val activated = activated()
            val usage = uri.host == "usage"
            val destination = try {
                if (usage) { val target = UsageDestination.parse(uri.toString(), BuildConfig.URL_SCHEME); BotDestination(target.scope, target.computerId, "") }
                else BotDestination.parse(uri.toString(), BuildConfig.URL_SCHEME)
            }
            catch (_: Exception) { mutableState.update { it.copy(error = "This notification has an invalid destination.") }; return@withTimeoutOrNull true }
            if (destination.scope != activated.contextId) {
                mutableState.update { it.copy(error = "Switch to the account used by this notification to open its bot.") }
                return@withTimeoutOrNull true
            }
            val store = store(destination.computerId)
            if (store == null) {
                mutableState.update { it.copy(error = "This notification's computer is no longer paired here.") }
                return@withTimeoutOrNull true
            }
            val generation = activated.generation
            if (usage) {
                if (state.value.generation == generation) { noteActive(store.id); navigate(LinkPage.Usage) }
                return@withTimeoutOrNull true
            }
            if (store.state.value.bots.none { it.id == destination.botId }) {
                // A cold cache or a newly created bot needs an authoritative current roster.
                // The query belongs to that computer's runtime; retiring it joins the query.
                val request = store.contextScope.async { store.loadRoster() }
                try { request.await() }
                catch (cancelled: CancellationException) { throw cancelled }
                catch (_: Exception) {
                    if (state.value.generation == generation) mutableState.update { it.copy(error = "Reconnect to this computer and try opening the notification again.") }
                    return@withTimeoutOrNull true
                } finally { request.cancel() }
            }
            if (state.value.generation != generation || state.value.contextId != destination.scope) return@withTimeoutOrNull true
            if (store.state.value.bots.any { it.id == destination.botId && !it.deleted }) {
                navigate(LinkPage.Bots)
                store.openBot(destination.botId)
            }
            else mutableState.update { it.copy(error = "This notification's bot is no longer available on the computer.") }
            true
        }
        if (completed == null) mutableState.update { it.copy(error = "Couldn't open this notification yet. Reconnect and try again.") }
    }
}

/**
 * Runs [open] once the account has loaded, in place of any link still waiting; it outlives a context switch on the way
 * (the signed-in account loading after the local one), and a link the account doesn't load for in time is dropped.
 */
private fun AccountStore.whenActivated(open: (AccountContext) -> Unit) {
    linkJob?.cancel()
    linkJob = viewModelScope.launch { withTimeoutOrNull(30_000) { activated() }?.let(open) }
}

/** What another app shared waits for a bot to go to (`ShareToBot`), once the account has loaded. */
fun AccountStore.share(content: SharedContent) = whenActivated {
    navigate(LinkPage.Bots)
    mutableState.update { it.copy(sharing = content) }
}

/**
 * The share goes to [to] as one message, the way its message box sends one ([AppStore.sendShared]); that chat becomes the
 * most recent in Recent and opens, and the share sheet closes. Throws what stopped it, for the sheet to show. [pasted]: what
 * came from the other app ([SharedContent.pasted]); [recent]: [to] was picked from Recent.
 */
internal suspend fun AccountStore.sendShared(to: BotDestination, text: String, uris: List<Uri>, pasted: List<String>, recent: Boolean) {
    fun report(outcome: ShareOutcome, error: ShareError? = null) =
        Analytics.capture(AnalyticsEvent.ShareSent(outcome, uris.size, text.isNotBlank(), recent, error))
    val store = store(to.computerId) ?: throw IOException(SHARE_FAILED)
    val files = try { store.importAll(uris) }
        catch (error: CancellationException) { throw error }
        catch (error: Exception) { report(ShareOutcome.Failed, ShareError.Read); throw error }
    val outcome = try { store.sendShared(to.botId, text, files, pasted) }
        catch (error: CancellationException) { throw error }
        catch (error: Exception) { report(ShareOutcome.Failed, ShareError.Send); throw error }
    report(outcome)
    val recipients = state.value.shareRecipients.recorded(ShareRecipient(to.computerId, to.botId))
    store.openBot(to.botId)
    mutableState.update { it.copy(shareRecipients = recipients, sharing = null) }
    // Saved even as the closing sheet's scope ends; only a convenience, so a failure is let go: the message went either way.
    withContext(NonCancellable + Dispatchers.IO) { runCatching { local.saveShareRecipients(recipients) } }
}

fun AccountStore.finishSharing() = mutableState.update { it.copy(sharing = null) }

/**
 * The app icon's "Talk to Codync" (`LiveShortcut`): the lead's chat, with a call once its computer is connected, as Open
 * Live Mode without a bot does (`requestCall`); with no lead (deleted, not synced yet), Bots as it is.
 */
fun AccountStore.talkToLead() = whenActivated { ready ->
    navigate(LinkPage.Bots)
    val (state, lead) = shortcutLead(stores.value.map { it.state.value }, ready.shortcutLeadComputer) ?: return@whenActivated
    val store = store(state.computer.id) ?: return@whenActivated
    store.openBot(lead.id)
    store.requestCall(lead.id)
}

/** `codync://computers` and `codync://plugins`: Computer management, or the last active computer's Extensions page. */
fun AccountStore.openPage(page: LinkPage) = whenActivated { ready ->
    if (page != LinkPage.Marketplace || ready.computers.isNotEmpty()) navigate(page)
}
