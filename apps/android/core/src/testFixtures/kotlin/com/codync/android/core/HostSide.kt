package com.codync.android.core

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.put

/** The computer's side of one encrypted channel (docs/architecture/remote-relay.md §6.2), for a test that plays the computer. */
class HostSide(private val seed: ByteArray) {
    val signKey: ByteArray = RelayCrypto.signingPublic(seed)
    val computerId: String = RelayCrypto.computerId(signKey)
    private lateinit var opener: FrameOpener
    private lateinit var sealer: FrameSealer

    /** Answers a phone's [hello]: encapsulates to its key and signs the transcript over the ciphertext ([forge]: wrongly). */
    fun welcome(hello: JsonObject, forge: Boolean = false): JsonObject {
        // Every hello is v2 with an X-Wing key, else the host refuses it before any cryptography.
        check(hello.text("v") == "2") { "Not a v2 hello" }
        val cid = computerId.decodeBase64Url(16)
        val dk = requireNotNull(hello.text("dk")).decodeBase64Url(32)
        val ek = requireNotNull(hello.text("ek")).decodeBase64Url(XWing.PUBLIC_SIZE)
        val nonce = requireNotNull(hello.text("n")).decodeBase64Url(32)
        check(RelayCrypto.verify(dk, RelayCrypto.hs1Input(cid, dk, ek, nonce), requireNotNull(hello.text("sig")).decodeBase64Url(64))) {
            "The hello isn't signed by its device"
        }
        val encapsulated = XWing.encapsulate(ek)
        val transcript = RelayCrypto.transcriptHash(cid, dk, ek, nonce, encapsulated.ciphertext)
        val keys = RelayCrypto.channelKeys(encapsulated.secret, transcript)
        opener = FrameOpener(keys.d2h, RelayCrypto.MAX_OUTBOUND)
        sealer = FrameSealer(keys.h2d)
        val signature = RelayCrypto.sign(seed, transcript)
        if (forge) signature[0] = (signature[0].toInt() xor 1).toByte()
        return buildJsonObject { put("t", "welcome"); put("v", 2); put("ct", encapsulated.ciphertext.base64Url()); put("sig", signature.base64Url()) }
    }

    /** What the frame [wire] completes; null while more of its message is to come. */
    fun open(wire: JsonObject): JsonObject? =
        opener.open(Frame(wire.getValue("c").jsonPrimitive.long, requireNotNull(wire.text("d")).decodeBase64Url()))
            ?.let { Json.parseToJsonElement(it.toString(Charsets.UTF_8)).jsonObject }

    /** The frames that carry [message], as they go over the socket. */
    fun seal(message: JsonObject): List<String> = sealer.seal(message.toString().toByteArray()).map { frame ->
        buildJsonObject { put("t", "f"); put("c", frame.counter); put("d", frame.data.base64Url()) }.toString()
    }
}
