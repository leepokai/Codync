package com.codync.android

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.codync.android.core.FilePreview
import com.codync.android.core.HostFiles
import com.codync.android.core.SharedFile
import com.codync.android.core.isPdf
import com.codync.android.core.previewLines
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.withContext

internal sealed interface PreviewState {
    data class Loading(val received: Long) : PreviewState
    data class Failed(val message: String) : PreviewState
    data object Unsupported : PreviewState
    data class Pdf(val document: PdfDocument) : PreviewState
    data class Lines(val lines: List<String>) : PreviewState
}

/** One opening of a shared file's preview: the transfer, the temporary copy and what the sheet shows of it. */
internal class PreviewLoader(private val context: Context, private val store: AppStore, private val entryId: String,
    private val file: SharedFile, private val kind: FilePreview) {
    var shown by mutableStateOf<PreviewState>(PreviewState.Loading(0))
        private set

    /** One event per opening, on how it first ended. */
    private var reported = false

    /** Reads the file and shows it, until cancelled: the document is closed and the copy deleted then. */
    suspend fun load(online: Boolean) {
        shown = PreviewState.Loading(0)
        var folder: File? = null
        var document: PdfDocument? = null
        try {
            val target = withContext(Dispatchers.IO) { store.attachments.previewFolder() }.also { folder = it }
            val saved = HostFiles(store.ready()).downloadShared(entryId, file, target) { shown = PreviewState.Loading(it) }
            shown = when (kind) {
                FilePreview.Pdf -> {
                    document = if (withContext(Dispatchers.IO) { isPdf(saved.head()) }) PdfDocument.open(context, saved) else null
                    document?.let(PreviewState::Pdf)
                }
                FilePreview.Text -> withContext(Dispatchers.IO) { previewLines(saved.readBytes()) }?.let(PreviewState::Lines)
            } ?: PreviewState.Unsupported
            // A PDF has opened only once a page is drawn ([drawn]).
            when (shown) {
                PreviewState.Unsupported -> report(PreviewError.Content)
                is PreviewState.Lines -> report(null)
                else -> Unit
            }
            awaitCancellation()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            android.util.Log.w("Codync", "Couldn't preview a file: ${error.javaClass.simpleName}")
            shown = PreviewState.Failed(if (online) error.message.orEmpty() else "Connect to this computer to preview the file.")
            report(PreviewError.Load)
        } finally {
            document?.close()
            withContext(NonCancellable + Dispatchers.IO) { folder?.deleteRecursively() }
        }
    }

    fun drawn() = report(null)

    /** A page that can't be drawn ends the preview. */
    fun broken() {
        report(PreviewError.Content)
        shown = PreviewState.Unsupported
    }

    private fun report(error: PreviewError?) {
        if (!reported) Analytics.capture(AnalyticsEvent.FilePreviewOpened(kind, error))
        reported = true
    }
}

/** The first bytes, enough to tell what the file is. */
private fun File.head(): ByteArray = inputStream().use { input ->
    val head = ByteArray(5)
    head.copyOf(maxOf(0, input.read(head)))
}
