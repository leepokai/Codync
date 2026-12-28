package com.codync.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import kotlinx.coroutines.delay

/** A thread's setting as its model panel shows it ([value], the pick being sent until its row shows it) and [set]. */
internal class ThreadOptionDraft<T>(val value: T, val set: (T) -> Unit)

/** The value sent last, until the thread's row shows it. */
private class Sent<T>(val value: T)

/**
 * One setting of a thread's model panel's footer (its permissions, Fast mode, summarizing; iOS `ThreadModelChip`'s), as
 * [ThreadModelChip] sends its model: a pick shows at once and is sent a moment after ([send], only once the save before it
 * of the same setting is back, [busy], and with the computer [online]); the row as [saved] shows a change made elsewhere
 * while none is out. A refused one ([send]'s callback gets why) goes back to the row's and [failed] says why.
 */
@Composable internal fun <T> rememberThreadOption(saved: T, key: Any, busy: Boolean, online: Boolean, failed: (String) -> Unit,
    send: (T, (String?) -> Unit) -> Boolean): ThreadOptionDraft<T> {
    var draft by remember(key) { mutableStateOf(saved) }
    var sent by remember(key) { mutableStateOf<Sent<T>?>(null) }
    val row by rememberUpdatedState(saved)
    LaunchedEffect(saved) {
        // The row shows the pick sent: a newer pick made since stays to be sent. Nothing out: a change from elsewhere.
        val out = sent
        if (out == null) draft = saved else if (out.value == saved) sent = null
    }
    LaunchedEffect(draft, saved, busy, online) {
        val base = sent.let { if (it != null) it.value else saved }
        if (busy || !online || draft == base) return@LaunchedEffect
        delay(SEND_DELAY_MILLIS)
        val pick = draft
        sent = Sent(pick)
        val started = send(pick) { error ->
            if (error == null) return@send
            if (sent?.value == pick) sent = null
            draft = row
            failed(error)
        }
        if (!started && sent?.value == pick) sent = null
    }
    return ThreadOptionDraft(draft) { draft = it }
}

/** How long a pick waits before it's sent, as a model pick does: the next pick in a row replaces it. */
private const val SEND_DELAY_MILLIS = 600L
