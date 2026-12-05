package com.codync.android.core

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** Handshake v2 (remote-relay §6.2): a fresh X-Wing key per connection, the host encapsulates to it and signs TH. */
internal class Handshake(
    computer: Computer,
    private val identity: DeviceIdentity,
    private val ephemeral: ByteArray = RelayCrypto.randomBytes(XWing.SEED_SIZE),
    private val nonce: ByteArray = RelayCrypto.randomBytes(32),
) {
    private val hostKey = computer.signKey.decodeBase64Url(32)
    private val cid = computer.id.decodeBase64Url(16)
    private val ekD = XWing.publicKey(ephemeral)
    init {
        computer.validate()
        require(ephemeral.size == XWing.SEED_SIZE && nonce.size == 32)
    }
    fun hello(pair: Boolean): JsonObject = buildJsonObject {
        put("t", "hello")
        put("v", VERSION)
        put("dk", identity.publicKey)
        put("ek", ekD.base64Url())
        put("n", nonce.base64Url())
        put("sig", identity.sign(RelayCrypto.hs1Input(cid, identity.deviceKey, ekD, nonce)).base64Url())
        if (pair) put("pair", true)
    }
    fun finish(ct: ByteArray, signature: ByteArray): RelayCrypto.ChannelKeys {
        require(ct.size == XWing.CIPHERTEXT_SIZE && signature.size == 64)
        val transcript = RelayCrypto.transcriptHash(cid, identity.deviceKey, ekD, nonce, ct)
        if (!RelayCrypto.verify(hostKey, transcript, signature)) throw SecurityException("This computer's identity changed. Pair it again.")
        return RelayCrypto.channelKeys(XWing.decapsulate(ephemeral, ct), transcript)
    }

    companion object {
        /** The only channel version: no classical hello, no fallback. */
        const val VERSION = 2
    }
}
