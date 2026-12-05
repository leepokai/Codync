package com.codync.android.core

import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import okhttp3.HttpUrl.Companion.toHttpUrl
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

internal fun vectors(): JsonObject = Json.parseToJsonElement(File(System.getProperty("codync.vectors")).readText()).jsonObject
internal fun JsonObject.bytes(key: String): ByteArray = getValue(key).jsonPrimitive.content.decodeBase64Url()

class RelayVectorsTest {
    private val fixture = vectors()
    private val keys = fixture.getValue("keys").jsonObject
    private val hs = fixture.getValue("handshake").jsonObject

    @Test fun `keys and identifiers match the shared vectors`() {
        assertArrayEquals(keys.bytes("hostSignPub"), RelayCrypto.signingPublic(keys.bytes("hostSignSeed")))
        assertArrayEquals(keys.bytes("deviceSignPub"), RelayCrypto.signingPublic(keys.bytes("deviceSignSeed")))
        assertArrayEquals(keys.bytes("hostBoxPub"), XWing.publicKey(keys.bytes("hostBoxSeed")))
        assertEquals(keys.text("computerId"), RelayCrypto.computerId(keys.bytes("hostSignPub")))
        val pairing = fixture.getValue("pairing").jsonObject
        assertEquals(pairing.text("offerId"), RelayCrypto.offerId(pairing.bytes("code")))
    }

    @Test fun `BouncyCastle's X-Wing is the draft's, its keys and both directions match every vector`() {
        val push = fixture.getValue("push").jsonObject
        val mailbox = fixture.getValue("mailbox").jsonObject
        assertArrayEquals(hs.bytes("deviceEphPub"), XWing.publicKey(hs.bytes("deviceEphSeed")))
        assertArrayEquals(push.bytes("pushPub"), XWing.publicKey(push.bytes("pushSeed")))
        for ((seed, public, randomness, ct, secret) in listOf(
            listOf(hs.bytes("deviceEphSeed"), hs.bytes("deviceEphPub"), hs.bytes("hostEncapsRandomness"), hs.bytes("ct"), hs.bytes("sharedSecret")),
            listOf(keys.bytes("hostBoxSeed"), keys.bytes("hostBoxPub"), mailbox.bytes("encapsRandomness"), mailbox.bytes("kemCt"), mailbox.bytes("sharedSecret")),
            listOf(push.bytes("pushSeed"), push.bytes("pushPub"), push.bytes("encapsRandomness"), push.bytes("kemCt"), push.bytes("sharedSecret")),
        )) {
            assertEquals(XWing.PUBLIC_SIZE, public.size)
            assertEquals(XWing.CIPHERTEXT_SIZE, ct.size)
            assertArrayEquals(secret, XWing.decapsulate(seed, ct))
            val encapsulated = XWing.encapsulate(public, fixedRandom(randomness))
            assertArrayEquals(ct, encapsulated.ciphertext)
            assertArrayEquals(secret, encapsulated.secret)
        }
        assertFails<IllegalArgumentException> { XWing.publicKey(ByteArray(31)) }
        assertFails<IllegalArgumentException> { XWing.encapsulate(ByteArray(32)) }
        assertFails<IllegalArgumentException> { XWing.decapsulate(hs.bytes("deviceEphSeed"), ByteArray(XWing.CIPHERTEXT_SIZE - 1)) }
    }

    @Test fun `handshake signatures and both channel keys match upstream`() {
        val cid = requireNotNull(keys.text("computerId")).decodeBase64Url(16)
        val input = RelayCrypto.hs1Input(cid, keys.bytes("deviceSignPub"), hs.bytes("deviceEphPub"), hs.bytes("n"))
        assertArrayEquals(hs.bytes("hs1SignInput"), input)
        assertArrayEquals(hs.bytes("hs1Sig"), RelayCrypto.sign(keys.bytes("deviceSignSeed"), input))
        val transcript = RelayCrypto.transcriptHash(cid, keys.bytes("deviceSignPub"), hs.bytes("deviceEphPub"), hs.bytes("n"), hs.bytes("ct"))
        assertArrayEquals(hs.bytes("transcriptHash"), transcript)
        assertArrayEquals(hs.bytes("hs2Sig"), RelayCrypto.sign(keys.bytes("hostSignSeed"), transcript))
        assertTrue(RelayCrypto.verify(keys.bytes("hostSignPub"), transcript, hs.bytes("hs2Sig")))
        val derived = RelayCrypto.channelKeys(hs.bytes("sharedSecret"), transcript)
        assertArrayEquals(hs.bytes("prk"), derived.prk)
        assertArrayEquals(hs.bytes("kD2H"), derived.d2h)
        assertArrayEquals(hs.bytes("kH2D"), derived.h2d)
        val identity = DeviceIdentity(keys.bytes("deviceSignSeed"), fixture.getValue("push").jsonObject.bytes("pushSeed"))
        val computer = Computer(requireNotNull(keys.text("computerId")), "Fixture", requireNotNull(keys.text("hostSignPub")))
        val handshake = Handshake(computer, identity, hs.bytes("deviceEphSeed"), hs.bytes("n"))
        val hello = handshake.hello(false)
        assertEquals("2", hello.text("v"))
        assertEquals(hs.text("deviceEphPub"), hello.text("ek"))
        assertEquals(hs.text("hs1Sig"), hello.text("sig"))
        val actual = handshake.finish(hs.bytes("ct"), hs.bytes("hs2Sig"))
        assertArrayEquals(derived.d2h, actual.d2h)
        assertArrayEquals(derived.h2d, actual.h2d)
        // A welcome whose ciphertext isn't X-Wing's size is a protocol error, before any signature check.
        assertFails<IllegalArgumentException> { handshake.finish(hs.bytes("ct").copyOf(32), hs.bytes("hs2Sig")) }
    }

    @Test fun `every upstream encrypted frame is byte identical`() {
        fixture.getValue("frames").jsonArray.forEach { element ->
            val frame = element.jsonObject
            val key = hs.bytes(if (frame.text("dir") == "d2h") "kD2H" else "kH2D")
            val counter = frame.getValue("c").jsonPrimitive.long
            val final = frame.getValue("final").jsonPrimitive.boolean
            val message = requireNotNull(frame.text("message")).toByteArray()
            val encrypted = RelayCrypto.sealFrame(key, counter, final, message)
            assertArrayEquals(frame.bytes("d"), encrypted)
            val opened = RelayCrypto.openFrame(key, counter, encrypted)
            assertEquals(final, opened.first)
            assertArrayEquals(message, opened.second)
        }
    }

    @Test fun `signed HTTP requests match the canonical authority path and body bytes`() {
        val request = fixture.getValue("requestSig").jsonObject
        val identity = DeviceIdentity(keys.bytes("deviceSignSeed"), ByteArray(32) { 12 })
        val url = ("https://" + request.text("authority") + request.text("pathAndQuery")).toHttpUrl()
        val header = RequestSigner.header(identity, requireNotNull(request.text("method")), url,
            timestamp = request.getValue("ts").jsonPrimitive.long, nonce = request.bytes("nonce"))
        assertEquals(request.text("header"), "Codync-Sig: $header")
        val changed = RequestSigner.header(identity, "GET", url, byteArrayOf(1), request.getValue("ts").jsonPrimitive.long, request.bytes("nonce"))
        assertFalse(header == changed)
    }

    @Test fun `sealed notifications open with the X-Wing push identity`() {
        val push = fixture.getValue("push").jsonObject
        val cid = requireNotNull(keys.text("computerId"))
        val raw = push.bytes("sealed")
        assertArrayEquals(push.bytes("kemCt"), raw.copyOf(XWing.CIPHERTEXT_SIZE))
        val salt = RelayCrypto.sha256(RelayCrypto.label("codync/push/v2"), cid.decodeBase64Url(16), push.bytes("pushPub"), push.bytes("kemCt"))
        assertArrayEquals(push.bytes("key"), RelayCrypto.expand(RelayCrypto.extract(salt, push.bytes("sharedSecret")), "codync/push-key/v2"))
        val opened = RelayCrypto.openPush(requireNotNull(push.text("sealed")), cid, push.bytes("pushSeed"))
        assertEquals(push.text("plaintext"), opened.toString(Charsets.UTF_8))
        val identity = DeviceIdentity(keys.bytes("deviceSignSeed"), push.bytes("pushSeed"))
        assertEquals(push.text("pushPub"), identity.pushKey)
        assertEquals(push.text("plaintext"), identity.openPush(requireNotNull(push.text("sealed")), cid).toString(Charsets.UTF_8))
        // Too short to hold a ciphertext and a tag, or sealed to another key: never opened.
        assertFails<IllegalArgumentException> { RelayCrypto.openPush(raw.copyOf(XWing.CIPHERTEXT_SIZE + 16).base64Url(), cid, push.bytes("pushSeed")) }
        assertFails<SecurityException> { RelayCrypto.openPush(requireNotNull(push.text("sealed")), cid, ByteArray(32) { 9 }) }
    }

    @Test fun `account commit and six digit code match upstream SAS vectors`() {
        val sas = fixture.getValue("sas").jsonObject
        assertArrayEquals(sas.bytes("commit"), RelayCrypto.sasCommit(keys.bytes("deviceSignPub"), sas.bytes("deviceNonce")))
        assertEquals(sas.text("code"), RelayCrypto.sasCode(keys.bytes("hostSignPub"), keys.bytes("deviceSignPub"),
            sas.bytes("deviceNonce"), sas.bytes("hostNonce")))
        assertFails<IllegalArgumentException> { RelayCrypto.sasCode(ByteArray(31), ByteArray(32), ByteArray(32), ByteArray(32)) }
    }

    @Test fun `the pairing check code matches the host's`() {
        val pairCheck = fixture.getValue("pairCheck").jsonObject
        assertEquals(pairCheck.text("code"), RelayCrypto.pairCheck(keys.bytes("deviceSignPub"), keys.bytes("hostSignPub")))
    }

    @Test fun `mailbox v2 seals byte for byte and encapsulates afresh every time`() {
        val mailbox = fixture.getValue("mailbox").jsonObject
        val cid = requireNotNull(keys.text("computerId")).decodeBase64Url(16)
        val dk = keys.bytes("deviceSignPub")
        val kct = mailbox.bytes("kemCt")
        val salt = RelayCrypto.sha256(RelayCrypto.label("codync/mbox/v2"), cid, dk, keys.bytes("hostBoxPub"), kct)
        val key = RelayCrypto.expand(RelayCrypto.extract(salt, mailbox.bytes("sharedSecret")), "codync/mbox-key/v2")
        assertArrayEquals(mailbox.bytes("key"), key)
        val plain = requireNotNull(mailbox.text("plaintext")).toByteArray()
        val ct = RelayCrypto.crypt(true, key, ByteArray(12), dk + requireNotNull(mailbox.text("clientNonce")).toByteArray(), plain)
        assertArrayEquals(mailbox.bytes("ciphertext"), ct)
        assertArrayEquals(mailbox.bytes("sig"), RelayCrypto.sign(keys.bytes("deviceSignSeed"), RelayCrypto.label("codync/mbox/v2") + cid + kct + ct))
        val identity = DeviceIdentity(keys.bytes("deviceSignSeed"), ByteArray(32) { 12 })
        val computerId = requireNotNull(keys.text("computerId"))
        val boxKey = keys.bytes("hostBoxPub")
        val sealed = RelayCrypto.sealMailbox(plain, computerId, boxKey, identity, requireNotNull(mailbox.text("clientNonce")),
            fixedRandom(mailbox.bytes("encapsRandomness")))
        assertEquals(mailbox.text("blob"), sealed)
        val first = RelayCrypto.sealMailbox(plain, computerId, boxKey, identity, "new-attempt").decodeBase64Url()
        val second = RelayCrypto.sealMailbox(plain, computerId, boxKey, identity, "new-attempt").decodeBase64Url()
        assertFalse(first.copyOf(XWing.CIPHERTEXT_SIZE).contentEquals(second.copyOf(XWing.CIPHERTEXT_SIZE)))
        // A classical (X25519) box key can't be sealed to.
        assertFails<IllegalArgumentException> { RelayCrypto.sealMailbox(plain, computerId, ByteArray(32), identity, "n") }
        // The sealed blob (kct 1120 + sig 64 + tag 16 + plaintext) stays within the relay's 64 KiB cap.
        val maxPlain = 64 * 1024 - (XWing.CIPHERTEXT_SIZE + 64 + 16)
        assertEquals(64 * 1024, RelayCrypto.sealMailbox(ByteArray(maxPlain), computerId, boxKey, identity, "max").decodeBase64Url().size)
        assertFails<IllegalArgumentException> { RelayCrypto.sealMailbox(ByteArray(maxPlain + 1), computerId, boxKey, identity, "over") }
    }

    @Test fun `forged host signatures are rejected`() {
        val signature = hs.bytes("hs2Sig").apply { this[0] = (this[0].toInt() xor 1).toByte() }
        assertFalse(RelayCrypto.verify(keys.bytes("hostSignPub"), hs.bytes("transcriptHash"), signature))
        val computer = Computer(requireNotNull(keys.text("computerId")), "Fixture", requireNotNull(keys.text("hostSignPub")))
        val handshake = Handshake(computer, DeviceIdentity(keys.bytes("deviceSignSeed"), ByteArray(32) { 12 }), hs.bytes("deviceEphSeed"), hs.bytes("n"))
        assertFails<SecurityException> { handshake.finish(hs.bytes("ct"), signature) }
    }

    @Test fun `reassembly preserves message boundaries and rejects replay`() {
        val key = hs.bytes("kD2H")
        val message = ByteArray(RelayCrypto.CHUNK_SIZE + 17) { (it % 251).toByte() }
        val sealer = FrameSealer(key)
        val opener = FrameOpener(key)
        val frames = sealer.seal(message)
        assertEquals(2, frames.size)
        assertEquals(null, opener.open(frames[0]))
        assertArrayEquals(message, opener.open(frames[1]))
        val second = sealer.seal(byteArrayOf(3)).single()
        assertArrayEquals(byteArrayOf(3), opener.open(second))
        assertFails<IllegalArgumentException> { opener.open(second) }
    }

    @Test fun `bad tags oversize messages invalid flags and skipped counters are rejected`() {
        val key = hs.bytes("kD2H")
        val frame = FrameSealer(key).seal(byteArrayOf(1, 2, 3)).single()
        assertFails<IllegalArgumentException> { FrameOpener(key).open(frame.copy(counter = 1)) }
        val corrupt = frame.data.copyOf().apply { this[lastIndex] = (this[lastIndex].toInt() xor 1).toByte() }
        assertFails<SecurityException> { FrameOpener(key).open(frame.copy(data = corrupt)) }
        assertFails<IllegalArgumentException> { FrameOpener(key, limit = 2).open(frame) }
        assertFails<IllegalArgumentException> { FrameSealer(key).seal(ByteArray(RelayCrypto.MAX_OUTBOUND + 1)) }
        val malformed = RelayCrypto.crypt(true, key, ByteArray(12), RelayCrypto.label("codync/frame/v1") + 0L.bigEndian(), byteArrayOf(2))
        assertFails<IllegalArgumentException> { RelayCrypto.openFrame(key, 0, malformed) }
    }
}

/** Feeds BouncyCastle the vectors' encapsulation randomness: 32 bytes for ML-KEM's message, then the X25519 ephemeral. */
internal fun fixedRandom(bytes: ByteArray): java.security.SecureRandom = org.bouncycastle.crypto.prng.FixedSecureRandom(bytes)

internal inline fun <reified T : Throwable> assertFails(block: () -> Unit): T {
    try { block() } catch (error: Throwable) {
        if (error is T) return error
        throw AssertionError("Expected ${T::class.simpleName}, got ${error::class.simpleName}", error)
    }
    throw AssertionError("Expected ${T::class.simpleName}")
}
