package com.codync.android

import android.app.Application
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Process
import com.codync.android.core.DirectNetwork
import com.codync.android.core.HostConnector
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
        HostConnector.network = {
            val manager = getSystemService(ConnectivityManager::class.java)
            val path = manager?.getNetworkCapabilities(manager.activeNetwork)
            // VPNs may route a private subnet even over cellular.
            val cellular = path?.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) == true &&
                !path.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) && !path.hasTransport(NetworkCapabilities.TRANSPORT_VPN)
            DirectNetwork(cellular, tailscaleConnected())
        }
        ThreadsLayout.moveByStatus(this)
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (level >= TRIM_MEMORY_BACKGROUND) ChatPictures.trim()
    }
}
