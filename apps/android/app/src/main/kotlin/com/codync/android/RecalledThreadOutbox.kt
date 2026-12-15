package com.codync.android

import com.codync.android.core.PendingSend
import com.codync.android.core.SendStatus
import com.codync.android.core.threadDraftKey

internal fun threadAttemptKey(nonce: String) = "/recalled-thread-send/$nonce"

internal val ThreadDraftTarget.draftKey get() = threadDraftKey(botId, taskId)

internal val ComposerDraft.threadSendTarget: ThreadDraftTarget?
    get() = threadRecalls.firstOrNull()?.target?.takeIf { target ->
        threadSendAt != null && threadRecalls.all { it.target == target }
    }

internal fun ComposerDraft.asThreadAttempt(at: Long) = copy(botId = threadAttemptKey(nonce), threadSendAt = at)

internal fun AppState.threadAttempt(nonce: String): ComposerDraft? = drafts[threadAttemptKey(nonce)]

internal fun AppState.restoringThreadAttempts(): AppState = drafts.values.fold(this) { state, draft ->
    val target = draft.threadSendTarget?.takeIf { it.computerId == computer.id } ?: return@fold state
    state.holdingThreadSend(target.taskId, PendingSend(draft.nonce, target.botId, draft.text.trim(), requireNotNull(draft.threadSendAt),
        SendStatus.Failed, files = draft.files, pasted = draft.pasted, expectedThreadId = target.threadId))
}

internal fun AppState.matchesThreadSendTarget(target: ThreadDraftTarget): Boolean =
    threadRetrySync() != null && threadDraftTarget(target.botId, target.taskId, target.threadId) == target

internal fun AppState.restoringUnsentThreadRetry(taskId: String, fresh: PendingSend, original: PendingSend,
    saved: ComposerDraft, sync: ThreadRetrySync): AppState {
    val sends = threadSends[taskId].orEmpty()
    if (fresh !in sends) return this
    val evidence = threadSendEvidence - fresh.nonce
    return copy(threadSends = threadSends + (taskId to sends.map { if (it == fresh) original else it }),
        drafts = drafts - threadAttemptKey(fresh.nonce) + (saved.botId to saved),
        threadSendEvidence = if (threadRetrySync() == sync) evidence + (original.nonce to ThreadSendEvidence.Removed) else evidence)
}

internal fun AppState.visibleThreadSends(botId: String, taskId: String, threadId: String?): List<PendingSend> =
    threadSends[taskId].orEmpty().filter { send ->
        send.botId == botId && send.expectedThreadId == threadId &&
            threadAttempt(send.nonce)?.threadSendTarget?.let(::matchesThreadSendTarget) != false
    }
