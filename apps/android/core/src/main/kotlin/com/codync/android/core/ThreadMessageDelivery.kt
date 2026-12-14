package com.codync.android.core

import kotlinx.coroutines.CancellationException

enum class ThreadDelivery { New, Retry }

sealed interface ThreadSendOutcome {
    data class Sent(val entry: Entry) : ThreadSendOutcome
    data class Failed(val send: PendingSend) : ThreadSendOutcome
}

suspend fun deliverThreadMessage(
    send: PendingSend,
    taskId: String,
    delivery: ThreadDelivery,
    ready: suspend () -> EncryptedChannel,
    current: (EncryptedChannel) -> Boolean,
    cache: (String, OutgoingFile) -> Unit,
): ThreadSendOutcome {
    var unwritten = taskId.takeIf { send.expectedThreadId != null && (delivery == ThreadDelivery.New || send.unwrittenThreadTaskId == taskId) }
    return try {
        val channel = ready()
        val guarded = delivery == ThreadDelivery.Retry &&
            (unwritten == null || !confirmsThreadDestination(channel, send, taskId) || !current(channel))
        unwritten = null
        ThreadSendOutcome.Sent(HostClient.sendThreadMessage(channel, send, taskId, guarded, cache))
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (error: Exception) {
        ThreadSendOutcome.Failed(send.copy(status = SendStatus.Failed, error = error.message ?: "Couldn't send.",
            unwrittenThreadTaskId = unwritten))
    }
}

private suspend fun confirmsThreadDestination(channel: EncryptedChannel, send: PendingSend, taskId: String): Boolean {
    // The transport can be ready before the app's cached roster has caught up.
    val link = channel.state.value
    val roster = try { HostClient.bots(channel) }
    catch (cancelled: CancellationException) { throw cancelled }
    catch (_: Exception) { return false }
    val task = roster.firstOrNull { it.id == send.botId }?.work?.firstOrNull { it.id == taskId }
    return link is LinkState.Ready && channel.state.value === link && task?.talk == true && task.thread == send.expectedThreadId
}
