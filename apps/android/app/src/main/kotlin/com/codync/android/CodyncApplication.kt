package com.codync.android

import android.app.Application
import android.os.Process
import com.codync.android.core.LocalCloud

/** Runs first in every process (activities, push, widgets): post-quantum TLS before any connection, a debug build may use
 *  a cloud on the developer's machine, and a saved layout from an older version moves to today's. */
class CodyncApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        // The PDF renderer's isolated process (`PdfPageService`) has no storage or preferences to set up.
        if (Process.isIsolated()) return
        AttachmentFiles.previewRoot(this).deleteRecursively()
        PostQuantumTls.install()
        LocalCloud.allowed = BuildConfig.DEBUG
        ThreadsLayout.moveByStatus(this)
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (level >= TRIM_MEMORY_BACKGROUND) ChatPictures.trim()
    }
}
