package com.codync.android

import android.app.Instrumentation
import com.codync.android.core.RealtimePeer
import java.security.Security
import kotlinx.coroutines.runBlocking
import org.conscrypt.Conscrypt

/** The minified native crypto/media bindings (Conscrypt TLS + WebRTC): native code finds Java classes by name. */
object ReleaseWebRtcSmoke {
    @JvmStatic fun run(instrumentation: Instrumentation) = runBlocking {
        // VoiceReleaseRunner.onCreate starts its worker before ActivityThread calls Application.onCreate on main.
        instrumentation.runOnMainSync {}
        val failure = PostQuantumTls.takeFailure()
        check(failure == null) { "Bundled Conscrypt failed to load in minified release: $failure" }
        val first = Security.getProviders()[0]
        check(Conscrypt.isConscrypt(first)) { "Bundled Conscrypt is not first; got ${first.name} (${first.javaClass.name})" }
        val peer = WebRtcPeer(instrumentation.targetContext)
        try {
            val offer = peer.offer(object : RealtimePeer.Events {
                override fun opened() {}
                override fun received(text: String) {}
                override fun ice(state: RealtimePeer.Ice) {}
            })
            check("m=audio" in offer && "m=application" in offer) { "The minified WebRTC offer lacks audio or the events channel" }
        } finally { peer.close() }
    }
}
