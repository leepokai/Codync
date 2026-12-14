package com.codync.android.core

import kotlinx.coroutines.CancellationException
import kotlinx.serialization.json.JsonElement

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
    write: (suspend (String, Long, () -> JsonElement) -> JsonElement)? = null,
    beforeSend: () -> PendingSend = { send },
    cache: (String, OutgoingFile) -> Unit,
): ThreadSendOutcome {
    val guarded = delivery == ThreadDelivery.Retry
    return try {
        ThreadSendOutcome.Sent(HostClient.sendThreadMessage(ready(), send, taskId, guarded, cache, write, beforeSend))
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (error: Exception) {
        val message = if (guarded && error is HostError && error.status == 404 && error.message == "unknown method")
            "Update Codync on that computer." else error.message ?: "Couldn't send."
        ThreadSendOutcome.Failed(send.copy(status = SendStatus.Failed, error = message))
    }
}
