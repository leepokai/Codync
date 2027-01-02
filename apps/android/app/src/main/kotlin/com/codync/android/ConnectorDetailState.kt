package com.codync.android

import com.codync.android.core.InstallOption
import com.codync.android.core.InstalledConnector
import com.codync.android.core.MarketConnector

// What a connector's detail sheet shows and what its Connect does (desktop connector-detail.ts, iOS
// ConnectorDetail.swift): read from what is installed and the catalog entry only, so opening it never installs, signs in
// or checks anything.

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
        /** [failed]: a Connect on the sheet failed, so a connector it saved isn't connected yet. */
        fun of(installed: InstalledConnector?, option: InstallOption?, failed: Boolean = false): ConnectorStatus = when {
            installed?.needsSignIn == true -> NeedsSignIn
            installed != null && !failed -> Connected
            else -> option?.missing?.let { NeedsRuntime(it) } ?: NotConnected
        }
    }
}

/** What a Connect tap does: show where it runs and its keys, install, or sign in / finish the saved connector. */
internal sealed interface ConnectAction {
    data object SetUp : ConnectAction
    data class Install(val option: InstallOption) : ConnectAction
    data class Settle(val connector: InstalledConnector) : ConnectAction

    /** `connector_connect_tapped`'s `step`. */
    val step: ConnectStep get() = when (this) {
        SetUp -> ConnectStep.Setup
        is Install -> ConnectStep.Install
        is Settle -> if (connector.connectSignsIn) ConnectStep.SignIn else ConnectStep.Install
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

/**
 * What Connect does next; null when there is no way to run it. [reinstall]: a Connect on the sheet installed it and then
 * failed, so the next one installs again (the host keeps the connector it saved unless new values or another way to run
 * it come in). One installed before the sheet opened is only signed in or checked again, never replaced by the sheet's
 * way to run.
 */
internal fun connectAction(item: MarketConnector, installed: InstalledConnector?, option: InstallOption?, settingUp: Boolean,
    reinstall: Boolean): ConnectAction? = when {
    installed != null && !reinstall -> ConnectAction.Settle(installed)
    option == null -> null
    !settingUp && needsSetup(item, option) -> ConnectAction.SetUp
    else -> ConnectAction.Install(option)
}

/**
 * Whether Connect is off: the way to run needs a runtime the computer lacks, or keys are missing. After a failed try,
 * Connect with nothing typed tries the connector it saved again.
 */
internal fun connectBlocked(status: ConnectorStatus, option: InstallOption?, values: Map<String, String>, settingUp: Boolean,
    installed: InstalledConnector?): Boolean {
    val retrying = installed != null && values.values.all { it.isEmpty() }
    return status is ConnectorStatus.NeedsRuntime || (settingUp && option?.complete(values) != true && !retrying)
}
