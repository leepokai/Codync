package com.codync.android

import android.app.Application
import android.os.Build
import java.io.File
import java.io.IOException
import kotlinx.coroutines.sync.withLock
import com.codync.android.core.*
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*

// Accounts, account computers and starting over: what the account sheet, Computer management and Settings ask for.

internal fun AccountStore.signIn(provider: SignInProvider) = sessionAction {
    Analytics.capture(AnalyticsEvent.SignInStarted(provider))
    try {
        NativeAccounts.signIn(provider)
    } catch (error: CancellationException) { throw error }
    catch (error: Exception) {
        val reason = (error as? SignInError)?.reason ?: SignInFailure.Error
        val cause = if (reason == SignInFailure.Error) (error as? SignInError)?.kind ?: SignInCause.Other else null
        Analytics.capture(AnalyticsEvent.SignInFailed(provider, reason, cause))
        // The user closed the browser: no error to show, as on the iPhone.
        if (reason == SignInFailure.Cancelled) return@sessionAction
        throw error
    }
    // Clerk holds the new session already, so this counts toward the account.
    Analytics.capture(AnalyticsEvent.SignedIn(provider))
}
fun AccountStore.switchAccount(account: SavedAccount) = sessionAction { NativeAccounts.switch(account) }
fun AccountStore.retryAccounts() { NativeAccounts.retry() }
/**
 * Clerk first, so a sign-out that fails changes nothing. This phone keeps the account's key, computers and drafts, so
 * signing back in needs no scan or check; only its alerts stop: closing the account's computers unregisters them on each
 * one connected (`AppStore.retire`), and the account tells the others (iOS `signOut`; connections.md, accounts on a phone).
 */
fun AccountStore.signOut() = sessionAction {
    val old = state.value.account.current ?: return@sessionAction
    // Sent first so it still counts toward the account.
    Analytics.capture(AnalyticsEvent.SignedOut)
    // The cloud call goes out after Clerk signed out, on a token taken now (it outlives the session).
    val account = cloud?.pinningToken()
    transitions.withLock {
        NativeAccounts.signOut(old.sessionId)
        // No push ticket goes out from here (a background registration finishes first): a computer keeps one that
        // reaches it after the account marks this phone signed out, taking it for one sent on signing back in.
        PushDelivery.retire(getApplication())
        account?.let { bestEffort("tell the account this phone signed out") { it.signOutThisDevice() } }
        switchAway(old.userId)
    }
}

/**
 * Deletes the signed-in account (App Store and Google Play require it in the app). Clerk goes first, so a failure changes
 * nothing; the cloud cleans up on Clerk's `user.deleted`. The context switch waits for the computers to drop this phone.
 */
fun AccountStore.deleteAccount() = sessionAction {
    val old = state.value.account.userId ?: return@sessionAction
    transitions.withLock {
        try { NativeAccounts.deleteUser() }
        catch (error: CancellationException) { throw error }
        catch (error: Exception) { throw IOException("Couldn't delete your account. Check your connection and try again.", error) }
        handBack(null)
        forget(old)
    }
}

/**
 * Hands this phone's key back as an account is deleted or the phone starts over, before its data goes: every computer it's
 * connected to drops it, and [account] (the account's cloud) revokes the device with its grants and requests. Best effort with
 * short timeouts: leaving never waits on them.
 */
private suspend fun AccountStore.handBack(account: CloudClient?) = coroutineScope {
    for (store in stores.value) launch { store.forgetDevice() }
    if (account != null) launch { bestEffort("revoke this device in the account") { account.revokeThisDevice() } }
}

/** A cloud call made while leaving an account: five seconds at most, and a failure is only logged. */
private suspend fun bestEffort(what: String, call: suspend () -> Unit) {
    withTimeoutOrNull(5_000) {
        try { call() }
        catch (error: CancellationException) { throw error }
        catch (error: Exception) { android.util.Log.i("Codync", "Couldn't $what: ${error.message}") }
    }
}

/** After signing out of [userId] (under `transitions`): the next account or the welcome loads. */
private suspend fun AccountStore.switchAway(userId: String) {
    // The SDK updates its session synchronously; its observer may be queued behind us.
    val next = com.clerk.api.Clerk.activeSession?.user?.id?.takeIf { it != userId }
    retireContext()
    loadContext(next)
}

/** After deleting [userId] (under `transitions`): as [switchAway], then [userId]'s data here goes. */
private suspend fun AccountStore.forget(userId: String) {
    switchAway(userId)
    val remaining = com.clerk.api.Clerk.auth.sessions.any { it.user?.id == userId && it.status == com.clerk.api.session.Session.SessionStatus.ACTIVE }
    if (!remaining) withContext(Dispatchers.IO) {
        LocalStore(getApplication(), userId).erase()
        AccountImages.cacheDir(getApplication(), LocalStore.referenceId(userId)).deleteRecursively()
    }
}

fun AccountStore.refreshCloud() = action("cloud") {
    try {
        val client = cloud ?: return@action
        client.registerDevice(Build.MODEL.take(100))
        val computers = client.computers()
        mutableState.update { it.copy(cloudComputers = computers, appFloor = null) }
        shareAccountView()
        learnRelay(computers)
        askCloudComputers(computers)
    } catch (error: IOException) {
        if (error is CloudError && !error.isTransient) throw error
        // Runs on every launch and foreground: a dropped connection, a busy cloud or a token not ready
        // yet fixes itself on the next refresh, so only answers that stay reach the dialog (as on iOS).
        android.util.Log.i("Codync", "Cloud refresh failed: ${error.message}")
    } finally { mutableState.update { it.copy(cloudLoaded = true) } }
}

/**
 * A computer that joined this account while this phone couldn't hear its `hello` still has the relay, or a phone away
 * from its network could never reach it to find out (iOS `learnRelay`). Listed online, it's on the relay; a phone
 * connected to it goes by its `hello`.
 */
private suspend fun AccountStore.learnRelay(listed: List<CloudComputer>) {
    for (store in stores.value) {
        val state = store.state.value
        if (state.computer.cloud != null || state.connection is LinkState.Ready || listed.none { it.computerId == store.id && it.online == true }) continue
        store.changeComputer { it.copy(cloud = BuildConfig.CLOUD_URL) }
        store.reconnect()
    }
}

/** A pull to refresh: the account's computers, joining a refresh already under way. */
suspend fun AccountStore.refreshComputers() { refreshCloud(); actions["cloud"]?.join() }

/** The roster's pull to refresh: every computer reconnects, and the account's computers are asked for again (iOS `refreshable`). */
suspend fun AccountStore.refreshRoster() {
    for (store in stores.value) store.reconnect()
    refreshComputers()
}

/**
 * Asks [target] for access; the code arrives in `access`, where it must match the one the computer shows.
 * Asking again while it runs joins it; [renew] revokes this phone's earlier grant and asks anew (iOS `requestAccess`).
 * [quiet] is the ask nobody tapped for ([askCloudComputers]): where the next refresh mends its failure, no dialog says so.
 */
fun AccountStore.requestAccess(target: CloudComputer, renew: Boolean = false, quiet: Boolean = false) {
    val key = "access:" + target.computerId
    if (renew) {
        action("renewAccess:" + target.computerId) {
            // Await cancellation cleanup before replacing this phone's grant and request.
            actions[key]?.cancelAndJoin()
            startAccess(target, renew = true)
        }
    } else startAccess(target, renew = false, quiet)
}

private fun AccountStore.startAccess(target: CloudComputer, renew: Boolean, quiet: Boolean = false) = action("access:" + target.computerId) {
    mutableState.update { it.copy(asking = it.asking + target.computerId) }
    try { askForAccess(target, renew, quiet) }
    catch (error: Exception) {
        // Failed or ended unapproved: a cloud computer is asked again by itself on the next refresh.
        if (error !is CancellationException) askedCloud.remove(target.computerId)
        throw error
    } finally { mutableState.update { it.copy(asking = it.asking - target.computerId) } }
}

private suspend fun AccountStore.askForAccess(target: CloudComputer, renew: Boolean, quiet: Boolean) {
    val client = requireNotNull(cloud) { "Sign in to reach your account." }
    if (renew) client.revokeAccess(target.computerId)
    val ticket = try { client.requestAccess(target.computerId, target.signKey) }
    catch (error: IOException) {
        if (!quiet || (error is CloudError && !error.isTransient)) throw error
        // A dropped connection or a busy cloud: the next refresh asks again, as on iOS, which only logs it too.
        android.util.Log.i("Codync", "Cloud computer access request failed: ${error.message}")
        askedCloud.remove(target.computerId)
        return
    }
    Analytics.capture(AnalyticsEvent.AccessRequested)
    mutableState.update { it.copy(access = it.access + (ticket.computerId to ticket)) }
    try {
        while (currentCoroutineContext().isActive) {
            if (System.currentTimeMillis() >= ticket.expiresAt) throw CloudError(410, "requestExpired")
            delay(2_000)
            // A dropped connection or a busy cloud is asked again until the request expires (iOS too).
            val status = try { client.accessStatus(ticket.requestId) }
            catch (error: IOException) { if (error is CloudError && !error.isTransient) throw error else continue }
            require(status.requestId == ticket.requestId && (status.computerId == null || status.computerId == ticket.computerId)) { "Invalid access response" }
            when (status.state) {
                "pending" -> continue
                "approved" -> {
                    // Pin only the key used in the SAS. The first authenticated hello supplies addresses and box key.
                    val previous = state.value.computers.firstOrNull { it.id == ticket.computerId && it.signKey == ticket.signKey }
                    val computer = Computer(ticket.computerId, target.name, ticket.signKey, cloud = BuildConfig.CLOUD_URL)
                        .copy(urls = previous?.urls.orEmpty(), boxKey = previous?.boxKey)
                        .keepingDevicePicks(previous)
                    computer.validate()
                    Analytics.capture(AnalyticsEvent.ComputerPaired(PairedVia.Account, computer.id))
                    useApprovedComputer(computer, ticket.requestId)
                    return
                }
                "denied" -> {
                    Analytics.capture(AnalyticsEvent.AccessRequestFailed(AccessFailure.Denied))
                    throw IOException("${target.name} declined the request.")
                }
                "cancelled" -> {
                    Analytics.capture(AnalyticsEvent.AccessRequestFailed(AccessFailure.Cancelled))
                    // Withdrawn by the account: the list shows what's left of it.
                    refreshCloud()
                    throw IOException("The request was withdrawn: ${target.name} or this phone was removed from your account.")
                }
                else -> throw CloudError(410, "requestExpired")
            }
        }
    } catch (error: CloudError) {
        if (error.code == "requestExpired") Analytics.capture(AnalyticsEvent.AccessRequestFailed(AccessFailure.Expired))
        throw error
    } finally { mutableState.update { it.copy(access = it.access - ticket.computerId) } }
}

/** The approved computer joins this phone's computers (or replaces its older pairing), then connects. A cloud computer
 * started from the setup pages is let in this way too, by its host. */
private suspend fun AccountStore.useApprovedComputer(computer: Computer, requestId: String) {
    // Approval is already confirmed by the cloud.
    mutableState.update { it.copy(approvedAccess = it.approvedAccess + (computer.id to requestId)) }
    transitions.withLock { addComputer(computer) }
    withContext(Dispatchers.IO) { local.completeSetup() }
    mutableState.update { it.copy(setupComplete = true) }
    Analytics.completeOnboarding(if (state.value.startedCloud) OnboardingVia.Cloud else OnboardingVia.Account)
    refreshCloud()
}

/** Saves [computer] (a new one goes last, a known one keeps its place) and opens its store afresh. */
internal suspend fun AccountStore.addComputer(computer: Computer) {
    store(computer.id)?.retire()
    saveComputer(computer)
    open(computer)
}

fun AccountStore.cancelAccess(computerId: String) {
    val ticket = state.value.access[computerId]
    val client = cloud
    val request = actions["access:$computerId"]
    if (ticket != null) Analytics.capture(AnalyticsEvent.AccessRequestFailed(AccessFailure.Cancelled))
    action("cancelAccess:$computerId") {
        request?.cancelAndJoin()
        if (ticket != null && client != null) client.cancelAccess(ticket.requestId)
    }
}

/**
 * Takes back this phone's account access to a computer (its grants) and forgets the computer here.
 * Also the way out when an earlier install was approved but this one never checked the code.
 */
fun AccountStore.revokeAccess(computerId: String) = action("revoke:$computerId") {
    requireNotNull(cloud) { "Sign in to reach your account." }.revokeAccess(computerId)
    if (store(computerId) != null) transitions.withLock { close(computerId) }
    refreshCloud()
}

/**
 * Remove: forgets the computer here. Approved through the account, its grant goes too (as on iOS), or it
 * would come straight back as an account row; a failed revoke still forgets it, and its error shows.
 */
fun AccountStore.removeComputer(computerId: String) = sessionAction {
    val granted = state.value.cloudComputers.any { it.computerId == computerId && it.isGranted }
    val failure = if (!granted) null else try { requireNotNull(cloud) { "Sign in to reach your account." }.revokeAccess(computerId); null }
        catch (error: CancellationException) { throw error }
        catch (error: Exception) { error }
    transitions.withLock { close(computerId) }
    if (granted) refreshCloud()
    failure?.let { throw it }
}

fun AccountStore.skipSetup() = action("setup") {
    withContext(Dispatchers.IO) { local.completeSetup() }
    mutableState.update { it.copy(setupComplete = true) }
    Analytics.completeOnboarding(OnboardingVia.Skipped)
}

fun AccountStore.taskNotifications(enabled: Boolean) = action("taskSettings") {
    PushPreferences.tasks(getApplication(), enabled)
    mutableState.update { it.copy(tasks = enabled) }
    Analytics.capture(AnalyticsEvent.SettingChanged(PhoneSetting.LiveActivities, enabled))
    if (!enabled) NotificationDisplay.cancel(getApplication(), 2)
    for (store in stores.value) store.syncPush()
    PushDelivery.schedule(getApplication())
}

fun AccountStore.startOver() = sessionAction {
    transitions.withLock {
        // The open account's computers and cloud drop this phone; every account's keys go regardless, those signed out
        // here too (signing out keeps them).
        handBack(cloud)
        retireContext()
        withContext(NonCancellable) {
            NativeAccounts.reset()
            withContext(Dispatchers.IO) {
                LocalStore.eraseAll(getApplication())
                WidgetStore.reset(getApplication())
                PushPreferences.reset(getApplication())
                val cache = getApplication<Application>().cacheDir
                File(cache, "shared-attachments").deleteRecursively()
                cache.listFiles()?.filter { it.name.startsWith("codync-images") }?.forEach { it.deleteRecursively() }
            }
            Analytics.forgetOnboarding()
            withoutAccountChosen = false
            mutableState.update { it.copy(account = AccountState(ready = true), error = null, withoutAccount = false) }
            loadContext(null)
        }
    }
}
