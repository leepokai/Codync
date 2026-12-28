package com.codync.android.core

import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.Request

/** A computer pairing let in, and the claim it signed when it joined this phone's account (null when it didn't). */
data class Paired(val computer: Computer, val claim: JsonObject?)

private const val UNREACHABLE_DIRECTLY = "Can't reach your computer. Check you're on the same network or that Tailscale is on."

/** Nothing answered at the address, as opposed to a host that turned this phone away. */
private val Throwable?.isNoAnswer get() = this == null || this is java.net.SocketException ||
    this is java.net.UnknownHostException || this is java.io.InterruptedIOException

/** Only rule out literal IPv4 addresses. A hostname may resolve differently on this network. */
data class DirectNetwork(val cellular: Boolean, val tailscale: Boolean) {
    internal fun allows(host: String): Boolean {
        val parts = host.split('.')
        if (parts.size != 4 || parts.any { it.toIntOrNull() !in 0..255 }) return true
        val a = parts[0].toInt()
        val b = parts[1].toInt()
        if (a == 100 && b in 64..127) return tailscale
        return !cellular || !(a == 10 || a == 172 && b in 16..31 || a == 192 && b == 168)
    }
}

object HostConnector {
    /** Opens the socket to a computer or its relay; a test that plays the computer puts its own here. */
    internal var dial: suspend (Request) -> ChannelSocket = OkHttpChannelSocket::dial
    /** Supplied by the app so the JVM client doesn't depend on Android's connectivity service. */
    var network: () -> DirectNetwork = { DirectNetwork(cellular = false, tailscale = true) }

    /**
     * Pairs with [certificate] as the account proof; a computer in no account first asks its user (up to 90 seconds),
     * then signs [claim] to join the phone's account. `appVersion` goes to the Codync cloud with a relay connection ([appHeader]).
     */
    suspend fun pair(pairing: Pairing, identity: DeviceIdentity, deviceName: String, certificate: DeviceCertificate?,
        claim: PairingClaim? = null, appVersion: String? = null): Paired {
        require(deviceName.isNotBlank() && deviceName.codePointCount(0, deviceName.length) <= 100)
        val channel = try { connect(pairing.computer, identity, pairing, appVersion) }
        catch (error: VersionRefused) {
            // A computer whose Codync can't speak this app's channel: update it and show a new code.
            if (error.refusal.mismatch(appVersion.orEmpty()) is VersionMismatch.UpdateHost) {
                throw PairingProblem(PairingProblem.Kind.OutdatedHost, error)
            }
            throw error
        }
        try {
            val response = try {
                channel.call("pair", buildJsonObject {
                    put("code", pairing.code); put("name", deviceName); put("platform", "android")
                    certificate?.let { put("certificate", it.json) }
                    claim?.let { put("claim", it.json) }
                }, timeoutMillis = 150_000)
            } catch (error: HostError) {
                // Hosts from before Android support turn the platform down: say what to do, not the wire error.
                if (error.status == 400 && "platform" in error.message) throw HostError(400, "Update Codync on this computer to pair an Android phone.")
                throw error
            }
            val result = response.jsonObject
            require(result.text("computerId") == pairing.computer.id) { "This computer's identity changed. Pair it again." }
            return Paired(pairing.computer.copy(name = result.text("name")?.takeIf(String::isNotBlank) ?: pairing.computer.name),
                result["claim"] as? JsonObject)
        } finally {
            channel.close()
        }
    }

    /** [discovered]: addresses found on the local network, for a computer with no relay to learn them from. */
    suspend fun connect(computer: Computer, identity: DeviceIdentity, appVersion: String? = null,
        discovered: List<String> = emptyList(), lastRoute: HostRoute? = null): EncryptedChannel =
        connect(computer, identity, null, appVersion, discovered, lastRoute)

    private suspend fun connect(computer: Computer, identity: DeviceIdentity, pairing: Pairing?, appVersion: String?,
        discovered: List<String> = emptyList(), lastRoute: HostRoute? = null): EncryptedChannel {
        computer.validate()
        if (computer.route == ConnectionRoute.CloudflareFirst && computer.cloud != null) {
            try { return relay(computer, identity, pairing, appVersion) }
            catch (error: CancellationException) { throw error }
            catch (error: SecurityException) { throw error }
            // The same computer answers directly: its version doesn't change with the route.
            catch (error: VersionRefused) { throw error }
            catch (_: IOException) { /* Try the direct candidates below. */ }
        }
        val automatic = computer.cloud != null && computer.route == ConnectionRoute.Automatic
        val path = withContext(Dispatchers.IO) { network() }
        val candidates = (computer.urls + discovered).distinct().map { it.toHttpUrl() }.filter { path.allows(it.host) }
        val budget = if (computer.route == ConnectionRoute.DirectOnly || computer.cloud == null) 15_000L else 1_500L
        var directError: Throwable? = null
        var relayError: Throwable? = null
        var ownedWinner: EncryptedChannel? = null
        val winner = try { coroutineScope {
            val attempts = Channel<Pair<HostRoute, Result<EncryptedChannel>>>(Channel.UNLIMITED,
                onUndeliveredElement = { (_, result) -> result.getOrNull()?.close() })
            val noDirect = CompletableDeferred<Unit>()
            val jobs = candidates.map { base -> launch {
                var channel: EncryptedChannel? = null
                try {
                    val started = withTimeoutOrNull(budget) {
                        val url = base.newBuilder().encodedPath("/channel").query("v=1").build()
                        val socket = dial(Request.Builder().url(url).build())
                        val direct = EncryptedChannel(socket, HostRoute.Direct, computer, identity, pairing != null)
                        channel = direct
                        direct.start()
                    } ?: throw java.net.SocketTimeoutException()
                    attempts.send(HostRoute.Direct to Result.success(started))
                    channel = null // Ownership passed to the result queue.
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    attempts.send(HostRoute.Direct to Result.failure(error))
                } finally { channel?.close() }
            } }
            val fallback = if (!automatic) null else launch {
                if (jobs.isNotEmpty() && lastRoute != HostRoute.Relay) withTimeoutOrNull(150) { noDirect.await() }
                val result = try { Result.success(relay(computer, identity, pairing, appVersion)) }
                catch (error: CancellationException) { throw error }
                catch (error: Throwable) { Result.failure(error) }
                attempts.send(HostRoute.Relay to result)
            }
            try {
                var remaining = jobs.size
                while (remaining > 0 || fallback != null && relayError == null && ownedWinner == null) {
                    val (route, outcome) = attempts.receive()
                    val connected = outcome.getOrNull()
                    if (connected != null) {
                        // An offline mailbox is useful only if no direct handshake succeeds.
                        ownedWinner?.close()
                        ownedWinner = connected
                        if (route == HostRoute.Relay && connected.state.value is LinkState.ComputerOffline) continue
                        return@coroutineScope connected
                    }
                    val error = requireNotNull(outcome.exceptionOrNull())
                    if (error is SecurityException) throw error
                    if (route == HostRoute.Relay) relayError = error
                    else {
                        // A plaintext direct version refusal is unsigned: still ask the pinned computer via relay.
                        if (directError !is VersionRefused) directError = error
                        if (--remaining == 0) noDirect.complete(Unit)
                    }
                }
                ownedWinner
            } finally {
                jobs.forEach { it.cancel() }
                fallback?.cancel()
                attempts.cancel()
            }
        } } catch (error: Throwable) { ownedWinner?.close(); throw error }
        if (winner != null) return winner
        relayError?.let { throw it }
        if (directError is VersionRefused) throw requireNotNull(directError)
        // With no relay, a computer that's off and a phone that's away look the same. An answer from the host says more.
        if (directError.isNoAnswer && (computer.cloud == null || computer.route == ConnectionRoute.DirectOnly)) {
            throw IOException(UNREACHABLE_DIRECTLY)
        }
        throw directError ?: IOException("Can't reach the computer. Check its connection and try again.")
    }

    private suspend fun relay(computer: Computer, identity: DeviceIdentity, pairing: Pairing?, appVersion: String?): EncryptedChannel {
        var socket: ChannelSocket? = null
        for (attempt in 0..3) {
            try { socket = dial(relayRequest(computer, identity, pairing, appVersion)); break }
            catch (error: SocketRefused) {
                if (error.status == 426) throw HostError(426, error.appFloor ?: "Update Codync to connect to this computer.")
                if (error.status != 403) throw error
                if (attempt == 3) throw HostError(403, "This device isn't allowed on the computer. Pair it again.")
                // The new device can reach the relay before the host's post-pairing ACL does.
                delay((attempt + 1) * 500L)
            }
        }
        return EncryptedChannel(requireNotNull(socket), HostRoute.Relay, computer, identity, pairing != null).start()
    }

    /** The relay upgrade, signed afresh for each attempt. */
    internal fun relayRequest(computer: Computer, identity: DeviceIdentity, pairing: Pairing?, appVersion: String?): Request {
        val url = requireNotNull(computer.cloud).toHttpUrl().newBuilder().addPathSegments("v1/relay/device/${computer.id}").query("v=1")
            .apply { if (pairing != null) addQueryParameter("pair", pairing.offerId) }.build()
        return Request.Builder().url(url).header("Codync-Sig", RequestSigner.header(identity, "GET", url))
            .apply { if (appVersion != null) header("Codync-App", appHeader(appVersion)) }.build()
    }
}
