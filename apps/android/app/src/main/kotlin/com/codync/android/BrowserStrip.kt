package com.codync.android

import android.graphics.BitmapFactory
import android.util.Base64
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.currentStateAsState
import com.codync.android.design.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.*

@Composable internal fun BrowserStrip(botId: String, state: AppState, store: AppStore) {
    val tab = browserState(state.hello)?.open?.find { it.botId == botId } ?: return
    var watching by remember(botId) { mutableStateOf(false) }
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        Text((tab.site ?: tr("Browser")) + if (tab.asks) " · " + tr("Needs you") else "",
            Modifier.plainButton { watching = true }.padding(Space.s8), style = Type.caption, maxLines = 1)
    }
    if (watching) Dialog({ watching = false }, DialogProperties(usePlatformDefaultWidth = false)) {
        val lifecycle by LocalLifecycleOwner.current.lifecycle.currentStateAsState()
        if (lifecycle.isAtLeast(Lifecycle.State.RESUMED)) {
            key(botId) { BrowserView(botId, store) { watching = false } }
        }
    }
}

private fun JsonObject.word(name: String) = get(name)?.jsonPrimitive?.contentOrNull

@Composable private fun BrowserView(botId: String, store: AppStore, close: () -> Unit) {
    val scope = rememberCoroutineScope()
    val channel = store.channel ?: return
    var image by remember { mutableStateOf<ImageBitmap?>(null) }
    var frame by remember { mutableStateOf<JsonObject?>(null) }
    var failed by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var attempt by remember { mutableIntStateOf(0) }
    val mine = frame?.word("control") == "user" && !failed && !busy
    LaunchedEffect(botId, channel, attempt) {
        try {
            var after = 0L
            while (true) {
                val next = channel.call("browserFrame", buildJsonObject { put("botId", botId); put("after", after) }).jsonObject
                if (next.word("open") != "true") { close(); break }
                after = next.getValue("number").jsonPrimitive.long
                next["picture"]?.jsonObject?.word("jpeg")?.let { jpeg ->
                    image = withContext(Dispatchers.Default) {
                        val data = Base64.decode(jpeg, Base64.DEFAULT)
                        BitmapFactory.decodeByteArray(data, 0, data.size)?.asImageBitmap()
                    }
                }
                frame = next
            }
        } catch (e: CancellationException) { throw e } catch (_: Exception) { failed = true }
    }
    fun request(method: String, inputs: List<JsonObject> = emptyList()) {
        if (busy || (inputs.isNotEmpty() && !mine)) return
        busy = inputs.isEmpty()
        scope.launch {
            try {
                channel.call(method, buildJsonObject {
                    put("botId", botId)
                    if (inputs.isNotEmpty()) put("inputs", JsonArray(inputs))
                    if (method == "browserControl") put("take", !mine)
                })
                if (method == "browserStop") close()
                else if (inputs.isEmpty()) { frame = null; attempt++ }
            } catch (e: CancellationException) { throw e } catch (_: Exception) { failed = true }
            finally { if (inputs.isEmpty()) busy = false }
        }
    }
    Column(Modifier.fillMaxSize().background(Palette.background).safeDrawingPadding().imePadding().padding(Space.s12),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s8)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(frame?.word("url") ?: tr("Browser"), Modifier.weight(1f), maxLines = 2)
            LinkButton("Close", action = close)
        }
        Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
            if (failed) SecondaryButton("Try again") { failed = false; frame = null; attempt++ }
            else image?.let { picture ->
                Image(picture, tr("Browser"), Modifier.aspectRatio(picture.width.toFloat() / picture.height).pointerInput(mine) {
                    if (mine) detectTapGestures { at ->
                        request("browserInput", listOf("down", "up").map { phase ->
                            buildJsonObject {
                                put("type", "pointer"); put("phase", phase)
                                put("x", at.x / size.width); put("y", at.y / size.height)
                            }
                        })
                    }
                })
            }
        }
        if (mine) BrowserKeys(frame?.get("dialog") as? JsonObject) { request("browserInput", listOf(it)) }
        Row {
            LinkButton(if (mine) "Hand back to bots" else "Take over",
                enabled = !busy && !failed && frame != null && frame?.word("control") != "elsewhere") { request("browserControl") }
            LinkButton("Stop", enabled = !busy) { request("browserStop") }
        }
    }
}

@Composable private fun BrowserKeys(dialog: JsonObject?, input: (JsonObject) -> Unit) {
    var text by remember(dialog) { mutableStateOf("") }
    dialog?.word("text")?.let { Text(it, maxLines = 4) }
    Row(verticalAlignment = Alignment.CenterVertically) {
        BasicTextField(text, { text = it }, Modifier.weight(1f).padding(Space.s8), singleLine = true,
            textStyle = Type.body.copy(color = Palette.text), visualTransformation = PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password))
        LinkButton("Send") {
            input(buildJsonObject {
                put("type", if (dialog == null) "text" else "dialog"); put("text", text)
                if (dialog != null) put("accept", true)
            })
            text = ""
        }
        if (dialog != null) LinkButton("Cancel") { input(buildJsonObject { put("type", "dialog"); put("accept", false) }) }
    }
    if (dialog == null) Row {
        listOf("Tab", "Backspace", "Enter").forEach { key -> LinkButton(key) { input(body("type" to "key", "key" to key)) } }
        listOf(-350, 350).forEach { dy ->
            LinkButton(if (dy < 0) "↑" else "↓") {
                input(buildJsonObject { put("type", "scroll"); put("x", 0.5); put("y", 0.5); put("dx", 0); put("dy", dy) })
            }
        }
    }
}
