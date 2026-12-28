package com.codync.android.core

import java.security.SecureRandom
import org.bouncycastle.crypto.prng.FixedSecureRandom
import org.bouncycastle.pqc.crypto.xwing.XWingKEMExtractor
import org.bouncycastle.pqc.crypto.xwing.XWingKEMGenerator
import org.bouncycastle.pqc.crypto.xwing.XWingKeyGenerationParameters
import org.bouncycastle.pqc.crypto.xwing.XWingKeyPairGenerator
import org.bouncycastle.pqc.crypto.xwing.XWingPrivateKeyParameters
import org.bouncycastle.pqc.crypto.xwing.XWingPublicKeyParameters

/**
 * X-Wing (ML-KEM-768 + X25519, draft-connolly-cfrg-xwing-kem) from BouncyCastle, every key agreement of the relay
 * protocol (docs/reference/remote-relay.md). Private keys are 32-byte seeds; BC doesn't check sizes, so this does.
 */
internal object XWing {
    const val SEED_SIZE = 32
    const val PUBLIC_SIZE = 1216
    const val CIPHERTEXT_SIZE = 1120

    /** The 32-byte shared secret and the ciphertext that carries it to the private key's owner. */
    class Encapsulated(val ciphertext: ByteArray, val secret: ByteArray)

    fun publicKey(seed: ByteArray): ByteArray {
        require(seed.size == SEED_SIZE) { "Invalid X-Wing seed" }
        // The generator draws exactly the 32-byte seed and expands it as the draft does (SHAKE256).
        val generator = XWingKeyPairGenerator().apply { init(XWingKeyGenerationParameters(FixedSecureRandom(seed.copyOf()))) }
        return (generator.generateKeyPair().public as XWingPublicKeyParameters).encoded
    }

    /** [random] is fresh for every call: a fixed one only reproduces the shared vectors in tests. */
    fun encapsulate(publicKey: ByteArray, random: SecureRandom = SecureRandom()): Encapsulated {
        require(publicKey.size == PUBLIC_SIZE) { "Invalid X-Wing public key" }
        val result = XWingKEMGenerator(random).generateEncapsulated(XWingPublicKeyParameters(publicKey))
        return Encapsulated(result.encapsulation, result.secret)
    }

    fun decapsulate(seed: ByteArray, ciphertext: ByteArray): ByteArray {
        require(seed.size == SEED_SIZE) { "Invalid X-Wing seed" }
        require(ciphertext.size == CIPHERTEXT_SIZE) { "Invalid X-Wing ciphertext" }
        return XWingKEMExtractor(XWingPrivateKeyParameters(seed.copyOf())).extractSecret(ciphertext)
    }
}
