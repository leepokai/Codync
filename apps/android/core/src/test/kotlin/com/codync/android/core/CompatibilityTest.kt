package com.codync.android.core

import org.junit.Assert.*
import org.junit.Test

class CompatibilityTest {
    @Test fun `each side names the oldest version of the other`() {
        assertNull(VersionMismatch.check("2.17.5-dev", null, "9.0.0"))
        assertEquals(VersionMismatch.UpdateApp("2.18.0"), VersionMismatch.check("2.17.5-dev", "2.18.0", "2.18.0"))
        assertEquals(VersionMismatch.UpdateHost("2.25.0", "2.26.0"), VersionMismatch.check("2.26.0", "2.25.0", "2.3.0", minHost = "2.26.0"))
        assertNull(VersionMismatch.check("2.26.0", "2.26.0", "2.3.0", minHost = "2.26.0"))
        assertTrue(AppVersion.isBelow("2.9.3", "2.14.1"))
        assertFalse(AppVersion.isBelow("garbled", "2.14.1"))
    }

    @Test fun `this app needs a host with the X-Wing channel`() {
        assertEquals("2.58.1", VersionMismatch.MIN_HOST)
        assertEquals(VersionMismatch.UpdateHost("2.58.0", "2.58.1"), VersionMismatch.check("2.58.1", "2.58.0", "2.58.1"))
    }

    @Test fun `a refused channel picks the side to update from what the reject says`() {
        // A host from before 2.58.1 names no version: the computer updates, to this app's minimum.
        assertEquals(VersionMismatch.UpdateHost(null, VersionMismatch.MIN_HOST), VersionRefusal(null, null).mismatch("2.58.1"))
        // A newer host whose minApp is above this app: this app updates, to that minimum.
        assertEquals(VersionMismatch.UpdateApp("2.70.0"), VersionRefusal("2.71.0", "2.70.0").mismatch("2.58.1"))
        // One that names its version but no minApp above this app still turned this app's channel away: this app is behind.
        assertEquals(VersionMismatch.UpdateApp("2.71.0"), VersionRefusal("2.71.0", "2.50.0").mismatch("2.58.1"))
    }

    @Test fun `a saved classical box key is unpinned, never a reason to lose the computer`() {
        val key = RelayCrypto.signingPublic(ByteArray(32) { 1 })
        val classical = Computer(RelayCrypto.computerId(key), "Computer", key.base64Url(), boxKey = ByteArray(32) { 2 }.base64Url())
        assertNull(classical.pinnedBoxKey)
        assertFails<IllegalArgumentException> { classical.validate() }
        val loaded = classical.withoutStaleBoxKey()
        assertNull(loaded.boxKey)
        loaded.validate()
        val pinned = classical.copy(boxKey = XWing.publicKey(ByteArray(32) { 2 }).base64Url())
        assertEquals(pinned, pinned.withoutStaleBoxKey())
        pinned.validate()
        assertEquals(XWing.PUBLIC_SIZE, pinned.pinnedBoxKey?.size)
    }
}
