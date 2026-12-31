package com.codync.android

import com.codync.android.core.CloudComputer
import com.codync.android.core.CloudPlacement
import com.codync.android.core.Computer
import com.codync.android.core.ConnectionRoute
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import com.codync.android.core.Pairing
import com.codync.android.core.VersionMismatch
import com.codync.android.core.WebHost
import com.codync.android.core.isTerminal
import java.io.IOException

// What the roster header, Computer management and the chat header say about the computer's link
// (iOS `ComputerStatus`, `ConnectionSummary`, `BotStore.connectionLabel`).

/** Turned away by the computer: access revoked, or its identity changed. */
private val LinkState.unauthorized get() = this is LinkState.Failed && status == 403

/** Codync Cloud runs this computer. */
private val AppState.cloud get() = cloudHosting

/** A cloud computer below this app's `MIN_HOST` moves to the host it needs by itself, so nobody has to update it. */
internal val AppState.awaitsCloudUpdate: Boolean get() = mismatch is VersionMismatch.UpdateHost && cloud != null

/** The cloud is moving this computer to the host this app needs, and its update hasn't taken longer than it should. */
internal val AppState.cloudUpdating: Boolean get() = awaitsCloudUpdate && !cloudUpdateStalled

/** The cloud's update of this computer never landed: the card says so instead of spinning for good. */
internal val AppState.cloudUpdateStuck: Boolean get() = awaitsCloudUpdate && cloudUpdateStalled

private val AppState.updateWord get() = if (cloudUpdating) "Updating…" else "Needs update"

/** An unreached cloud computer's line: a sleeping one wakes when messaged (not an error); a failed one is (iOS
 * `CloudMachineState.offlineText`). */
internal val CloudPlacement.offlineText: String? get() = when {
    asleep -> "Sleeping · wakes when you message"
    failed -> "Cloud computer failed"
    else -> null
}

/** The relay is waking this cloud computer (about 10 to 30 seconds): it's coming, not offline. Only the relay says so:
 * the account list's `starting` stays after a wake whose host never came back. */
private val LinkState?.waking get() = (this as? LinkState.ComputerOffline)?.waking == true

/** The shown link is waking (iOS `BotStore.isWaking`). */
internal val AppState.isWaking: Boolean get() = connection.waking

/** Why an action can't wait out [link] (iOS `BotStore.ready`), or null while it can: a reconnect, or the relay waking a
 * cloud computer, is waited out; a computer that's offline or turning this app away isn't. */
internal fun cantWait(link: LinkState?): IOException? = when {
    link is LinkState.ComputerOffline && !link.waking -> IOException("The computer is offline.")
    link is LinkState.Failed && link.isTerminal -> link.error
    else -> null
}

/** What an action shows when [link] didn't come up in time. */
internal fun waitedTooLong(link: LinkState?) = IOException(if (link.waking) "Still waking the computer: try again in a moment."
    else "Can't reach the computer. Check that it's on, then try again.")

/** A Codync Cloud computer that's asleep, or on its way up: a connection or a message wakes it, so it isn't offline
 * (iOS `BotStore.isAsleep`). */
internal val AppState.isAsleep: Boolean get() = connection is LinkState.ComputerOffline && (isWaking || cloud?.asleep == true)

/** Can't be reached, and not because it's updating or asleep: a sleeping cloud computer is fine, messaging it wakes it. */
internal val AppState.unreachable: Boolean get() =
    (connection is LinkState.ComputerOffline || connection is LinkState.Failed) && !isUpdating && cloud?.asleep != true && !isWaking

/** Its heading offers Reconnect (iOS `BotStore.canReconnect`): unreachable, but not turned away (no access, or a version
 * refusal), which a retry can't fix. */
internal val AppState.canReconnect: Boolean get() = unreachable && !connection.unauthorized && (connection as? LinkState.Failed)?.refusal == null

/** One short line for the computer's connection, next to its name (iOS `BotStore.statusText`); [day] writes when it was last seen. */
internal fun statusText(state: AppState, day: (Long) -> String): String = if (state.isUpdating) "Updating…" else when (val link = state.connection) {
    is LinkState.Ready -> if (state.mismatch != null) state.updateWord else "Online"
    LinkState.Connecting -> "Connecting…"
    is LinkState.ComputerOffline -> if (state.isWaking) "Waking the computer…" else state.cloud?.offlineText ?: link.lastSeenAt?.let { "Offline · seen ${day(it)}" } ?: "Offline"
    is LinkState.Failed -> when {
        link.unauthorized -> link.message
        state.mismatch != null -> "Needs update"
        else -> state.cloud?.offlineText ?: "Can't reach"
    }
}

/** Why nothing can be asked of the computer now, as [statusText] says it; null while it answers. */
internal fun AppState.outOfReach(day: (Long) -> String): String? =
    if (connection is LinkState.Ready && mismatch == null) null else statusText(this, day)

/** A workflow's run on it waits for the user: what the Extensions tab's dot and its computer menu's marks stand for. */
internal val AppState.runWaits: Boolean get() = workflows.any { it.needsYou }

/** The status line in Computer management: one that's offline while its new identity is around says so. */
internal fun computerStatusText(state: AppState, stale: Boolean, day: (Long) -> String): String =
    if (stale && !state.connection.unauthorized) "Older copy of this computer · ${statusText(state, day)}" else statusText(state, day)

/** What the bot list says beside the computer's name: nothing while it answers, or is asked for the first time (iOS `AccountStore.trouble`). */
internal fun AppState.trouble(stale: Boolean, day: (Long) -> String): String? =
    if (outOfReach(day) == null || connection == LinkState.Connecting && !isUpdating) null else computerStatusText(this, stale, day)

/** A word for the link: the computer filter's rows and the chat header. */
internal fun connectionLabel(state: AppState): String = when (val link = state.connection) {
    is LinkState.Ready -> if (state.mismatch != null) state.updateWord else "Connected"
    LinkState.Connecting -> "Connecting…"
    is LinkState.ComputerOffline -> if (state.isWaking) "Waking the computer…" else if (state.cloud?.asleep == true) "Sleeping" else "Offline"
    is LinkState.Failed -> if (link.unauthorized) "No access" else if (state.cloud?.asleep == true) "Sleeping" else "Offline"
}

/** What TalkBack says for the chat header's connection: the route too, when there is one. */
internal fun connectionDescription(state: AppState): String {
    val link = state.connection
    return when {
        link == LinkState.Connecting -> "Connecting"
        link !is LinkState.Ready -> connectionLabel(state)
        state.mismatch != null -> state.updateWord
        link.route == HostRoute.Relay -> connectedThrough(state.computer.cloud)
        else -> "Connected over Wi-Fi or Tailscale"
    }
}

/** Host of a private relay, or null when this is an official Codync cloud (those stay "Cloudflare"). */
internal fun relayHost(cloud: String?): String? {
    val host = cloud?.let(WebHost::of) ?: return null
    if ((host.name == "api.codync.dev" || host.name == "dev-api.codync.dev") && host.port == null) return null
    // `WebHost` drops an IPv6 address's brackets; the other clients keep them.
    val shown = if (':' in host.name) "[${host.name}]" else host.name
    return host.port?.let { "$shown:$it" } ?: shown
}

/** The route after a bot count in Computer management (iOS `RelayCopy.detailSuffix`). */
internal fun routeLabel(route: HostRoute, cloud: String?): String =
    if (route == HostRoute.Direct) "Wi-Fi/Tailscale" else relayHost(cloud)?.let { "Private relay ($it)" } ?: "Cloudflare"

internal fun connectedThrough(cloud: String?): String {
    val host = relayHost(cloud)
    return if (host == null) "Connected through Cloudflare" else "Connected through Private relay ($host)"
}

internal fun routeTitle(route: ConnectionRoute, cloud: String?): String {
    val host = relayHost(cloud) ?: return when (route) {
        ConnectionRoute.Automatic -> "Auto: Wi-Fi or Tailscale, then Cloudflare"
        ConnectionRoute.CloudflareFirst -> "Cloudflare, then Wi-Fi or Tailscale"
        ConnectionRoute.DirectOnly -> "Wi-Fi or Tailscale only, never Cloudflare"
    }
    return when (route) {
        ConnectionRoute.Automatic -> "Auto: Wi-Fi or Tailscale, then Private relay ($host)"
        ConnectionRoute.CloudflareFirst -> "Private relay ($host), then Wi-Fi or Tailscale"
        ConnectionRoute.DirectOnly -> "Wi-Fi or Tailscale only, never Private relay ($host)"
    }
}

/** The route's short name on the Connection row; the menu keeps `routeTitle` (iOS `RelayCopy.routeShortTitle`). */
internal fun routeShortTitle(route: ConnectionRoute, cloud: String?): String = when (route) {
    ConnectionRoute.Automatic -> "Auto"
    ConnectionRoute.CloudflareFirst -> if (relayHost(cloud) == null) "Cloudflare first" else "Private relay first"
    ConnectionRoute.DirectOnly -> "Wi-Fi/Tailscale only"
}

internal fun pairingLine(cloud: String?): String {
    val host = relayHost(cloud)
    return if (host == null) "Connects on Wi-Fi, over Tailscale, or from anywhere through Cloudflare, on its own. End-to-end encrypted."
    else "Connects on Wi-Fi, over Tailscale, or from anywhere through Private relay ($host), on its own. End-to-end encrypted."
}

/** The pairing page's line. Parsing stays here so a view only renders the sentence. */
internal fun pairingLine(pasted: String, scheme: String, signedIn: Boolean): String {
    val cloud = runCatching { Pairing.parse(pasted, scheme).computer.cloud }.getOrNull()
    // Signed out, only a private relay: the Codync relay is for signed-in phones.
    return if (signedIn || relayHost(cloud) != null) pairingLine(cloud) else "Connects on Wi-Fi or over Tailscale. End-to-end encrypted."
}

/** What the pairing page shows while it pairs: the code a computer in no account shows when it asks, as `123 456`. */
/** The code's halves keep together on one line (a no-break space). */
internal fun pairingCheckLine(code: String): String = "If the computer asks, check it shows ${code.take(3)}\u00A0${code.drop(3)}."

/** A sentence to translate, and the counts that fill its `%d`s in order. */
internal data class Phrase(val template: String, val counts: List<Int> = emptyList()) {
    /** [translated] (the template in the app's language) with the counts filled in. */
    fun filled(translated: String = template): String = counts.fold(translated) { text, count -> text.replaceFirst("%d", "$count") }
}

/** "3 connected", "1/2 connected", "Connecting…", "No access": the roster header's summary of the computers it shows (iOS `ConnectionSummary`). */
internal fun connectionSummary(states: List<AppState>): Phrase {
    if (states.isEmpty()) return Phrase("Computers")
    val online = states.count { it.connection is LinkState.Ready }
    return when {
        online == states.size -> Phrase("%d connected", listOf(online))
        online > 0 -> Phrase("%d/%d connected", listOf(online, states.size))
        states.any { it.connection is LinkState.Connecting } -> Phrase("Connecting…")
        states.any { it.isWaking } -> Phrase("Waking the computer…")
        states.all { it.connection.unauthorized } -> Phrase("No access")
        else -> Phrase("%d offline", listOf(states.size))
    }
}

/**
 * A computer this phone uses that won't come back as it is: it turned this phone away, or it's offline
 * while a computer with its name that joined the account after it was last seen is online, the same
 * machine under a new identity (iOS `AccountStore.isStale`). Account computers offer access recovery; only independently paired computers offer removal.
 */
internal fun AccountContext.isStale(state: AppState, others: Collection<AppState>): Boolean {
    val computer = state.computer
    val seen = cloudComputers.firstOrNull { it.computerId == computer.id }?.lastSeenAt ?: (state.connection as? LinkState.ComputerOffline)?.lastSeenAt
    val renamedCopyOnline = others.any { it.computer.id != computer.id && it.computer.name == computer.name && it.connection is LinkState.Ready && replacedBy(it.computer.id, seen) }
        || cloudComputers.any { it.computerId != computer.id && it.name == computer.name && it.online == true && replacedBy(it.computerId, seen) }
    return when (val link = state.connection) {
        is LinkState.Failed -> link.unauthorized || renamedCopyOnline
        is LinkState.ComputerOffline -> renamedCopyOnline
        else -> false
    }
}

/**
 * A computer last [seen] no later than account computer [id] joined the account was replaced by it;
 * seen after, it ran beside it: another machine with the same name. Without both times the name decides.
 */
private fun AccountContext.replacedBy(id: String, seen: Long?): Boolean {
    seen ?: return true
    val claimed = cloudComputers.firstOrNull { it.computerId == id }?.claimedAt ?: return true
    return seen <= claimed
}

/**
 * An offline account computer named like one this phone uses or sees online, and [replacedBy] it: most
 * likely the same machine under an earlier identity (its host keys were reset), left behind in the account.
 */
internal fun AccountContext.isOlderCopy(computer: CloudComputer): Boolean {
    if (computer.online == true) return false
    val seen = computer.lastSeenAt
    // The current copy may be paired with its code without being listed in the account.
    return computers.any { it.id != computer.computerId && it.name == computer.name && replacedBy(it.id, seen) }
        || cloudComputers.any { other -> other.computerId != computer.computerId && other.name == computer.name
            && (computers.any { it.id == other.computerId } || other.online == true) && replacedBy(other.computerId, seen) }
}
