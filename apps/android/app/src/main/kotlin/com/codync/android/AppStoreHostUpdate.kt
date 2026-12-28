package com.codync.android

import com.codync.android.core.AppVersion
import com.codync.android.core.fill
import com.codync.android.core.LinkState
import com.codync.android.core.VersionMismatch
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.update
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.jsonPrimitive

// Updating a computer that's behind this app, from here (iOS `BotStore+HostUpdate`).

/** An update this phone asked of the computer: waiting for it to come back newer, or why it couldn't start. */
sealed interface HostUpdate {
    data class Requested(val at: Long) : HostUpdate
    data class Failed(val message: String) : HostUpdate
}

/** How long a requested update shows as under way before the card offers it again. */
internal const val HOST_UPDATE_WAIT_MS = 10 * 60_000L

/**
 * `installHostUpdate` can update this computer from here (missing from older hosts: it can't). Not while it refuses this
 * app's channel version: there is no channel to ask it over, whatever an earlier `hello` said.
 */
internal val AppState.canUpdateHost get() =
    hello?.get("canUpdate")?.jsonPrimitive?.booleanOrNull == true && (connection as? LinkState.Failed)?.refusal == null

/**
 * The wait for a cloud computer's update runs ([watchCloudUpdate]): it is behind this app, and the link isn't on its
 * way back (a computer that restarts to update drops it, and one asleep isn't updating), so time spent reconnecting
 * never counts towards a stall.
 */
internal val AppState.cloudUpdateWaitRuns: Boolean get() =
    awaitsCloudUpdate && connection !is LinkState.Connecting && connection !is LinkState.ComputerOffline

/**
 * Marks a cloud computer's update stalled once [awaiting] ([cloudUpdateWaitRuns]) has held for [HOST_UPDATE_WAIT_MS]:
 * the cloud's update takes seconds, so one that never lands stops reading as under way (#802). A computer that comes
 * back, or drops the link while it restarts, starts the wait again.
 */
internal suspend fun watchCloudUpdate(awaiting: Flow<Boolean>, setStalled: (Boolean) -> Unit) {
    awaiting.distinctUntilChanged().collectLatest { waits ->
        setStalled(false)
        if (waits) { delay(HOST_UPDATE_WAIT_MS); setStalled(true) }
    }
}

/** A requested update still within its wait: the computer is updating. */
internal fun HostUpdate?.updating(now: Long) = this is HostUpdate.Requested && now - at < HOST_UPDATE_WAIT_MS

/**
 * Out of reach while an update asked from here installs (iOS `BotStore.isUpdating`): the computer restarts on its own,
 * so it reads as updating, not as a lost connection or access to ask for.
 */
internal val AppState.isUpdating get() = connection !is LinkState.Ready && hostUpdate.updating(System.currentTimeMillis())

/** What the notice says about a computer that's behind, and whether it offers Update now. */
internal data class HostUpdateNotice(val detail: String, val offersUpdate: Boolean)

internal fun hostUpdateNotice(host: String, mismatch: VersionMismatch.UpdateHost, os: String?, canUpdate: Boolean,
    update: HostUpdate?, now: Long, translate: (String) -> String = { it }): HostUpdateNotice {
    if (update.updating(now)) return HostUpdateNotice(translate(updatingText(host)), false)
    // A computer that refused the channel didn't say its version.
    val needs = mismatch.version?.let { version ->
        fill(translate("Codync on {host} is {version}; that computer needs Codync {minimum} or newer."),
            "host" to host, "version" to version, "minimum" to mismatch.minimum)
    } ?: fill(translate("{host} needs Codync {version} or newer."), "host" to host, "version" to mismatch.minimum)
    if (!canUpdate) return HostUpdateNotice("$needs ${translate(howToUpdate(os))}", false)
    return HostUpdateNotice(when (update) {
        is HostUpdate.Failed -> "$needs ${translate(update.message)}"
        is HostUpdate.Requested -> "$needs ${translate(notUpdatedText(host))}"
        null -> needs
    }, true)
}

/** The app on this phone is behind the computer, rather than the computer being behind this app. */
internal fun appUpdateDetail(host: String, minimum: String, translate: (String) -> String = { it }) =
    fill(translate("This app needs to be {minimum} or newer ({host} requires it)."), "host" to host, "minimum" to minimum)

/** A cloud computer updates itself and reconnects without asking the person to update it. */
internal fun cloudUpdateDetail(minimum: String, translate: (String) -> String = { it }) =
    fill(translate("Your cloud computer is updating to Codync {minimum} or newer; this app reconnects when it is done."),
        "minimum" to minimum)

/** A cloud computer whose update never landed (`AppState.cloudUpdateStalled`). */
internal fun cloudStalledDetail(minimum: String, translate: (String) -> String = { it }) =
    fill(translate("Your cloud computer hasn't moved to Codync {minimum} or newer yet. This app keeps trying; if it stays like this, use Report an issue in Settings."),
        "minimum" to minimum)

private fun updatingText(host: String) = "Updating Codync on $host. This takes a few minutes."
private fun notUpdatedText(host: String) = "$host didn't finish updating. Try again, or update Codync on that computer."

/** How to update Codync on a computer this app can't update (iOS `UpdateNeededText.how`); `cloud`: a Codync Cloud computer, which updates by itself. */
private fun howToUpdate(os: String?, cloud: Boolean = false) = when {
    cloud -> "Codync Cloud updates it before it next sleeps."
    os == "macos" -> "Open Codync on that Mac and choose Check for Updates."
    os == "linux" -> "Run codync-host update there."
    else -> "Update Codync on that computer."
}

/**
 * The Codync row on the computer's card in Computer management: the version it runs, and an update when
 * one is due, a newer release or a version too old for this app (iOS `HostVersionLine`). `detail` is
 * sentences, each its own phrase to translate.
 */
internal data class HostVersionLine(val version: String, val detail: List<String>, val warns: Boolean = false,
    val accessory: Accessory? = null) {
    /** What the row ends with: a spinner while the computer updates, or the button that asks it to. */
    sealed interface Accessory {
        data object Updating : Accessory
        data class Button(val title: String) : Accessory
    }
}

/**
 * `latest` is the latest release the computer found (null while it doesn't know: then no verdict); `cloud`: a Codync Cloud
 * computer; `keepsWork`: its bots keep working through the update (`hello.keepsWork`).
 */
internal fun hostVersionLine(version: String, latest: String?, mismatch: VersionMismatch?, canUpdate: Boolean,
    update: HostUpdate?, host: String, os: String?, now: Long, cloud: Boolean = false, keepsWork: Boolean = false): HostVersionLine {
    if (update.updating(now)) return HostVersionLine(version, listOf(updatingText(host)), accessory = HostVersionLine.Accessory.Updating)
    val minimum = (mismatch as? VersionMismatch.UpdateHost)?.minimum
    val available = latest?.takeIf { AppVersion.isBelow(version, it) }
    val due = minimum?.let { "$host needs Codync $it or newer." } ?: available?.let { "Version $it is available." }
        ?: return HostVersionLine(version, if (latest == null) emptyList() else listOf("Up to date"))
    if (!canUpdate) return HostVersionLine(version, listOf(due, howToUpdate(os, cloud)), warns = minimum != null)
    val tryAgain = HostVersionLine.Accessory.Button("Try again")
    return when (update) {
        is HostUpdate.Failed -> HostVersionLine(version, listOf(update.message), warns = true, accessory = tryAgain)
        is HostUpdate.Requested -> HostVersionLine(version, listOf(notUpdatedText(host)), warns = true, accessory = tryAgain)
        null -> HostVersionLine(version, listOfNotNull(due, "Bots and threads won't be interrupted.".takeIf { keepsWork }),
            warns = minimum != null, accessory = HostVersionLine.Accessory.Button("Update"))
    }
}

/** This computer's Codync row at `now`; null until its `hello` arrives. */
internal fun AppState.hostVersionLine(now: Long): HostVersionLine? {
    val hello = hello ?: return null
    val version = hello.text("version") ?: return null
    return hostVersionLine(version, hello.text("latestVersion"), mismatch, canUpdateHost, hostUpdate, hostName, hello.text("os"), now,
        cloudHosting != null, hello["keepsWork"]?.jsonPrimitive?.booleanOrNull == true)
}

/** Asks a computer that's behind to install the latest release (the update card's Update now). */
fun AppStore.requestHostUpdate() = action("hostUpdate") {
    mutableState.update { it.copy(hostUpdate = HostUpdate.Requested(System.currentTimeMillis())) }
    try { ready().call("installHostUpdate") }
    catch (error: CancellationException) { throw error }
    catch (error: Exception) {
        mutableState.update { it.copy(hostUpdate = HostUpdate.Failed(error.message ?: "Couldn't start the update.")) }
    }
}
