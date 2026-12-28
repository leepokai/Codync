package com.codync.android

import android.Manifest
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import com.codync.android.core.NotificationLevel
import com.codync.android.design.*

/** System permission gates the computer preference without changing its saved value. */
@Composable internal fun ComputerNotificationsRow(level: NotificationLevel, levels: Boolean?, onChange: (NotificationLevel) -> Unit) {
    val context = LocalContext.current
    var permissionResult by remember { mutableStateOf<Boolean?>(null) }
    val allowedOnResume = rememberOnResume {
        permissionResult = null
        notificationsAllowed(context)
    }
    val request = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        notificationsAnswered(context, granted, PromptSource.Settings)
        permissionResult = notificationsAllowed(context)
        if (granted) PushDelivery.schedule(context)
    }
    ComputerNotificationsControl(level, levels, permissionResult ?: allowedOnResume, onChange) {
        if (!PushPreferences.asked(context) && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            request.launch(Manifest.permission.POST_NOTIFICATIONS)
        } else {
            openNotificationSettings(context)
        }
    }
}

/**
 * [levels]: the computer filters by level, so the menu; an older one only takes on or off. A level the switch can't say
 * keeps its menu while the computer hasn't said whether it has levels (null); one that said it has none gets the switch.
 */
@Composable internal fun ComputerNotificationsControl(
    level: NotificationLevel,
    levels: Boolean?,
    allowed: Boolean,
    onChange: (NotificationLevel) -> Unit,
    openPermission: () -> Unit,
) {
    when {
        !allowed -> Column(Modifier.fillMaxWidth().plainButton(action = openPermission)) {
            RowLabel("Push notifications", "bell", chevron = true)
            Text(tr("Turn on notifications in Settings"), style = Type.footnote, color = Palette.secondary)
        }
        levels == true || (levels == null && !level.fitsSwitch) -> Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            // A long level name doesn't fit beside the title: the menu moves under it rather than breaking the word.
            FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween,
                verticalArrangement = Arrangement.spacedBy(8.dp), itemVerticalAlignment = Alignment.CenterVertically) {
                // Its own width, not the line's: the title then shares the line with a menu that fits.
                RowLabel("Push notifications", "bell", modifier = Modifier.width(IntrinsicSize.Max))
                Box(Modifier.weight(1f).width(IntrinsicSize.Max), contentAlignment = Alignment.CenterEnd) {
                    NotificationLevelMenu(level.wire, NotificationLevel.entries, "Push notifications") { picked ->
                        picked?.let(onChange)
                    }
                }
            }
            Text(tr(level.summary), style = Type.footnote, color = Palette.secondary)
        }
        else -> CodyncSwitch(level != NotificationLevel.Off, { onChange(if (it) NotificationLevel.All else NotificationLevel.Off) },
            Modifier.fillMaxWidth()) {
            RowLabel("Push notifications", "bell", modifier = Modifier.weight(1f))
        }
    }
}
