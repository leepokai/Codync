package com.codync.android

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.os.Build
import java.io.File
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

/**
 * Crashes and hangs as `$exception` events for PostHog Error Tracking (iOS `CrashReports`): an uncaught
 * exception is written down as it happens, with its session, and sent on the next launch, with the
 * exception's type and frames but never its message; an ANR the system ended the app for since the last launch
 * (Android 11+) is sent as type `AppHang`, as the iPhone sends MetricKit's hangs.
 */
internal object CrashReports {
    private const val MAX_FRAMES = 50

    fun start(context: Context) {
        val file = File(context.noBackupFilesDir, "crash-report.json")
        // The previous run's crash, now that analytics is up.
        if (file.exists()) {
            val _ = runCatching { com.codync.android.core.WireJson.parseToJsonElement(file.readText()).jsonObject }.getOrNull()
                ?.let { Analytics.record("\$exception", it); Analytics.flush() }
            file.delete()
        }
        reportHangs(context)
        val previous = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, error ->
            val _ = runCatching {
                if (Analytics.enabled) {
                    val session = "\$session_id" to JsonPrimitive(Analytics.sessionId())
                    file.writeText(JsonObject(properties(error) + session).toString())
                }
            }
            previous?.uncaughtException(thread, error)
        }
    }

    /**
     * The ANRs the system ended this app for since the last launch, sent with the version that ran then. The mark file
     * holds the newest exit seen and that version; the first launch only writes it.
     */
    private fun reportHangs(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        val mark = File(context.noBackupFilesDir, "hang-reported-at")
        val saved = mark.takeIf { it.exists() }?.readText()?.split(' ', limit = 2)
        val since = saved?.firstOrNull()?.toLongOrNull()
        val version = saved?.getOrNull(1) ?: BuildConfig.VERSION_NAME
        val exits = context.getSystemService(ActivityManager::class.java)
            ?.getHistoricalProcessExitReasons(null, 0, 16).orEmpty()
        val (hangs, newest) = newHangs(exits.map { (it.reason == ApplicationExitInfo.REASON_ANR) to it.timestamp }, since)
        repeat(hangs) { Analytics.record("\$exception", JsonObject(hangProperties(version))) }
        if (hangs > 0) Analytics.flush()
        val _ = runCatching { mark.writeText("$newest ${BuildConfig.VERSION_NAME}") }
    }

    /**
     * Of the process exits (is it an ANR, when), how many ANRs to send and the new mark: those after [since], none on
     * the first launch (no mark yet).
     */
    internal fun newHangs(exits: List<Pair<Boolean, Long>>, since: Long?): Pair<Int, Long> {
        val hangs = if (since == null) 0 else exits.count { (anr, at) -> anr && at > since }
        return hangs to maxOf(exits.maxOfOrNull { it.second } ?: 0, since ?: 0)
    }

    /** The `$exception` properties for one ANR in [version]: type `AppHang`, no frames (the system's trace isn't read). */
    internal fun hangProperties(version: String): Map<String, JsonElement> =
        exception("AppHang", "anr", "error", emptyList(), version)

    /** The `$exception` properties for one crash: type and frames, oldest first and the crashing frame last. */
    internal fun properties(error: Throwable): Map<String, JsonElement> {
        val frames = error.stackTrace.take(MAX_FRAMES).reversed().map { frame ->
            buildJsonObject {
                put("platform", "custom"); put("lang", "kotlin")
                put("function", "${frame.className}.${frame.methodName}")
                // A file name only; a path or anything outside Codync's code stays out.
                frame.fileName?.let { put("filename", it.substringAfterLast('/')) }
                if (frame.lineNumber > 0) put("lineno", frame.lineNumber)
                put("in_app", frame.className.startsWith("com.codync."))
                put("resolved", true)
            }
        }
        return exception(error.javaClass.simpleName.ifEmpty { "Crash" }, "uncaught", "fatal", frames, BuildConfig.VERSION_NAME)
    }

    private fun exception(
        type: String, mechanism: String, level: String, frames: List<JsonElement>, version: String,
    ): Map<String, JsonElement> {
        val exception = buildJsonObject {
            put("type", type)
            put("value", "")
            put("mechanism", buildJsonObject { put("type", mechanism); put("handled", false); put("synthetic", false) })
            put("stacktrace", buildJsonObject { put("type", "raw"); put("frames", JsonArray(frames)) })
        }
        return mapOf("\$exception_list" to buildJsonArray { add(exception) }, "\$exception_level" to JsonPrimitive(level),
            "process" to JsonPrimitive("android"), "app_version" to JsonPrimitive(version))
    }
}
