package com.codync.android.screenshots

import android.security.keystore.KeyGenParameterSpec
import java.io.InputStream
import java.io.OutputStream
import java.security.Key
import java.security.KeyStoreSpi
import java.security.Provider
import java.security.SecureRandom
import java.security.Security
import java.security.cert.Certificate
import java.security.spec.AlgorithmParameterSpec
import java.util.Collections
import java.util.Date
import java.util.Enumeration
import java.util.concurrent.ConcurrentHashMap
import javax.crypto.KeyGeneratorSpi
import javax.crypto.SecretKey
import javax.crypto.spec.SecretKeySpec

/** Android's key store, which the JVM lacks: AES keys kept in memory, enough for `LocalStore`'s wrapping key. */
internal object MemoryKeyStore {
    val keys: MutableMap<String, SecretKey> = ConcurrentHashMap()

    fun install() {
        if (Security.getProvider(NAME) == null) Security.addProvider(Installed())
    }

    private const val NAME = "AndroidKeyStore"

    private class Installed : Provider(NAME, 1.0, "In memory") {
        init {
            put("KeyStore.$NAME", Store::class.java.name)
            put("KeyGenerator.AES", Generator::class.java.name)
        }
    }

    class Generator : KeyGeneratorSpi() {
        private lateinit var alias: String
        override fun engineInit(random: SecureRandom?) = Unit
        override fun engineInit(size: Int, random: SecureRandom?) = Unit
        override fun engineInit(spec: AlgorithmParameterSpec, random: SecureRandom?) { alias = (spec as KeyGenParameterSpec).keystoreAlias }
        override fun engineGenerateKey(): SecretKey = SecretKeySpec(ByteArray(32) { 7 }, "AES").also { keys[alias] = it }
    }

    class Store : KeyStoreSpi() {
        override fun engineLoad(stream: InputStream?, password: CharArray?) = Unit
        override fun engineGetKey(alias: String, password: CharArray?): Key? = keys[alias]
        override fun engineDeleteEntry(alias: String) { keys.remove(alias) }
        override fun engineAliases(): Enumeration<String> = Collections.enumeration(keys.keys)
        override fun engineContainsAlias(alias: String) = alias in keys
        override fun engineSize() = keys.size
        override fun engineIsKeyEntry(alias: String) = alias in keys
        override fun engineIsCertificateEntry(alias: String) = false
        override fun engineGetCertificate(alias: String): Certificate? = null
        override fun engineGetCertificateChain(alias: String): Array<Certificate>? = null
        override fun engineGetCertificateAlias(certificate: Certificate?): String? = null
        override fun engineGetCreationDate(alias: String): Date? = null
        override fun engineSetKeyEntry(alias: String, key: Key, password: CharArray?, chain: Array<Certificate>?) = unsupported()
        override fun engineSetKeyEntry(alias: String, key: ByteArray, chain: Array<Certificate>?) = unsupported()
        override fun engineSetCertificateEntry(alias: String, certificate: Certificate) = unsupported()
        override fun engineStore(stream: OutputStream?, password: CharArray?) = unsupported()
        private fun unsupported(): Nothing = throw UnsupportedOperationException()
    }
}
