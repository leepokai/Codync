package com.codync.android

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withTimeoutOrNull
import com.codync.android.core.Compaction
import com.codync.android.core.Login
import com.codync.android.core.WireJson
import com.codync.android.core.ThreadSetup
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

// The user's hand on a bot's box: order, cutting in, stopping, dropping and trying again. The host decides what runs.

/** A waiting task moves to the front. */
internal fun AppStore.workFirst(botId: String, taskId: String) = changeWork("workFirst", botId, taskId)

/** A waiting task, or one that ended, leaves the box. */
internal fun AppStore.dropWork(botId: String, taskId: String) {
    mutableState.update { it.copy(olderThreads = it.olderThreads?.drop(botId, taskId)) }
    changeWork("dropWork", botId, taskId)
}

/** A working task's thread stops. */
internal fun AppStore.stopWork(botId: String, taskId: String) = changeWork("stopWork", botId, taskId)

/** A stopped or failed task goes back to waiting, last. */
internal fun AppStore.retryWork(botId: String, taskId: String) = changeWork("retryWork", botId, taskId)

/** A task the usage guard holds starts now beside what runs, or waits first for a seat; nothing gives way to it. */
internal fun AppStore.workStartAnyway(botId: String, taskId: String) = changeWork("workStartAnyway", botId, taskId)

/**
 * Starts [taskId] now in the place of the working task [insteadOf], which returns to the front and starts again later
 * (none: the host picks the one that started last).
 */
internal fun AppStore.workCutIn(botId: String, taskId: String, insteadOf: String? = null) =
    command("workCutIn", body("botId" to botId, "taskId" to taskId, "insteadOf" to insteadOf), workKey(botId))

private fun AppStore.changeWork(method: String, botId: String, taskId: String) =
    command(method, body("botId" to botId, "taskId" to taskId), workKey(botId))

/** Busy while one of [botId]'s work changes is out. */
internal fun workKey(botId: String) = "work:$botId"

/** How long a started thread may take to arrive through sync with its thread before its bot's details open instead (iOS `threadStarted`). */
private const val THREAD_START_MILLIS = 10_000L

/**
 * Starts a thread on [text] (`startThread`): with [botId] on the bot's own settings but what [setup] changes, or with none on [setup]. A
 * failure goes to [failed], where it was written. Its task arrives through sync: once it has a thread, [done] gets its thread
 * chat; one with none by then (it waits behind others, or never came) opens its bot's details, and [done] gets null.
 */
internal fun AppStore.startThread(botId: String?, text: String, setup: JsonObject?, failed: (String) -> Unit,
    done: (ThreadRef?) -> Unit) =
    action(startThreadKey(botId)) {
        val request = buildJsonObject {
            botId?.let { put("botId", it) }
            put("text", text.trim())
            setup?.let { put("setup", it) }
        }
        val reply = try { ready().call("startThread", request).jsonObject }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { return@action failed(failure.message ?: "Couldn't complete the action.") }
        val owner = reply.text("botId") ?: botId ?: return@action done(null)
        val taskId = reply.text("taskId")
        val threaded = taskId != null && withTimeoutOrNull(THREAD_START_MILLIS) {
            state.first { now -> now.bots.any { bot -> bot.id == owner && bot.work.any { it.id == taskId && it.thread != null } } }
        } != null
        // Sent without a bot: the box the reply names, which may not have synced in yet.
        if (threaded && taskId != null) return@action done(ThreadRef(state.value.computer.id, owner, taskId))
        if (botId != null) openDetails(owner)
        done(null)
    }

/** Busy while a thread with [botId] (null: without a bot) is being started. */
internal fun startThreadKey(botId: String?) = "startThread:${botId ?: ""}"

/**
 * Switches the model [botId]'s task [taskId] runs on, and with [login] its agent and login (`setThreadModel`): its thread
 * runs on it from its next turn, its bot's setup stays, and sync brings its row with it. [done] gets null, or why it
 * didn't take. Not replayed: the next pick sends its own.
 */
internal fun AppStore.setThreadModel(botId: String, taskId: String, model: ThreadSetup.Model, login: Login?, done: (String?) -> Unit) =
    action(threadModelKey(botId, taskId)) {
        try {
            callHost("setThreadModel", buildJsonObject {
                put("botId", botId); put("taskId", taskId); put("model", model.body())
                login?.let { put("backend", it.backend); put("loginProfile", it.loginProfile.orEmpty()) }
            })
            done(null)
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { done(failure.message ?: "Couldn't save the changes.") }
    }

/**
 * Names [botId]'s task [taskId] [title] (`renameWork`); sync brings a recent row with it, an older thread's is named here,
 * and a refusal shows as the app's error.
 */
internal fun AppStore.renameWork(botId: String, taskId: String, title: String) =
    action("renameWork:$botId/$taskId") {
        callHost("renameWork", buildJsonObject { put("botId", botId); put("taskId", taskId); put("title", title) })
        mutableState.update { it.copy(olderThreads = it.olderThreads?.retitle(botId, taskId, title)) }
    }

/**
 * What the last thread without a bot started on here (`lastPlainThread`), for the next one to start on; null when there
 * was none or it can't run now. A host before it doesn't know the call: the app's own default then.
 */
internal suspend fun AppStore.lastPlainThread(): ThreadSetup? =
    try { ThreadSetup.decode((callHost("lastPlainThread", buildJsonObject {}) as? JsonObject)?.get("setup")) }
    catch (cancelled: CancellationException) { throw cancelled }
    catch (_: Exception) { null }

/** [botId]'s task [taskId] drops the pick of its own and runs on its bot's agent, login and model again (`setThreadModel`
 *  with `follow`, Follow the bot); sync brings its row with it. */
internal fun AppStore.followBot(botId: String, taskId: String) =
    command("setThreadModel", buildJsonObject { put("botId", botId); put("taskId", taskId); put("follow", true) }, threadModelKey(botId, taskId))

/** One of a thread's settings its model panel's footer changes (`setThreadOptions`): its key there and its value. */
internal sealed class ThreadOption(val name: String) {
    class Mode(val mode: String) : ThreadOption("mode")
    class Fast(val on: Boolean) : ThreadOption("fastMode")
    class Summarize(val compaction: Compaction) : ThreadOption("compaction")

    fun put(body: JsonObjectBuilder) = when (this) {
        is Mode -> body.put(name, mode)
        is Fast -> body.put(name, on)
        is Summarize -> body.put(name, WireJson.encodeToJsonElement(Compaction.serializer(), compaction))
    }
}

/**
 * Changes [option] of [botId]'s task [taskId] (`setThreadOptions`, only that key): the thread's own, or with Thread settings
 * on the bot's threads'; the chat's never. Sync brings the row with it; [done] gets null, or why it didn't take.
 */
internal fun AppStore.setThreadOption(botId: String, taskId: String, option: ThreadOption, done: (String?) -> Unit) =
    action(threadOptionKey(botId, taskId, option.name)) {
        try {
            callHost("setThreadOptions", buildJsonObject { put("botId", botId); put("taskId", taskId); option.put(this) })
            done(null)
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { done(failure.message ?: "Couldn't save the changes.") }
    }

/** [botId]'s task [taskId] drops the permissions, Fast mode and summarizing it keeps of its own and follows its bot's
 *  threads' again (`setThreadOptions` with `follow`, Use the bot's settings). */
internal fun AppStore.useBotSettings(botId: String, taskId: String) =
    command("setThreadOptions", buildJsonObject { put("botId", botId); put("taskId", taskId); put("follow", true) },
        threadOptionKey(botId, taskId, "follow"))

/** Busy while [botId]'s task [taskId] changes its setting [name] (`follow`: drops its own). */
internal fun threadOptionKey(botId: String, taskId: String, name: String) = "threadOptions:$botId/$taskId/$name"

/** Busy while [botId]'s task [taskId] is being switched to another model. */
internal fun threadModelKey(botId: String, taskId: String) = "threadModel:$botId/$taskId"
