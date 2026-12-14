package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Attachment
import com.codync.android.core.Bot
import com.codync.android.core.LibraryItem
import com.codync.android.core.LibraryPeriod
import com.codync.android.core.LinkState
import com.codync.android.core.Artifact
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle

/**
 * A chat's Library, on its bot's details (docs/features/artifacts.md): the artifacts its bot published and the files shared
 * in it, newest first by day. Each opens as it does in the chat.
 */
@Composable internal fun LibraryView(bot: Bot, state: AppState, store: AppStore, open: (OpenArtifact) -> Unit) {
    val online = state.actualConnection is LinkState.Ready
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.Library))
    val epoch = state.artifactEpoch
    LaunchedEffect(bot.id, online, epoch) { if (online) store.loadLibrary(bot.id) }
    val items = state.artifacts.library(bot.id, state.library[bot.id].orEmpty())
    var naming by remember(epoch) { mutableStateOf<Naming?>(null) }
    var image by remember(epoch) { mutableStateOf<Attachment?>(null) }
    var preview by remember(epoch) { mutableStateOf<PreviewTarget?>(null) }
    Column(Modifier.fillMaxWidth()) {
        when {
            items.isNotEmpty() -> Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
                for ((period, members) in LibraryPeriod.sections(items)) Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    SectionHeading(period.title, Modifier.padding(start = 2.dp))
                    Column(Modifier.fillMaxWidth().cardGroup()) {
                        for ((index, item) in members.withIndex()) {
                            if (index > 0) Hairline(Modifier.padding(horizontal = 16.dp))
                            when (item) {
                                is LibraryItem.ArtifactItem -> {
                                    val artifact = item.artifact
                                    ArtifactRow(artifact, { open(OpenArtifact(bot.id, artifact.id, artifact.title, artifact.entryId)) },
                                        { naming = Naming("Rename artifact", artifact.title) { store.renameArtifact(bot.id, artifact.id, it) } }) {
                                        store.shareArtifact(bot.id, artifact.id, artifact.title)
                                    }
                                }
                                is LibraryItem.FileItem -> FileRow(item, bot.id, state, store) { preview = PreviewTarget(item.entryId, item.file) }
                                is LibraryItem.AttachmentItem -> AttachmentRow(item.file, bot.id, state, store) { image = item.file }
                            }
                        }
                    }
                }
            }
            "library:${bot.id}:$epoch" in state.busy -> Box(Modifier.fillMaxWidth().padding(top = 40.dp), contentAlignment = Alignment.Center) { Spinner(20.dp) }
            else -> EmptyLibrary(bot.name)
        }
    }
    NameDialog(naming, "Artifact title", { naming = null })
    AttachmentImageSheet(image, bot.id, null, state, store) { image = null }
    FilePreviewSheet(preview, bot.id, state, store) { preview = null }
}

/** One row of the Library: what it is on the left, its name and detail. */
@Composable private fun LibraryRow(modifier: Modifier, leading: @Composable () -> Unit, content: @Composable RowScope.() -> Unit) {
    Row(modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) { leading() }
        content()
    }
}

/** An artifact: tapping opens it, holding opens its menu. */
@Composable private fun ArtifactRow(artifact: Artifact, open: () -> Unit, rename: () -> Unit, share: () -> Unit) {
    LibraryRow(Modifier.contextActions(onClick = open) {
        listOf(MenuItem("Open", icon = "arrow.up.right", action = open), MenuItem("Rename artifact", icon = "pencil", action = rename),
            MenuItem("Share artifact", icon = "square.and.arrow.up", action = share))
    }, { Symbol("chart.bar.doc.horizontal", size = 22.dp, tint = Palette.secondary) }) {
        Text(artifact.title, Modifier.weight(1f), style = Type.system(13f), color = Palette.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}

/** A file the bot shared: tapping previews it, or saves one without a preview to Downloads (again: cancels); holding
 *  offers Preview, Download and Share. */
@Composable private fun FileRow(item: LibraryItem.FileItem, botId: String, state: AppState, store: AppStore, open: () -> Unit) {
    val download = state.fileDownloads[item.file.id]
    val save = { store.toggleFile(item.entryId, botId, item.file) }
    val busy = download is FileDownloadState.Downloading
    val preview = open.takeIf { item.file.previewKind != null }
    LibraryRow(Modifier.contextActions(onClick = preview ?: save) {
        previewItems(preview) + listOf(downloadItem(busy, save)) + shareItems(busy) { store.shareFile(item.entryId, botId, item.file) }
    },
        { Symbol(AttachmentIcon.symbol(item.file.name), size = 22.dp, tint = Palette.secondary) }) {
        NameAndDetail(item.file.name, detail(item.file, download, tr = translator()))
    }
}

/** A file the user attached: an image opens full size, as in the chat; another file only shows. */
@Composable private fun AttachmentRow(file: Attachment, botId: String, state: AppState, store: AppStore, openImage: () -> Unit) {
    if (file.isImage) LibraryRow(Modifier.plainButton(action = openImage), {
        AttachmentImage(file, botId, 144, state, store, Modifier.size(36.dp).clip(RoundedRectangle(8.dp)), ContentScale.Crop)
    }) { NameAndDetail(file.name, formatBytes(file.size)) }
    else LibraryRow(Modifier.semantics(mergeDescendants = true) {}, { Symbol(AttachmentIcon.symbol(file.name), size = 22.dp, tint = Palette.secondary) }) {
        NameAndDetail(file.name, formatBytes(file.size))
    }
}

@Composable private fun RowScope.NameAndDetail(name: String, detail: String) {
    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(name, style = Type.system(13f), color = Palette.text, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
        Text(detail, style = Type.caption2, color = Palette.secondary)
    }
}

@Composable private fun EmptyLibrary(name: String) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 32.dp, vertical = 48.dp), horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Symbol("books.vertical", size = 36.dp, tint = Palette.tertiary)
        Text(tr("Library is empty"), style = Type.headline, color = Palette.text, textAlign = TextAlign.Center)
        Text(tr("Artifacts {name} makes and files shared in this chat show here.").replace("{name}", name), style = Type.subheadline,
            color = Palette.secondary, textAlign = TextAlign.Center)
    }
}
