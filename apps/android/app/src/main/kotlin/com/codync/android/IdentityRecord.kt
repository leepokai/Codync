package com.codync.android

import java.security.SecureRandom

/**
 * What [LocalStore] seals as a context's device identity (remote-relay §3.2): a version byte, the Ed25519 device key's
 * seed, then the X-Wing push key's seed. The record before it held the signing seed and an X25519 push seed (64 bytes,
 * no version); [upgraded] keeps the signing seed, so computers still know this phone, and never reuses the old push
 * seed, whose public key went over the classical channel: a fresh one reaches computers with the next `registerDevice`.
 */
internal object IdentityRecord {
    private const val VERSION: Byte = 2
    private const val SEED = 32
    const val SIZE = 1 + 2 * SEED
    const val CLASSICAL_SIZE = 2 * SEED

    fun fresh(): ByteArray = byteArrayOf(VERSION) + randomSeed() + randomSeed()

    /** The record a classical one becomes: its signing seed, a new push seed. */
    fun upgraded(classical: ByteArray): ByteArray {
        require(classical.size == CLASSICAL_SIZE) { "Device identity is damaged. Start over to pair again." }
        return byteArrayOf(VERSION) + classical.copyOf(SEED) + randomSeed()
    }

    fun signing(record: ByteArray): ByteArray = checked(record).copyOfRange(1, 1 + SEED)
    fun push(record: ByteArray): ByteArray = checked(record).copyOfRange(1 + SEED, SIZE)

    private fun checked(record: ByteArray): ByteArray {
        require(record.size == SIZE && record[0] == VERSION) { "Device identity is damaged. Start over to pair again." }
        return record
    }

    private fun randomSeed() = ByteArray(SEED).also(SecureRandom()::nextBytes)
}
