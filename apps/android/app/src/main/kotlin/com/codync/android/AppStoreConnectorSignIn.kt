package com.codync.android

import android.content.ClipData
import android.content.ClipboardManager
import android.net.Uri
import java.io.IOException
import androidx.lifecycle.viewModelScope
import com.codync.android.core.*
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import kotlinx.serialization.json.*

// Connector sign-in in the browser, and its return to the app.

/**
 * Starts connector [id]'s sign-in; false when one is still under way. [declined] completes when the user cancels a
 * sign-in with a code before its page opens.
 */
internal fun AppStore.connectorSignIn(id: String, requestId: String?, declined: CompletableDeferred<Unit>) = action("oauth") {
    val generation = state.value.generation
    // `showsCode`: this app can show a sign-in's code (GitHub); hosts send code sign-ins only to apps that can.
    val response = hostQuery("connectorSignIn", buildJsonObject { put("id", id); put("showsCode", true) }, 60_000)
    val plan = WireJson.decodeFromJsonElement<ConnectorSignIn>(response)
    val computer = state.value.computer
    externalHttps(plan.url)
    plan.code?.let { code ->
        if (!askSignInCode(code, declined)) return@action
        application.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Codync", code))
    }
    if (plan.callback == "app") {
        val pending = PendingConnectorOAuth.create(plan, id, computer.id, System.currentTimeMillis()).copy(requestId = requestId)
        withContext(Dispatchers.IO) { ConnectorOAuthBook(local.directory).save(pending) }
    } else {
        require(plan.callback == "host") { "This sign-in callback needs a newer app." }
        withContext(Dispatchers.IO) { ConnectorOAuthBook(local.directory).clear() }
    }
    try { application.openInBrowser(Uri.parse(plan.url)) }
    catch (error: Exception) {
        Analytics.capture(AnalyticsEvent.ConnectorSignInUnopened(SignInUnopened.NoBrowser))
        withContext(Dispatchers.IO) { ConnectorOAuthBook(local.directory).clear() }
        throw IOException("Couldn't open the sign-in browser.", error)
    }
    if (plan.callback == "host") {
        val complete = withTimeoutOrNull(600_000) {
            while (true) {
                delay(2_000)
                awaitReachable(generation)
                val listing = hostQuery("connectors", JsonObject(emptyMap()), 60_000, generation)
                val connectors = WireJson.decodeFromJsonElement<List<InstalledConnector>>(listing.jsonObject.getValue("items"))
                if (connectors.any { it.id == id && signInFinished(it) }) {
                    requestId?.let { finishConnectionRequest(it, connectorId = id, expectedGeneration = generation) }
                    refreshPlugins()
                    return@withTimeoutOrNull true
                }
            }
            @Suppress("UNREACHABLE_CODE") false // The loop only leaves by return; the compiler still wants the block to end in a value.
        }
        if (complete == null) throw IOException("Sign-in wasn't confirmed. Check the computer and installed connections before trying again.")
    }
}
/** Shows a sign-in's [code] until Copy and open (true) or Cancel; a Cancel completes [declined] before the dialog closes. */
private suspend fun AppStore.askSignInCode(code: String, declined: CompletableDeferred<Unit>): Boolean {
    mutableState.update { it.copy(signInCode = code) }
    return try { signInCodeAnswer.ask().also { if (!it) declined.complete(Unit) } }
    finally { mutableState.update { it.copy(signInCode = null) } }
}
/** Copy and open on the sign-in code's dialog. */
fun AppStore.openSignInCode() = signInCodeAnswer.open()
/** The sign-in code's dialog closed: Cancel, answered a main-thread turn later. */
fun AppStore.dismissSignInCode() = signInCodeAnswer.dismissed { contextScope.launch(Dispatchers.Main) { it() } }
/**
 * Ends the sign-in that still waits for its browser, as its Cancel would. The app keeps one at a time, and whoever
 * presses Connect again wants the page again: left waiting, the earlier one kept every Connect from opening anything,
 * for up to ten minutes (#1900).
 */
internal suspend fun AppStore.endConnectorSignIn() {
    signInDeclined?.complete(Unit)
    actions["oauth"]?.cancelAndJoin()
}
/** The browser came back with a connector sign-in: it finishes on the computer that started it. */
fun AccountStore.finishConnectorSignIn(uri: Uri) {
    linkJob?.cancel()
    linkJob = viewModelScope.launch {
        var expectedGeneration: Int? = null
        try {
            val back = OAuthReturn.parse(uri.toString(), BuildConfig.URL_SCHEME)
            val activated = deadline(35_000, "This account didn't finish opening.") { activated() }
            expectedGeneration = activated.generation
            val directory = local.directory
            val pending = withContext(Dispatchers.IO) { ConnectorOAuthBook(directory).read() }
                ?: throw IOException("No connector sign-in is pending for this account. Start sign-in again.")
            val store = requireNotNull(store(pending.computerId)) { "The computer that started this sign-in is no longer paired here." }
            pending.validate(back, store.id, System.currentTimeMillis())
            store.finishConnectorSignIn(back, pending, directory)
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Exception) {
            mutableState.update {
                if (expectedGeneration != null && it.generation != expectedGeneration) it
                else it.copy(error = "Connector sign-in didn't complete. Reconnect and start sign-in again; the connector remains installed.")
            }
        }
    }
}

private suspend fun AppStore.finishConnectorSignIn(back: OAuthReturn, pending: PendingConnectorOAuth, directory: java.io.File) {
    val generation = state.value.generation
    val response = hostQuery("connectorSignInFinish", body("state" to back.state, "code" to back.code, "error" to back.error), 60_000, generation)
    val connector = WireJson.decodeFromJsonElement<InstalledConnector>(response.jsonObject.getValue("connector"))
    pending.requestId?.let { finishConnectionRequest(it, connectorId = connector.id, expectedGeneration = generation) }
    withContext(Dispatchers.IO) { ConnectorOAuthBook(directory).clear() }
    refreshPlugins(); mutableState.update { it.copy(error = null) }
}
