package com.codync.android

import android.content.ClipData
import android.content.ClipDescription
import android.os.Build
import android.os.PersistableBundle
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.RoutineWebhook
import com.codync.android.design.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** A saved webhook routine's address and key: copy either, reveal or replace the key (iOS `RoutineWebhookPanel`). */
@Composable internal fun RoutineWebhookPanel(botId: String, id: String, online: Boolean, store: AppStore) {
    var webhook by remember(id) { mutableStateOf<RoutineWebhook?>(null) }
    var showKey by remember(id) { mutableStateOf(false) }
    var confirm by remember(id) { mutableStateOf(false) }
    var rotating by remember(id) { mutableStateOf(false) }
    var error by remember(id) { mutableStateOf<String?>(null) }
    var copied by remember(id) { mutableStateOf<String?>(null) }
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    suspend fun load(rotate: Boolean) {
        rotating = rotate
        try {
            webhook = store.routineWebhook(botId, id, rotate); error = null
            if (rotate) { copied = null; showKey = true }
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { error = failure.message ?: "Connect to this computer to see the webhook." }
        finally { rotating = false }
    }
    LaunchedEffect(id) { load(false) }
    fun copy(field: String, value: RoutineWebhook) = scope.launch {
        val clip = ClipData.newPlainText("Routine $field", if (field == "key") value.key else value.url ?: value.localUrl)
        // Keys stay out of the clipboard preview.
        if (field == "key" && Build.VERSION.SDK_INT >= 33) clip.description.extras = PersistableBundle().apply { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true) }
        clipboard.setClipEntry(ClipEntry(clip)); copied = field
    }
    Column(verticalArrangement = Arrangement.spacedBy(Space.s12)) {
        val value = webhook
        when {
            value != null -> {
                WebhookValue(if (value.url == null) "Local URL" else "URL", value.url ?: value.localUrl) {
                    IconButton(if (copied == "url") "Copied" else "Copy", if (copied == "url") "checkmark" else "doc.on.doc") { copy("url", value) }
                }
                Hairline()
                WebhookValue("Key", if (showKey) value.key else "•".repeat(16)) {
                    IconButton(if (showKey) "Hide key" else "Show key", if (showKey) "eye.slash" else "eye") { showKey = !showKey }
                    IconButton("Replace key", "arrow.triangle.2.circlepath", enabled = !rotating && online) { confirm = true }
                    IconButton(if (copied == "key") "Copied" else "Copy", if (copied == "key") "checkmark" else "doc.on.doc") { copy("key", value) }
                }
                RoutineNote(if (value.url == null && value.needsAccount) "This computer isn't in an account, so only it can send to this address. Add it to your account for a public one."
                    else if (value.url == null) "The Codync cloud is off, so only this computer can send to it."
                    else "POST with Authorization: Bearer <key>. For GitHub, use content type application/json and the key as the secret. " +
                        "Deliveries wait up to 72 hours while this computer is off. They pass through the Codync cloud, which can read them.")
            }
            error != null -> Text(tr(error.orEmpty()), style = Type.caption, color = Palette.danger)
            else -> RoutineNote("Loading webhook…")
        }
    }
    ConfirmationDialog("Replace the key?", confirm, { confirm = false }, "Senders using the current key stop working until they get the new one.") {
        listOf(DialogAction("Replace key", destructive = true) { scope.launch { load(true) } })
    }
}

/** A row of the trigger's group: its label over the selectable monospaced value, then its buttons. */
@Composable private fun WebhookValue(label: String, text: String, buttons: @Composable () -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(tr(label), style = Type.caption, color = Palette.tertiary)
            SelectionContainer { Text(text, style = Type.footnote.monospaced, color = Palette.secondary, maxLines = 2, overflow = TextOverflow.MiddleEllipsis) }
        }
        // Only the buttons reach toward the card's edge; the label lines up with the group's other rows.
        Row(Modifier.offset(x = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) { buttons() }
    }
}
