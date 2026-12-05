package com.codync.android.core

/**
 * Storage owns the private seeds; the channel never serializes or logs them. [signingSeed] is the Ed25519 device key,
 * [pushSeed] the X-Wing push key's seed (remote-relay §3.2, §6.7).
 */
class DeviceIdentity(signingSeed: ByteArray, pushSeed: ByteArray) {
    private val signingSeed = signingSeed.copyOf()
    private val pushSeed = pushSeed.copyOf()
    init {
        require(signingSeed.size == 32 && pushSeed.size == XWing.SEED_SIZE)
    }
    val publicKey: String get() = RelayCrypto.signingPublic(signingSeed).base64Url()
    /** The X-Wing public key computers seal this phone's notifications to, sent with `registerDevice`. */
    val pushKey: String by lazy { XWing.publicKey(pushSeed).base64Url() }
    internal val deviceKey: ByteArray get() = RelayCrypto.signingPublic(signingSeed)
    internal fun sign(input: ByteArray): ByteArray = RelayCrypto.sign(signingSeed, input)
    fun openPush(sealed: String, computerId: String): ByteArray = RelayCrypto.openPush(sealed, computerId, pushSeed)
}
