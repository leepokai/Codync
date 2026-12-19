package com.codync.android.core

import kotlinx.serialization.Serializable

/**
 * Whether bots can use a computer, or people view its screen, and why not (CodyncKit `ScreenCapability`). The host's names
 * stay strings: one this app doesn't know shows no explanation.
 */
@Serializable
data class ScreenCapability(val feature: String, val level: String, val reason: String? = null,
    /** The package or version [reason] is about. */ val detail: String? = null) {
    val unsupported: Boolean get() = level == "unsupported"
    /** Someone can fix it in Computer access on that computer. */
    val needsSetup: Boolean get() = reason in setOf("needsSetup", "helperNotRunning", "remoteScreenOff")
    /** Nothing done on that computer makes it work as it is. */
    val impossible: Boolean get() = unsupported && reason in setOf("noDisplay", "noPortal", "systemTooOld")

    /** Why it isn't ready, through [tr]; no full stop, as a row's second line. */
    fun why(platform: String, tr: (String) -> String): String? = when (reason) {
        "asksAfterRestart" -> tr("Asks for approval again after each restart")
        "noAccessibility" -> tr("Can't type saved logins: accessibility is off")
        "needsSetup", "helperNotRunning", "remoteScreenOff" ->
            tr(if (reason == "remoteScreenOff" && platform == "macos") "Turn on Remote screen on that Mac" else "Set it up on that computer: Settings → Computer access")
        "noDisplay" -> tr("This computer has no screen")
        "noPortal" -> tr("This desktop can't share its screen")
        "notOnWindows" -> tr("Not on Windows yet")
        "gstreamerMissing" -> tr("Missing package: {name}").replace("{name}", detail ?: "GStreamer")
        "systemTooOld" -> tr("This system is too old")
        "driverMissing", "helperMissing" -> tr("Reinstall Codync on that computer")
        "helperOutdated" -> tr("Update Codync on that computer")
        else -> null
    }

    companion object {
        const val COMPUTER_USE = "computerUse"
        const val REMOTE_SCREEN = "remoteScreen"
    }
}

/** A computer's row for one capability: how it is (a phrase to translate), and why when it isn't ready (translated). */
data class CapabilityLine(val value: String, val why: String? = null) {
    val opens: Boolean get() = value == "Ready" || value == "Partial"
}

private fun sentence(text: String, tr: (String) -> String) = tr("{sentence}.").replace("{sentence}", text)

/** `null` from a host that doesn't say. */
fun ScreenState.capabilityLine(feature: String, tr: (String) -> String): CapabilityLine? {
    val capability = capability(feature) ?: return null
    return when {
        // Switched off is a choice, not something missing.
        feature == ScreenCapability.REMOTE_SCREEN && !enabled && !capability.unsupported -> CapabilityLine("Off")
        capability.level == "full" -> CapabilityLine("Ready")
        else -> CapabilityLine(if (capability.unsupported) "Not available" else "Partial", capability.why(platform, tr))
    }
}

/** What keeps this computer's screen from being viewed when no setup there can fix it. */
fun ScreenState.viewingImpossible(tr: (String) -> String): String? =
    capability(ScreenCapability.REMOTE_SCREEN)?.takeIf { it.unsupported && !it.needsSetup }?.why(platform, tr)?.let { sentence(it, tr) }

/** What *Use the computer* does on this computer, or what it needs first, through [tr]. */
fun ScreenState.computerUseNote(tr: (String) -> String): String {
    val use = "Let this bot see the screen and use the mouse and keyboard."
    val capability = capability(ScreenCapability.COMPUTER_USE)
        ?: return tr(if (controlReady) use else "Let this bot use apps. On that computer, open Codync → Settings → Computer access to set up permissions first.")
    val why = capability.why(platform, tr)?.let { sentence(it, tr) }
    return when {
        capability.level == "full" && !enabled && capability(ScreenCapability.REMOTE_SCREEN)?.unsupported != true ->
            tr("Let this bot see the screen and use the mouse and keyboard, even with Remote screen off.")
        capability.level == "full" -> tr(if (available) "Let this bot see the screen and use the mouse and keyboard. You can watch and take over from your phone." else use)
        !capability.unsupported -> listOfNotNull(tr(use), why).joinToString(" ")
        capability.reason == "remoteScreenOff" && platform == "macos" -> tr("Turn on Remote screen on that Mac first.")
        else -> why ?: tr("Not available")
    }
}

/** *Use the computer* can't be turned on: this computer can't do it at all. */
val ScreenState.computerUseImpossible: Boolean get() = capability(ScreenCapability.COMPUTER_USE)?.impossible == true
