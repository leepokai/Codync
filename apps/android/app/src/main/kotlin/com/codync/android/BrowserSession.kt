package com.codync.android

import android.graphics.BitmapFactory
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import com.codync.android.core.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.*
import java.util.Base64

/** One look at a bot's browser (iOS `BrowserSession`): the tab of chat or thread [id] as it changes, and what the user does in it. */
internal class BrowserSession(private val id: String, private val store: AppStore, private val scope: CoroutineScope) {
    var frame by mutableStateOf<BrowserFrame?>(null)
        private set
    /** The last picture, which stays until the tab has another, or none, and the page's own size. */
    var picture by mutableStateOf<Pair<ImageBitmap, ScreenSize>?>(null)
        private set
    /** The last answer didn't come. */
    var lost by mutableStateOf(false)
        private set
    /** What went wrong with the last thing the user did. */
    var error by mutableStateOf<String?>(null)
        private set
    private var queue = emptyList<BrowserInput>()
    private var sending = false

    /** Keeps the picture as the tab is, until cancelled. */
    suspend fun watch() {
        var after = 0L
        while (true) {
            try {
                val grant = store.browserGrants[id]
                val active = store.ready()
                val next = WireJson.decodeFromJsonElement<BrowserFrame>(active.call("browserFrame", buildJsonObject {
                    put("botId", id)
                    put("after", after)
                    frame?.instance?.let { put("instance", it) }
                    grant?.takeIf { it.isNotEmpty() }?.let { put("lease", it) }
                }, 20_000))
                check(active === store.channel && active.state.value is LinkState.Ready)
                if (grant != store.browserGrants[id]) {
                    after = 0L
                    continue
                }
                if (!next.open || next.control == "bot") store.interruptedBrowsers.remove(id)
                if (next.control != "user") {
                    queue = emptyList()
                    store.browserGrants.remove(id)
                }
                val unchanged = next.instance == frame?.instance && next.number == after
                lost = false
                frame = if (next.control == "user" && grant == null) next.copy(control = "elsewhere") else next
                val new = next.picture
                if (new != null) picture = decode(new.jpeg)?.let { it to ScreenSize(new.width, new.height) }
                else if (!unchanged) picture = null
                after = next.number
                if (next.open) {
                    if (unchanged) delay(SAME_MILLIS)
                    continue
                }
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (_: Exception) {
                lost = true
                frame = null
                queue = emptyList()
                picture = null
                store.browserGrants.remove(id)?.takeIf { it.isNotEmpty() }?.let { store.interruptedBrowsers[id] = it }
                after = 0L
            }
            delay(RETRY_MILLIS)
        }
    }

    private suspend fun decode(jpeg: String): ImageBitmap? = withContext(Dispatchers.Default) {
        val bytes = Base64.getDecoder().decode(jpeg)
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
    }

    /** Sends what the user does, one call after another. */
    fun send(inputs: List<BrowserInput>) {
        val active = store.channel?.takeIf { it.state.value is LinkState.Ready } ?: return
        val grant = store.browserGrants[id] ?: return
        if (frame?.control != "user") return
        queue = inputs.fold(queue, BrowserInput::queued)
        if (sending || queue.isEmpty()) return
        sending = true
        scope.launch {
            try {
                while (queue.isNotEmpty()) {
                    val batch = queue
                    queue = emptyList()
                    error = try {
                        if (store.channel !== active || grant != store.browserGrants[id] || active.state.value !is LinkState.Ready) break
                        active.call("browserInput", buildJsonObject {
                            put("botId", id)
                            if (grant.isNotEmpty()) put("lease", grant)
                            put("inputs", WireJson.encodeToJsonElement(batch))
                        }, 20_000)
                        null
                    } catch (cancelled: CancellationException) { throw cancelled }
                    catch (failure: Exception) { queue = emptyList(); failure.message ?: "Couldn't complete the action." }
                }
            } finally { sending = false }
        }
    }

    private companion object {
        /** How long after an answer that didn't come the next one is asked for. */
        const val RETRY_MILLIS = 1_500L
        /** And after one that says nothing changed. */
        const val SAME_MILLIS = 250L
    }
}
