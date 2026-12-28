package com.codync.android

import androidx.test.platform.app.InstrumentationRegistry
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resume
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.suspendCancellableCoroutine
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.webrtc.*

/** Two Android libwebrtc peers agree on DTLS 1.3 (`FEFC`) with the hybrid ML-KEM (`X25519MLKEM768`) handshake. */
class WebRtcDtlsTest {
    @Test fun webRtcNegotiatesPostQuantumDtls13() = runBlocking {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        WebRtc.load(context)
        val factory = PeerConnectionFactory.builder().createPeerConnectionFactory()
        val config = PeerConnection.RTCConfiguration(emptyList()).apply {
            sdpSemantics = PeerConnection.SdpSemantics.UNIFIED_PLAN
            bundlePolicy = PeerConnection.BundlePolicy.MAXBUNDLE
        }
        lateinit var a: PeerConnection
        lateinit var b: PeerConnection
        val opened = CountDownLatch(1)
        a = requireNotNull(factory.createPeerConnection(config, IceForwarder { b.addIceCandidate(it) }))
        b = requireNotNull(factory.createPeerConnection(config, IceForwarder { a.addIceCandidate(it) }))
        try {
            val channel = a.createDataChannel("pq-test", DataChannel.Init())
            channel.registerObserver(object : DataChannel.Observer {
                override fun onBufferedAmountChange(previousAmount: Long) {}
                override fun onStateChange() { if (channel.state() == DataChannel.State.OPEN) opened.countDown() }
                override fun onMessage(buffer: DataChannel.Buffer) {}
            })
            val offer = create { a.createOffer(it, MediaConstraints()) }
            set { a.setLocalDescription(it, offer) }
            set { b.setRemoteDescription(it, offer) }
            val answer = create { b.createAnswer(it, MediaConstraints()) }
            set { b.setLocalDescription(it, answer) }
            set { a.setRemoteDescription(it, answer) }
            assertTrue("Data channel opened over loopback WebRTC", opened.await(10, TimeUnit.SECONDS))

            val report = suspendCancellableCoroutine<RTCStatsReport> { cont -> a.getStats { cont.resume(it) } }
            val transport = requireNotNull(report.statsMap.values.firstOrNull { it.type == "transport" })
            val tlsVersion = transport.members["tlsVersion"] as? String
            val bytesSent = (transport.members["bytesSent"] as? Number)?.toLong() ?: 0L
            val bytesReceived = (transport.members["bytesReceived"] as? Number)?.toLong() ?: 0L
            assertEquals("Expected DTLS 1.3 (FEFC)", "FEFC", tlsVersion)
            // Classical DTLS 1.3 handshake is ~1000 B each way; X25519MLKEM768 adds 1184 B pk + 1088 B ct (~2100 B each way).
            assertTrue(
                "Expected PQ handshake sizes (>1800 B), got sent=$bytesSent recv=$bytesReceived",
                bytesSent > 1800 && bytesReceived > 1800,
            )
        } finally {
            a.dispose()
            b.dispose()
            factory.dispose()
        }
    }

    private class IceForwarder(private val send: (IceCandidate) -> Unit) : PeerConnection.Observer {
        override fun onIceCandidate(candidate: IceCandidate) = send(candidate)
        override fun onSignalingChange(state: PeerConnection.SignalingState) {}
        override fun onIceConnectionChange(state: PeerConnection.IceConnectionState) {}
        override fun onIceConnectionReceivingChange(receiving: Boolean) {}
        override fun onIceGatheringChange(state: PeerConnection.IceGatheringState) {}
        override fun onIceCandidatesRemoved(candidates: Array<out IceCandidate>) {}
        override fun onAddStream(stream: MediaStream) {}
        override fun onRemoveStream(stream: MediaStream) {}
        override fun onDataChannel(channel: DataChannel) {}
        override fun onRenegotiationNeeded() {}
    }

    private suspend fun create(step: (SdpObserver) -> Unit): SessionDescription = sdp(step) { requireNotNull(it) }

    private suspend fun set(step: (SdpObserver) -> Unit) = sdp(step) {}

    /** `result` gets the created description, or null for a set step. */
    private suspend fun <T> sdp(step: (SdpObserver) -> Unit, result: (SessionDescription?) -> T): T = suspendCancellableCoroutine { done ->
        fun finish(outcome: Result<T>) { if (done.isActive) done.resumeWith(outcome) }
        step(object : SdpObserver {
            override fun onCreateSuccess(d: SessionDescription) = finish(Result.success(result(d)))
            override fun onSetSuccess() = finish(Result.success(result(null)))
            override fun onCreateFailure(e: String?) = finish(Result.failure(IllegalStateException(e)))
            override fun onSetFailure(e: String?) = finish(Result.failure(IllegalStateException(e)))
        })
    }
}
