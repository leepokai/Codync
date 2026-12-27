package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull

@Serializable
data class Computer(
    val id: String,
    val name: String,
    val signKey: String,
    /** The X-Wing mailbox key, pinned only from the computer's own `hello` over the channel (remote-relay §3.3). */
    val boxKey: String? = null,
    val urls: List<String> = emptyList(),
    val cloud: String? = null,
    val route: ConnectionRoute = ConnectionRoute.Automatic,
    /** The badge color picked on this phone (an `AvatarPalette` id). */
    val color: String? = null,
    /** How much this computer pushes to this phone, picked on its card. */
    val notificationLevel: NotificationLevel = NotificationLevel.Important,
) {
    /** Keeps what this phone picked (color, route, push) over a newer copy from pairing or the account (iOS `keepDevicePicks`). */
    fun keepingDevicePicks(previous: Computer?): Computer =
        previous?.let { copy(color = it.color, route = it.route, notificationLevel = it.notificationLevel) } ?: this

    /**
     * [boxKey]'s bytes (iOS `mailboxKey`); null until the computer's `hello` gave an X-Wing one, when nothing can wait in
     * the relay's mailbox for it.
     */
    val pinnedBoxKey: ByteArray? get() = boxKey?.let { runCatching { it.decodeBase64Url(XWing.PUBLIC_SIZE) }.getOrNull() }

    /** Saved with a key mailboxes can't seal to any more (a classical X25519 one): unpinned until the next `hello`. */
    fun withoutStaleBoxKey(): Computer = if (boxKey != null && pinnedBoxKey == null) copy(boxKey = null) else this

    fun validate() {
        require(RelayCrypto.computerId(signKey.decodeBase64Url(32)) == id) { "This computer's identity changed. Pair it again." }
        boxKey?.decodeBase64Url(XWing.PUBLIC_SIZE)
        require(urls.size <= MAX_URLS && urls.all(::isDirectUrl)) { "Invalid computer address" }
        require(cloud == null || isCloudUrl(cloud)) { "Invalid cloud address" }
    }
}

private val SavedJson = Json { ignoreUnknownKeys = true }

/** The saved `computers.json`. A push switch from before levels stays off when it was off; on was never written. */
fun decodeComputers(text: String): List<Computer> = SavedJson.parseToJsonElement(text).jsonArray.map { entry ->
    val computer = SavedJson.decodeFromJsonElement<Computer>(entry)
    if (entry.jsonObject["notifications"]?.jsonPrimitive?.booleanOrNull == false) computer.copy(notificationLevel = NotificationLevel.Off)
    else computer
}

/** The computer Usage follows, in the app and its widget: the last active one while it's still here, else the first. */
fun Iterable<Computer>.currentId(last: String?): String? = last?.takeIf { id -> any { it.id == id } } ?: firstOrNull()?.id

@Serializable
enum class ConnectionRoute { Automatic, CloudflareFirst, DirectOnly }

/** Phones keep at most this many direct addresses; a computer with many networks sends more, best first. */
internal const val MAX_URLS = 16

/** One computer advertised on the local network: its id and the valid ones among its comma-separated addresses. */
data class DiscoveredComputer(val id: String, val urls: List<String>) {
    companion object {
        fun of(id: String?, urls: String?): DiscoveredComputer? {
            if (id.isNullOrEmpty() || urls == null) return null
            return directUrls(urls.split(",")).takeIf { it.isNotEmpty() }?.let { DiscoveredComputer(id, it) }
        }
    }
}

/** The direct addresses kept from a computer's list: valid ones, once each, the best [MAX_URLS]. */
internal fun directUrls(urls: Iterable<String>): List<String> = urls.filter(::isDirectUrl).distinct().take(MAX_URLS)

internal fun isDirectUrl(value: String): Boolean {
    val url = value.toHttpUrlOrNull() ?: return false
    return url.username.isEmpty() && url.password.isEmpty() && url.fragment == null
}

/** Debug builds set this: plain http to this machine also counts as a cloud (a local Wrangler), as in the iPhone's debug build. */
object LocalCloud {
    @Volatile var allowed = false
}

internal fun isCloudUrl(value: String): Boolean {
    val url = value.toHttpUrlOrNull() ?: return false
    val local = LocalCloud.allowed && url.scheme == "http" && url.host in setOf("127.0.0.1", "localhost")
    return (url.isHttps || local) && url.username.isEmpty() && url.password.isEmpty() && url.query == null && url.fragment == null
}

/** The host of a web address, and its port unless it is the scheme's own, read by the parser that checks an address and
 *  connects to it: `java.net.URI` finds no host in some it takes (`http://my_host`). */
data class WebHost(val name: String, val port: Int?) {
    companion object {
        fun of(address: String): WebHost? =
            address.toHttpUrlOrNull()?.let { url -> WebHost(url.host, url.port.takeIf { it != HttpUrl.defaultPort(url.scheme) }) }
    }
}
