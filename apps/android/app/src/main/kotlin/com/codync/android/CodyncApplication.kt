package com.codync.android

import android.app.Application
import com.codync.android.core.LocalCloud

/** Runs first in every process (activities, push, widgets): post-quantum TLS before any connection, a debug build may use
 *  a cloud on the developer's machine, and a saved layout from an older version moves to today's. */
class CodyncApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        PostQuantumTls.install()
        LocalCloud.allowed = BuildConfig.DEBUG
        ThreadsLayout.moveByStatus(this)
    }
}
