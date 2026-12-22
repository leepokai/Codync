package com.codync.android.core

import java.io.IOException
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.timeout
import kotlinx.coroutines.withTimeout

/**
 * `withTimeout` that fails like any other error: a `TimeoutCancellationException` is a
 * cancellation, so the usual `catch (CancellationException) { throw }` would end the work
 * silently. Cancellation by the caller's owner still cancels.
 */
suspend fun <T> deadline(milliseconds: Long, message: String, operation: suspend CoroutineScope.() -> T): T =
    timeoutAsError(message) { withTimeout(milliseconds, operation) }

/**
 * Collects [events] through [operation], failing like [deadline] only when [milliseconds] pass without an
 * event: a slow stream that keeps sending may take as long as it needs.
 */
@OptIn(FlowPreview::class)
suspend fun <E, T> idleDeadline(events: Flow<E>, milliseconds: Long, message: String, operation: suspend (Flow<E>) -> T): T =
    timeoutAsError(message) { operation(events.timeout(milliseconds.milliseconds)) }

private suspend fun <T> timeoutAsError(message: String, operation: suspend () -> T): T {
    try { return operation() }
    catch (error: TimeoutCancellationException) {
        currentCoroutineContext().ensureActive()
        throw IOException(message, error)
    }
}
