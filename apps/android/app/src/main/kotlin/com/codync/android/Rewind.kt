package com.codync.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import com.codync.android.core.AppVersion
import com.codync.android.core.Entry
import com.codync.android.design.ConfirmationDialog
import com.codync.android.design.DialogAction
import com.codync.android.design.MenuItem
import com.codync.android.design.tr
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

// Rewind (iOS `RewindDialog`, `BotStore.rewind`): the user takes a chat back to one of their own messages.

/** The first host that rewinds a chat (`rewind`, `rewindPoint`). */
private const val REWIND_HOST = "2.57.2"

/** Whether the computer's host rewinds a chat; an older one has no such method, so nothing offers it. False before its `hello`. */
internal val AppState.rewinds: Boolean
    get() = hello?.text("version")?.let { !AppVersion.isBelow(it, REWIND_HOST) } == true

/** One of the user's own messages that went out: a rewind can go back to it. */
internal val Entry.isRewindable: Boolean
    get() = kind == "user" && data.text("from") != "host" && !isRemoved && (status ?: "sent") !in setOf("queued", "sending", "failed")

/** A message to rewind to: in a task's thread ([taskId], with the bot's id), or the bot's chat; [draftKey] is the box its text goes back to. */
internal data class RewindTarget(val entry: Entry, val botId: String, val taskId: String?, val draftKey: String)

/** Rewind to here, in a message's long-press menu. */
internal fun rewindItem(rewind: () -> Unit) = MenuItem("Rewind to here", icon = "clock.arrow.circlepath", action = rewind)

/** The message box after a rewind: the rewound message's [text], and after it an unsent [draft] that was there. */
internal fun refilled(text: String, draft: String?): String {
    val kept = draft?.trim().orEmpty()
    return when {
        kept.isEmpty() -> text
        text.isEmpty() -> kept
        else -> "$text\n\n$kept"
    }
}

private fun RewindTarget.body(folder: Boolean? = null) = buildJsonObject {
    put("botId", botId)
    put("entryId", entry.id)
    taskId?.let { put("taskId", it) }
    folder?.let { put("folder", it) }
}

/** Whether a rewind to [target] can take the bot's folder back too (`rewindPoint`); false when that can't be read. */
internal suspend fun AppStore.rewindPoint(target: RewindTarget): Boolean =
    runCatching { hostCall("rewindPoint", target.body()).jsonObject["folder"]?.jsonPrimitive?.booleanOrNull == true }.getOrDefault(false)

/**
 * Takes the chat back to [target]'s message (`rewind`): sync takes it and what followed out of every client, and its text goes
 * back to the message box, before an unsent draft. With [folder] the bot's folder goes back too; the error dialog says when it couldn't.
 */
internal fun AppStore.rewind(target: RewindTarget, folder: Boolean) = action("rewind:" + target.entry.id) {
    val done = hostCall("rewind", target.body(folder)).jsonObject
    val text = done["text"]?.jsonPrimitive?.content.orEmpty()
    editDraft(target.draftKey, refilled(text, state.value.drafts[target.draftKey]?.text))
    when (done["folder"]?.jsonPrimitive?.content) {
        "unavailable" -> showError(Exception("The chat was rewound. The bot's folder has no saved version from then, so it stayed as it is."))
        "failed" -> showError(Exception("The chat was rewound, but the bot's folder couldn't go back."))
    }
}

/**
 * Asks before a rewind: the message and everything after it leave the chat, its text comes back to the message box, and
 * what left the chat stays. When the bot's folder has a version from then, a second button takes it back too.
 */
@Composable internal fun RewindDialog(target: RewindTarget?, store: AppStore, dismiss: () -> Unit) {
    var folder by remember { mutableStateOf(false) }
    LaunchedEffect(target?.entry?.id) {
        folder = false
        if (target != null) folder = store.rewindPoint(target)
    }
    val message = listOfNotNull(
        tr("This message and everything after it leave the chat, and its text comes back to your message box."),
        tr("Messages to other bots, tasks, routines and files made since stay."),
        if (folder) tr("Rewind with folder also brings the bot's folder back to how it was then.") else null,
    ).joinToString(" ")
    ConfirmationDialog("Rewind to this message?", target != null, dismiss, message) {
        val shown = target ?: return@ConfirmationDialog emptyList()
        listOfNotNull(
            if (folder) DialogAction("Rewind with folder") { store.rewind(shown, folder = true) } else null,
            DialogAction("Rewind") { store.rewind(shown, folder = false) },
        )
    }
}
