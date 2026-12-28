package com.codync.android

import android.util.Log
import java.security.Security
import org.conscrypt.Conscrypt

/**
 * The app's own Conscrypt as the first security provider, so every TLS connection in the app (OkHttp's, Clerk's,
 * Firebase's) offers the hybrid post-quantum X25519MLKEM768 key exchange, as iOS 26's URLSession does: the system's
 * Conscrypt doesn't on most phones yet, and traffic recorded today could be opened by a future quantum computer.
 */
internal object PostQuantumTls {
    /** Why it couldn't be installed (the exception's type, never its message); null when it runs. */
    var failure: String? = null
        private set
    private var reported = false

    /** Once per process, before anything opens a connection. A phone whose ABI can't load it keeps the system's TLS. */
    fun install() {
        try {
            Security.insertProviderAt(Conscrypt.newProvider(), 1)
        } catch (e: LinkageError) {
            fail(e)
        } catch (e: RuntimeException) {
            fail(e)
        }
    }

    /** Hands the failure to `report` once per process (main thread), so a recreated activity doesn't count it again. */
    fun reportOnce(report: (String) -> Unit) {
        val failure = failure ?: return
        if (reported) return
        reported = true
        report(failure)
    }

    private fun fail(e: Throwable) {
        failure = e.javaClass.simpleName.ifEmpty { "Error" }
        Log.e("PostQuantumTls", "Conscrypt couldn't load; using the system's TLS", e)
    }
}
