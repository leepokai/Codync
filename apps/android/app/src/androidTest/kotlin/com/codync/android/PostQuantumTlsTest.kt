package com.codync.android

import androidx.test.platform.app.InstrumentationRegistry
import java.security.Security
import javax.net.ssl.SSLSocket
import okhttp3.OkHttpClient
import okhttp3.Request
import org.conscrypt.Conscrypt
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test

/** The app's TLS is its own Conscrypt, which offers X25519MLKEM768 (iOS 26's URLSession does by itself). */
class PostQuantumTlsTest {
    @Test fun theAppsConscryptRunsEveryTlsConnection() {
        assertEquals(null, PostQuantumTls.takeFailure())
        assertTrue(Conscrypt.isConscrypt(Security.getProviders()[0]))
        val socket = OkHttpClient().sslSocketFactory.createSocket()
        assertTrue("OkHttp's sockets come from the app's Conscrypt", Conscrypt.isConscrypt(socket as SSLSocket))
        socket.close()
    }

    /** Opt-in (`-Pandroid.testInstrumentationRunnerArguments.liveTls=true`): the internet, through OkHttp as the app sets it up. */
    @Test fun theCloudConnectionIsPostQuantum() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("liveTls") == "true")
        var group: String? = null
        val client = OkHttpClient.Builder()
            .addNetworkInterceptor { chain -> group = Conscrypt.getGroupName(chain.connection()!!.socket() as SSLSocket); chain.proceed(chain.request()) }
            .build()
        client.newCall(Request.Builder().url("https://api.codync.dev/").head().build()).execute().close()
        assertEquals("X25519MLKEM768", group)
    }
}
