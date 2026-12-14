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

internal data class ArtifactScope(val epoch: Int, val connection: Long) {
    fun actionKey(key: String) = "$key:$epoch:$connection"
}

internal fun AppState.artifactScope() = ArtifactScope(artifactEpoch, connectionEpoch)

private class ArtifactLink(val channel: EncryptedChannel, val ready: LinkState.Ready, val scope: ArtifactScope)

private fun AppStore.checkArtifactLink(link: ArtifactLink) {
    if (link.scope != state.value.artifactScope() || channel !== link.channel || link.channel.state.value !== link.ready) {
        throw CancellationException()
    }
}

private suspend fun AppStore.artifactCall(link: ArtifactLink, method: String, body: JsonObject, timeout: Long = 20_000): JsonElement =
    link.channel.callOnLink(method, link.ready, timeout) { checkArtifactLink(link); body }.also {
        currentCoroutineContext().ensureActive()
        checkArtifactLink(link)
    }

private fun AppStore.artifactAction(key: String, operation: suspend (ArtifactLink) -> Unit): Boolean {
    val scope = state.value.artifactScope()
    return action(scope.actionKey(key)) { withArtifactLink(scope, operation) }
}

private suspend fun AppStore.withArtifactLink(scope: ArtifactScope, operation: suspend (ArtifactLink) -> Unit) {
    val link = waitForReady { active, ready ->
        val current = state.value.artifactScope()
        if (current.epoch != scope.epoch) throw CancellationException()
        // The stream's opening hello must rule out a hard restore before we merge a reply.
        if (ready === historyLink) ArtifactLink(active, ready, current) else null
    }
    try {
        checkArtifactLink(link)
        operation(link)
    } catch (error: Exception) {
        checkArtifactLink(link)
        throw error
    }
}

/** The `artifact` events in a batch: details only, a card or viewer showing the artifact reads its new HTML. */
internal fun AppStore.receiveArtifacts(events: List<MirrorEvent>, capture: ((AnalyticsEvent) -> Unit)? = Analytics::capture) {
    val artifacts = events.filterIsInstance<MirrorEvent.ArtifactChanged>().map { it.artifact }
    if (artifacts.isNotEmpty()) mergeArtifacts(state.value.artifactScope(), artifacts, capture) { current, cache -> current.copy(artifacts = cache) }
}

/**
 * A chat's Library, fetched when it shows: its artifacts' details join the artifact cache (events keep them current while
 * connected), its files stay listed for that chat.
 */
fun AppStore.loadLibrary(botId: String) = artifactAction("library:$botId") { link ->
    val response = artifactCall(link, "library", body("botId" to botId)).jsonObject
    receiveLibrary(botId, link.scope, response)
}

internal fun AppStore.receiveLibrary(botId: String, scope: ArtifactScope, response: JsonObject, capture: (AnalyticsEvent) -> Unit = Analytics::capture) {
    val items = response.getValue("items").jsonArray.mapNotNull { (it as? JsonObject)?.let(LibraryItem::decode) }
    val artifacts = items.filterIsInstance<LibraryItem.ArtifactItem>().map { it.artifact }
    mergeArtifacts(scope, artifacts, capture) { current, cache -> current.copy(library = current.library + (botId to items), artifacts = cache) }
}

private fun AppStore.mergeArtifacts(
    scope: ArtifactScope, artifacts: List<Artifact>, capture: ((AnalyticsEvent) -> Unit)?, change: (AppState, ArtifactCache) -> AppState,
) {
    val before = mutableState.getAndUpdate { current ->
        if (scope != current.artifactScope()) current else change(current, artifacts.fold(current.artifacts) { cache, artifact ->
            cache.upsert(artifact, scope.connection)
        })
    }
    if (capture != null && scope == before.artifactScope() && artifacts.distinctBy { it.id }.any { before.artifacts.titleRevisionRegressed(it, scope.connection) }) {
        capture(AnalyticsEvent.LibraryTitleRevisionRegressed)
    }
}

/**
 * Reads an artifact's HTML unless the newest version known (`announced`: the one its card names) is here already; one
 * published while it was read is read next. A failure stays with the artifact, for its card and viewer to show.
 */
fun AppStore.loadArtifact(botId: String, id: String, announced: Long = 0) {
    val current = state.value
    if (!current.artifacts.needsRead(id, announced, current.connectionEpoch)) return
    artifactAction("artifact:$id") { link ->
        if (!state.value.artifacts.needsRead(id, announced, link.scope.connection)) return@artifactAction
        updateArtifacts { it.copy(failures = it.failures - id) }
        try {
            readArtifact(botId, id, link)
            if (state.value.artifacts.needsRead(id, announced, link.scope.connection)) readArtifact(botId, id, link)
        } catch (error: CancellationException) { throw error }
        catch (error: Exception) {
            checkArtifactLink(link)
            updateArtifacts { it.fail(id, error.message ?: "Couldn't read the artifact.") }
        }
    }
}

private suspend fun AppStore.readArtifact(botId: String, id: String, link: ArtifactLink) {
    val (artifact, html) = HostFiles { method, body, timeout -> artifactCall(link, method, body, timeout) }.readArtifact(botId, id)
    currentCoroutineContext().ensureActive()
    checkArtifactLink(link)
    val before = mutableState.getAndUpdate { it.copy(artifacts = it.artifacts.store(artifact, html, link.scope.connection)) }
    if (before.artifacts.titleRevisionRegressed(artifact, link.scope.connection)) Analytics.capture(AnalyticsEvent.LibraryTitleRevisionRegressed)
}

fun AppStore.renameArtifact(botId: String, id: String, title: String) = artifactAction("rename-artifact:$id") { link ->
    val response = artifactCall(link, "renameArtifact", body("botId" to botId, "artifactId" to id, "title" to title)).jsonObject
    updateArtifacts { it.upsert(Artifact.decode(response.getValue("artifact")), link.scope.connection) }
}

/** The system share sheet with the artifact's newest HTML as `<title>.html`. */
internal fun AppStore.shareArtifact(
    botId: String,
    target: OpenArtifact,
    capture: (AnalyticsEvent) -> Unit = Analytics::capture,
    open: (File) -> Unit = { attachments.open(it, it.name) },
): Boolean {
    val scope = state.value.artifactScope()
    if (scope.epoch != target.epoch) return false
    val card = target.card
    val id = card.id

    return action(scope.actionKey("share-artifact:$id")) {
        val cached = offlineArtifactHtml(card)
        if (cached != null) {
            val file = writeArtifactFile(state.value.artifacts.title(card), cached.text)
            if (scope != state.value.artifactScope() || offlineArtifactHtml(card) != cached) throw CancellationException()
            open(file)
            capture(AnalyticsEvent.ArtifactOfflineExportUsed)
        } else withArtifactLink(scope) { link ->
            if (state.value.artifacts.needsRead(id, card.updatedAt, link.scope.connection)) readArtifact(botId, id, link)
            val artifacts = state.value.artifacts
            val html = checkNotNull(artifacts.matchingHtml(id, card.updatedAt)) { "Couldn't read the artifact." }
            val file = writeArtifactFile(artifacts.title(card), html.text)
            checkArtifactLink(link)
            check(state.value.artifacts.matchingHtml(id, card.updatedAt) == html) { "Couldn't read the artifact." }
            open(file)
        }
    }
}

private fun AppStore.offlineArtifactHtml(card: ArtifactCard): ArtifactHtml? {
    val current = state.value
    val link = channel?.state?.value
    // A ready link still needs the opening hello, even before its event stream is available.
    if (link is LinkState.Ready || (link as? LinkState.Failed)?.isTerminal == true ||
        (current.actualConnection as? LinkState.Failed)?.isTerminal == true) return null
    val cached = current.artifacts.matchingHtml(card.id) ?: return null
    check(cached.updatedAt >= current.artifacts.newest(card.id, card.updatedAt)) { "Connect to this computer to open the artifact" }
    return cached
}

private suspend fun AppStore.writeArtifactFile(title: String, html: String): File = withContext(Dispatchers.IO) {
    File(attachments.shareFolder().apply { mkdirs() }, artifactFileName(title)).apply { writeText(html) }
}

/** `<title>.html`, a name the share sheet can hand out: no folders, at most 200 bytes. */
internal fun artifactFileName(title: String): String {
    var name = title.replace('/', '-').replace('\\', '-')
    while (name.toByteArray().size > MAX_NAME_BYTES - ".html".length) name = name.dropLast(1)
    return AttachmentFiles.cleanName("$name.html")
}

private const val MAX_NAME_BYTES = 200
