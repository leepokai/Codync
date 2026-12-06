package com.codync.android

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Test

class IdentityRecordTest {
    @Test fun aClassicalRecordKeepsItsSigningSeedAndNeverItsPushSeed() {
        val signing = ByteArray(32) { 3 }
        val oldPush = ByteArray(32) { 12 }
        val upgraded = IdentityRecord.upgraded(signing + oldPush)
        assertEquals(IdentityRecord.SIZE, upgraded.size)
        assertArrayEquals(signing, IdentityRecord.signing(upgraded))
        assertFalse(oldPush.contentEquals(IdentityRecord.push(upgraded)))
        assertFalse(IdentityRecord.push(upgraded).contentEquals(IdentityRecord.push(IdentityRecord.upgraded(signing + oldPush))))
    }

    @Test fun aFreshRecordHasTwoSeedsAndADamagedOneIsRefused() {
        val fresh = IdentityRecord.fresh()
        assertEquals(32, IdentityRecord.signing(fresh).size)
        assertEquals(32, IdentityRecord.push(fresh).size)
        assertThrows(IllegalArgumentException::class.java) { IdentityRecord.signing(fresh.copyOf(64)) }
        assertThrows(IllegalArgumentException::class.java) { IdentityRecord.push(byteArrayOf(1) + fresh.copyOfRange(1, fresh.size)) }
        assertThrows(IllegalArgumentException::class.java) { IdentityRecord.upgraded(ByteArray(63)) }
    }
}
