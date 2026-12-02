package com.codync.android

import com.codync.android.core.InstallOption
import com.codync.android.core.InstalledConnector
import com.codync.android.core.MarketConnector

// What a connector's detail sheet shows (desktop connector-detail.ts, iOS ConnectorDetail.swift): read from what is
// installed and the catalog entry only, so opening it never installs, signs in or checks anything.

/** The connection's state, as the sheet's card says it. */
internal sealed interface ConnectorStatus {
    data object Connected : ConnectorStatus
    data object NeedsSignIn : ConnectorStatus
    data class NeedsRuntime(val runtime: String) : ConnectorStatus
    data object NotConnected : ConnectorStatus

    /** `connector_detail_opened`'s `state`. */
    val event: ConnectorState get() = when (this) {
        Connected -> ConnectorState.Connected
        NeedsSignIn -> ConnectorState.NeedsSignIn
        is NeedsRuntime -> ConnectorState.NeedsRuntime
        NotConnected -> ConnectorState.NotConnected
    }

    companion object {
        fun of(installed: InstalledConnector?, option: InstallOption?): ConnectorStatus = when {
            installed != null -> if (installed.needsSignIn) NeedsSignIn else Connected
            else -> option?.missing?.let { NeedsRuntime(it) } ?: NotConnected
        }
    }
}

/** The installed connector the catalog entry [item] became, if any. */
internal fun installedFor(item: MarketConnector, installed: List<InstalledConnector>): InstalledConnector? =
    installed.firstOrNull { it.registryName == item.name }

/** The way to run the sheet starts on: the first one this computer can run, else the first. */
internal fun firstRunnable(item: MarketConnector): String =
    (item.options.firstOrNull { it.missing == null } ?: item.options.firstOrNull())?.id.orEmpty()

/** Whether Connect first shows a choice of where it runs or keys to fill in, rather than connecting at once. */
internal fun needsSetup(item: MarketConnector, option: InstallOption?): Boolean =
    item.options.size > 1 || option?.inputs?.isNotEmpty() == true
