package com.codync.android

import com.codync.android.core.AppVersion
import com.codync.android.core.ConnectorDetails
import com.codync.android.core.ConnectorHealth
import com.codync.android.core.InstalledConnector

// What an installed connector's page and its library row show, and what their Reconnect does (iOS
// InstalledConnectorPage, desktop installed-connector-page.ts): read from the installed list until `connectorDetails`
// answers, then from its answer.

/** The first host with an installed connector's page (`connectorDetails`): an older one answers `unknown method`. */
private const val CONNECTOR_PAGE_HOST = "2.62.0"

/** Whether the computer's host has the page, so an installed row opens it; false before its `hello`. */
internal val AppState.opensConnectorPage: Boolean
    get() = hello?.text("version")?.let { !AppVersion.isBelow(it, CONNECTOR_PAGE_HOST) } == true

/** What Reconnect does: sign in again (OAuth), replace the saved keys, or check it again (nothing to enter). */
internal enum class Reconnect {
    SignIn, EnterKeys, CheckAgain;

    /** The button's label. */
    val title: String get() = if (this == CheckAgain) "Check again" else "Reconnect"

    companion object {
        /** [signIn] as `connectorDetails` names it; a signed-out connector always signs in again. */
        fun of(signIn: String, auth: String?): Reconnect = when {
            signIn == "oauth" || auth == "signedOut" -> SignIn
            signIn == "key" -> EnterKeys
            else -> CheckAgain
        }

        fun of(connector: InstalledConnector): Reconnect = of(connector.signIn, connector.auth)
        fun of(details: ConnectorDetails): Reconnect = of(details.signIn, details.auth)
    }
}

/** The page's Connection card. */
internal sealed interface ConnectionHealth {
    /** The sign-in ended or the saved key was refused; [error]: what the server said, if anything. */
    data class NeedsReconnect(val error: String?) : ConnectionHealth
    data object Checking : ConnectionHealth
    data class Problem(val error: String?) : ConnectionHealth
    data object Connected : ConnectionHealth

    /** The card's head and detail line (phrases, except an error, which is the server's own words). */
    val lines: Pair<String, String?> get() = when (this) {
        is NeedsReconnect -> "Needs reconnecting" to (error ?: "The sign-in ended. Reconnect so bots can use it.")
        Checking -> "Checking…" to null
        is Problem -> "Connection problem" to error
        Connected -> "Connected" to "A bot can use it once you turn it on in the bot's settings."
    }

    companion object {
        /**
         * [details]: the page's answer, null until it comes; [loading]: it's being asked for (again); [requestError]: why
         * asking failed. Reconnect comes first, then Checking until a first answer, then a problem, else Connected.
         */
        fun of(installed: InstalledConnector?, details: ConnectorDetails?, loading: Boolean, requestError: String? = null): ConnectionHealth {
            val health = currentHealth(installed, details)
            val problem = details?.error ?: requestError ?: health?.error?.takeIf { health.failed }
            return when {
                details?.needsReconnect ?: installed?.needsReconnect ?: false -> NeedsReconnect(health?.error)
                loading && details == null -> Checking
                problem != null || health?.failed == true -> Problem(problem)
                else -> Connected
            }
        }
    }
}

/** The page's health: the details' once they answered (newer), the installed list's before. */
internal fun currentHealth(installed: InstalledConnector?, details: ConnectorDetails?): ConnectorHealth? =
    if (details != null) details.health else installed?.health

/** The Last error card's text: the recorded error and the failed start's, once each; null when there is none. */
internal fun lastError(installed: InstalledConnector?, details: ConnectorDetails?): String? =
    listOfNotNull(currentHealth(installed, details)?.error, details?.error).distinct().joinToString("\n").ifEmpty { null }

/**
 * Whether a sign-in has finished for [c]: signed in and no longer needing Reconnect (the host clears that when a sign-in
 * finishes; a host without `needsReconnect` leaves it false, so signed in is enough there).
 */
internal fun signInFinished(c: InstalledConnector): Boolean = c.auth == "signedIn" && !c.needsReconnect

/** A library row's line under the name. */
internal fun installedSubtitle(c: InstalledConnector): String = when {
    c.needsReconnect -> "Reconnect so bots can use it"
    c.needsSignIn -> "Sign in so bots can use it"
    c.canSignIn -> "Sign in instead of using a saved token"
    else -> c.command ?: c.url ?: c.description
}

/** The row's trailing button: Reconnect replaces Sign in on a connector that needs it. */
internal enum class RowAction { Reconnect, SignIn, None }

internal fun rowAction(c: InstalledConnector): RowAction = when {
    c.needsReconnect -> RowAction.Reconnect
    c.needsSignIn || c.canSignIn -> RowAction.SignIn
    else -> RowAction.None
}

/** One line of the Setup card: [label] and [value] phrases or the connector's own words, [detail] under the label. */
internal data class SetupLine(val label: String, val value: String, val detail: String? = null)

internal fun setupLines(d: ConnectorDetails): List<SetupLine> = buildList {
    when (d.source) {
        "registry" -> add(SetupLine("Installed from", "MCP Registry", d.registryName))
        "local" -> add(SetupLine("Installed from", "Command on this computer"))
        "composio" -> add(SetupLine("Installed from", "Through Composio"))
        else -> add(SetupLine("Installed from", "Custom URL"))
    }
    d.url?.let { add(SetupLine("Address", it)) } ?: d.command?.let { add(SetupLine("Command", it)) }
    add(when (d.signIn) {
        "oauth" -> SetupLine("Sign-in", "OAuth sign-in", if (d.auth == "signedIn") "Signed in" else "Signed out")
        "key" -> SetupLine("Sign-in", "Saved keys", d.keys.joinToString(", ").ifEmpty { null })
        else -> SetupLine("Sign-in", "No sign-in")
    })
}

/** The page from the installed list alone, until `connectorDetails` answers: the same setup, no tools yet. */
internal fun provisionalDetails(c: InstalledConnector): ConnectorDetails = ConnectorDetails(
    id = c.id, name = c.name, description = c.description,
    source = when {
        c.kind == "composio" -> "composio"
        c.registryName != null -> "registry"
        c.command != null -> "local"
        else -> "remote"
    },
    registryName = c.registryName, url = c.url, command = c.command, signIn = c.signIn, keys = c.keys, auth = c.auth ?: "none",
    canSignIn = c.canSignIn, needsReconnect = c.needsReconnect, health = c.health,
)
