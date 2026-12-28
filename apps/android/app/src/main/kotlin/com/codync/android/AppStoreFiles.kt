package com.codync.android

import com.codync.android.core.*
import java.io.File
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*

// Files a bot shares in a chat (iOS `FileDownloads`): one download at a time, checked against its SHA-256, then saved
// to the phone's Downloads (Download) or handed to the system share sheet (Share). iOS has one action, since its share
// sheet holds Save to Files and Save Image; Android's holds no save, so Download saves and Share is its own action.

/** Where a shared file's download is, as iOS `FileDownloads.State`. */
sealed interface FileDownloadState {
    data class Downloading(val received: Long) : FileDownloadState
    data class Saved(val to: FileDestination) : FileDownloadState
    data class Failed(val message: String) : FileDownloadState
}

/** What a shared file's download ends in: a copy in Downloads/Codync, or the share sheet. */
enum class FileDestination { Downloads, Share }

private fun downloadKey(fileId: String) = "file:$fileId"

/**
 * Downloads `file` (shared in message `entryId` of chat `botId`) and saves it to Downloads, or ([to] Share) opens the share
 * sheet if that chat is still on screen by then. `ended` (iOS `FileDownloads.save`) hears once how it ended, saved (`null`)
 * or failed; never on a cancel.
 */
internal fun AppStore.saveFile(entryId: String, botId: String, file: SharedFile, to: FileDestination = FileDestination.Downloads,
    ended: ((FileSaveError?) -> Unit)? = null) {
    val running = state.value.busy.filter { it.startsWith("file:") }
    if (running.isNotEmpty()) {
        if (downloadKey(file.id) !in running) endSave(file.id, to, FileSaveError.Busy, ended)
        return
    }
    action(downloadKey(file.id)) {
        val failure = try {
            val folder = withContext(Dispatchers.IO) { attachments.shareFolder() }
            setDownload(file.id, FileDownloadState.Downloading(0))
            val saved = HostFiles(ready()).downloadShared(entryId, file, folder) { setDownload(file.id, FileDownloadState.Downloading(it)) }
            deliver(saved, folder, file, botId, to)
        } catch (cancelled: CancellationException) {
            setDownload(file.id, null)
            throw cancelled
        } catch (error: Exception) {
            setDownload(file.id, FileDownloadState.Failed(error.message ?: FileSaveError.Transfer.message))
            Analytics.capture(AnalyticsEvent.ChatFileSaved(to, FileSaveError.Transfer))
            ended?.invoke(FileSaveError.Transfer)
            return@action
        }
        // A Share whose chat was left before its download ended opens no sheet, so it reports nothing.
        if (failure == null && to == FileDestination.Share && !showing(botId)) setDownload(file.id, FileDownloadState.Saved(to))
        else endSave(file.id, to, failure, ended)
    }
}

/** Hands a downloaded file to [to]: a copy in Downloads (its temporary folder deleted after), or the share sheet if the chat is
 *  on screen. Returns why that failed. */
private suspend fun AppStore.deliver(saved: File, folder: File, file: SharedFile, botId: String, to: FileDestination): FileSaveError? =
    when (to) {
        FileDestination.Downloads -> try {
            withContext(Dispatchers.IO) {
                try { attachments.saveToDownloads(saved, file.name) } finally { folder.deleteRecursively() }
            }
            null
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            android.util.Log.w("Codync", "Save to Downloads failed: ${error.javaClass.simpleName}")
            FileSaveError.Write
        }
        FileDestination.Share -> try {
            if (showing(botId)) attachments.open(saved, file.name)
            null
        } catch (error: Exception) {
            android.util.Log.w("Codync", "Share sheet failed: ${error.javaClass.simpleName}")
            FileSaveError.Share
        }
    }

/** Shows and reports how a save ended. */
private fun AppStore.endSave(fileId: String, to: FileDestination, failure: FileSaveError?, ended: ((FileSaveError?) -> Unit)?) {
    setDownload(fileId, failure?.let { FileDownloadState.Failed(it.message) } ?: FileDownloadState.Saved(to))
    Analytics.capture(AnalyticsEvent.ChatFileSaved(to, failure))
    ended?.invoke(failure)
}

/** A file's one download control (iOS `FileDownloads.toggle`): saves it to Downloads, or cancels the download under way. */
fun AppStore.toggleFile(entryId: String, botId: String, file: SharedFile) =
    if (state.value.fileDownloads[file.id] is FileDownloadState.Downloading) cancelFile(file.id) else saveFile(entryId, botId, file)

/** A file's Share: downloads it into the share sheet. */
fun AppStore.shareFile(entryId: String, botId: String, file: SharedFile) = saveFile(entryId, botId, file, FileDestination.Share)

fun AppStore.cancelFile(fileId: String) {
    actions[downloadKey(fileId)]?.cancel()
    setDownload(fileId, null)
}

private fun AppStore.setDownload(fileId: String, download: FileDownloadState?) = mutableState.update {
    it.copy(fileDownloads = if (download == null) it.fileDownloads - fileId else it.fileDownloads + (fileId to download))
}

/** The chat is the one open. */
private fun AppStore.showing(botId: String): Boolean = foreground && state.value.selectedBot == botId
