package com.codync.android

import com.codync.android.core.*
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import kotlinx.serialization.json.*

// Push registration, notification settings and the links notifications and widgets open.

fun AppStore.syncPush() = action("push") {
    val active = channel?.takeIf { it.state.value is LinkState.Ready } ?: return@action
    try { PushDelivery.sync(application, local, state.value.computer, active) }
    catch (error: CancellationException) { throw error }
    catch (_: Exception) { PushDelivery.schedule(application) }
}

/** Saved with the computer on this phone (iOS `AccountStore.setNotifications`). */
fun AppStore.notificationLevel(level: NotificationLevel) = action("notificationSettings") {
    changeComputer { it.copy(notificationLevel = level) }
    // An older host's switch only takes on or off.
    Analytics.capture(if (state.value.notificationLevels) AnalyticsEvent.NotificationLevelSet(level)
        else AnalyticsEvent.SettingChanged(PhoneSetting.Push, level != NotificationLevel.Off))
    if (level == NotificationLevel.Off) NotificationDisplay.cancel(application, 1, "${local.referenceId}/$id/")
    syncPush(); PushDelivery.schedule(application)
}
