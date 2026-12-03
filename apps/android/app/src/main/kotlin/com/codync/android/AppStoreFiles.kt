package com.codync.android

import com.codync.android.core.*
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
 * sheet if that chat is still on screen by then. `ended` (iOS `FileDownloads.save`) hears once how the download ended,
 * saved (`null`) or failed; never on a cancel.
 */
internal fun AppStore.saveFile(entryId: String, botId: String, file: SharedFile, to: FileDestination = FileDestination.Downloads,
    ended: ((ImageError?) -> Unit)? = null) {
    val running = state.value.busy.filter { it.startsWith("file:") }
    if (running.isNotEmpty()) {
        if (downloadKey(file.id) !in running) {
            setDownload(file.id, FileDownloadState.Failed("Finish the current download first."))
            Analytics.capture(AnalyticsEvent.ChatFileSaved(to, FileSaveError.Busy))
            ended?.invoke(ImageError.Transfer)
        }
        return
    }
    action(downloadKey(file.id)) {
        val folder = withContext(Dispatchers.IO) { attachments.shareFolder() }
        val saved = try {
            setDownload(file.id, FileDownloadState.Downloading(0))
            HostFiles(ready()).downloadShared(entryId, file, folder) { setDownload(file.id, FileDownloadState.Downloading(it)) }
        } catch (cancelled: CancellationException) {
            setDownload(file.id, null)
            throw cancelled
        } catch (error: Exception) {
            setDownload(file.id, FileDownloadState.Failed(error.message ?: "Couldn't download the file."))
            Analytics.capture(AnalyticsEvent.ChatFileSaved(to, FileSaveError.Transfer))
            ended?.invoke(ImageError.Transfer)
            return@action
        }
        ended?.invoke(null)
        val failure = when (to) {
            FileDestination.Downloads -> try {
                withContext(Dispatchers.IO) { attachments.saveToDownloads(saved, file.name); folder.deleteRecursively() }
                null
            } catch (error: Exception) {
                android.util.Log.w("Codync", "Save to Downloads failed: ${error.javaClass.simpleName}")
                FileSaveError.Write to "Couldn't save the file to Downloads."
            }
            FileDestination.Share -> try {
                if (showing(botId)) attachments.open(saved, file.name)
                null
            } catch (error: Exception) {
                android.util.Log.w("Codync", "Share sheet failed: ${error.javaClass.simpleName}")
                FileSaveError.Share to "Couldn't open the share sheet."
            }
        }
        setDownload(file.id, failure?.let { FileDownloadState.Failed(it.second) } ?: FileDownloadState.Saved(to))
        Analytics.capture(AnalyticsEvent.ChatFileSaved(to, failure?.first))
    }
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
