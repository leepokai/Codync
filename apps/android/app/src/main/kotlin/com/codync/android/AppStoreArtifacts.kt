package com.codync.android

import java.io.File
import com.codync.android.core.*
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import kotlinx.serialization.json.*

// Artifacts bots publish (docs/features/artifacts.md): a chat's Library, each shown artifact's HTML (read again once a newer
// version is known), renaming and sharing.

private fun AppStore.updateArtifacts(change: (ArtifactCache) -> ArtifactCache) = mutableState.update { it.copy(artifacts = change(it.artifacts)) }

internal fun AppStore.resetArtifacts() {
    mutableState.update { it.copy(artifacts = ArtifactCache(), library = emptyMap(), artifactEpoch = it.artifactEpoch + 1) }
}

private suspend fun AppStore.checkArtifactEpoch(epoch: Int) {
    currentCoroutineContext().ensureActive()
    if (state.value.artifactEpoch != epoch) throw CancellationException()
}

private suspend fun AppStore.artifactChannel(epoch: Int) = ready().also { checkArtifactEpoch(epoch) }

private fun AppStore.artifactAction(key: String, operation: suspend (Int) -> Unit): Boolean {
    val epoch = state.value.artifactEpoch
    return action("$key:$epoch") {
        try {
            checkArtifactEpoch(epoch)
            operation(epoch)
        } catch (error: Exception) {
            checkArtifactEpoch(epoch)
            throw error
        }
    }
}

/** The `artifact` events in a batch: details only, a card or viewer showing the artifact reads its new HTML. */
internal fun AppStore.receiveArtifacts(events: List<MirrorEvent>) {
    val artifacts = events.filterIsInstance<MirrorEvent.ArtifactChanged>().map { it.artifact }
    if (artifacts.isNotEmpty()) updateArtifacts { cache -> artifacts.fold(cache, ArtifactCache::upsert) }
}

/**
 * A chat's Library, fetched when it shows: its artifacts' details join the artifact cache (events keep them current while
 * connected), its files stay listed for that chat.
 */
fun AppStore.loadLibrary(botId: String) = artifactAction("library:$botId") { epoch ->
    val response = artifactChannel(epoch).call("library", body("botId" to botId)).jsonObject
    checkArtifactEpoch(epoch)
    val items = response.getValue("items").jsonArray.mapNotNull { (it as? JsonObject)?.let(LibraryItem::decode) }
    val artifacts = items.filterIsInstance<LibraryItem.ArtifactItem>().map { it.artifact }
    mutableState.update { it.copy(library = it.library + (botId to items), artifacts = artifacts.fold(it.artifacts, ArtifactCache::upsert)) }
}

/**
 * Reads an artifact's HTML unless the newest version known (`announced`: the one its card names) is here already; one
 * published while it was read is read next. A failure stays with the artifact, for its card and viewer to show.
 */
fun AppStore.loadArtifact(botId: String, id: String, announced: Long = 0) {
    if (!state.value.artifacts.needsRead(id, announced)) return
    artifactAction("artifact:$id") { epoch ->
        updateArtifacts { it.copy(failures = it.failures - id) }
        try {
            readArtifact(botId, id, epoch)
            if (state.value.artifacts.needsRead(id)) readArtifact(botId, id, epoch)
        } catch (error: CancellationException) { throw error }
        catch (error: Exception) {
            checkArtifactEpoch(epoch)
            updateArtifacts { it.fail(id, error.message ?: "Couldn't read the artifact.") }
        }
    }
}

private suspend fun AppStore.readArtifact(botId: String, id: String, epoch: Int): String {
    val (artifact, html) = HostFiles(artifactChannel(epoch)).readArtifact(botId, id)
    checkArtifactEpoch(epoch)
    updateArtifacts { it.store(artifact, html) }
    return html
}

fun AppStore.renameArtifact(botId: String, id: String, title: String) = artifactAction("rename-artifact:$id") { epoch ->
    val response = artifactChannel(epoch).call("renameArtifact", buildJsonObject { put("botId", botId); put("artifactId", id); put("title", title) }).jsonObject
    checkArtifactEpoch(epoch)
    updateArtifacts { it.upsert(Artifact.decode(response.getValue("artifact"))) }
}

/** The system share sheet with the artifact's newest HTML as `<title>.html`. */
fun AppStore.shareArtifact(botId: String, id: String, title: String) = artifactAction("share-artifact:$id") { epoch ->
    val cache = state.value.artifacts
    val html = cache.html[id]?.takeUnless { cache.needsRead(id) }?.text ?: readArtifact(botId, id, epoch)
    val file = withContext(Dispatchers.IO) {
        File(attachments.shareFolder().apply { mkdirs() }, artifactFileName(title)).apply { writeText(html) }
    }
    checkArtifactEpoch(epoch)
    attachments.open(file, file.name)
}

/** `<title>.html`, a name the share sheet can hand out: no folders, at most 200 bytes. */
internal fun artifactFileName(title: String): String {
    var name = title.replace('/', '-').replace('\\', '-')
    while (name.toByteArray().size > MAX_NAME_BYTES - ".html".length) name = name.dropLast(1)
    return AttachmentFiles.cleanName("$name.html")
}

private const val MAX_NAME_BYTES = 200
