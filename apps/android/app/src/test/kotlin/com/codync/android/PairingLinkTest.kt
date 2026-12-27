package com.codync.android

import com.codync.android.core.Computer
import com.codync.android.core.Pairing
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** A pairing link opened from outside the app asks first, and says what it would pair with (iOS `PairingLinkTests`). */
class PairingLinkTest {
    private fun link(name: String = "Office Mac", urls: List<String> = listOf("http://192.168.1.5:7433"), cloud: String? = null) =
        PairingLink("codync://pair?name=$name", Pairing(Computer("id", name, "key", urls = urls, cloud = cloud), "code"))

    @Test fun `a second link never changes the question on screen`() {
        val first = link()
        val asked = AccountContext().asking(first)
        assertEquals(first, asked.pairingLink)
        assertEquals(first, asked.asking(link("Another")).pairingLink)
        assertNull("another account's question isn't carried over", AccountContext(contextId = "other").pairingLink)
    }

    @Test fun `it says where the link points`() {
        assertEquals("192.168.1.5, Cloudflare", link(urls = listOf("http://192.168.1.5:7433", "http://192.168.1.5:7434"), cloud = "https://api.codync.dev").places)
        assertEquals("relay.example.com", link(urls = emptyList(), cloud = "https://relay.example.com").places)
        assertEquals("10.0.0.1, 10.0.0.2, 10.0.0.3, …", link(urls = (1..5).map { "http://10.0.0.$it:1" }).places)
        assertEquals("elsewhere.example", link(urls = listOf("http://192.168.1.5@elsewhere.example")).places)
    }

    @Test fun `it names every address pairing would use, however it is written`() {
        val urls = listOf("http://my_host:7433", "http:/10.0.0.9:7433", "http://[fd00::1]:7433")
        assertEquals("my_host, 10.0.0.9, fd00::1, my_relay.example", link(urls = urls, cloud = "https://my_relay.example").places)
    }

    @Test fun `the name stays one short line`() {
        assertEquals("Office Mac", link("Office\n\nMac\u202E").shownName)
        assertEquals("a".repeat(40) + "…", link("a".repeat(90)).shownName)
        assertEquals("id", link("\u200B\n").shownName)
    }
}
