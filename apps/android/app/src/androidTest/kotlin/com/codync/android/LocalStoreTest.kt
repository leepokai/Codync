package com.codync.android

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.core.Computer
import com.codync.android.core.DeviceIdentity
import com.codync.android.core.Login
import com.codync.android.core.NewThreadChoice
import com.codync.android.core.OutgoingFile
import com.codync.android.core.PendingSend
import com.codync.android.core.RelayCrypto
import com.codync.android.core.ThreadPick
import com.codync.android.core.ThreadPlace
import com.codync.android.core.ThreadReference
import com.codync.android.core.ThreadSetup
import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class LocalStoreTest {
    @Test fun identitySurvivesRecreationIsScopedAndChangesAfterReset() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val scope = "test-${java.util.UUID.randomUUID()}"
        val store = LocalStore(context, scope)
        try {
            val identity = store.identity()
            assertEquals(identity.publicKey, LocalStore(context, scope).identity().publicKey)
            val other = LocalStore(context, "$scope-other")
            try { assertNotEquals(identity.publicKey, other.identity().publicKey) } finally { other.erase() }
            store.completeSetup()
            store.erase()
            assertFalse(store.setupComplete())
            assertNotEquals(identity.publicKey, store.identity().publicKey)
        } finally { store.erase() }
    }

    /** A computer whose id matches its key, as saved computers must. */
    private fun computer(seed: Int, name: String): Computer {
        val key = DeviceIdentity(ByteArray(32) { seed.toByte() }, ByteArray(32)).publicKey
        return Computer(RelayCrypto.computerId(java.util.Base64.getUrlDecoder().decode(key)), name, key)
    }

    private val newThreadOverOne = KeptThreads(ThreadReference("mac", "ada", ThreadReference.Name.Task("t1")), starts = true,
        picked = NewThreadChoice("mac", "ada", cwd = "/work/site"))

    @Test fun whatTheThreadsTabOpensWithIsSavedPerAccount() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val scope = "test-${java.util.UUID.randomUUID()}"
        val store = LocalStore(context, scope)
        val other = LocalStore(context, "$scope-other")
        try {
            store.saveThreads(newThreadOverOne)
            assertEquals(newThreadOverOne, LocalStore(context, scope).threads())
            assertEquals("another account starts with a new thread", KeptThreads(), other.threads())
            val withoutBot = newThreadOverOne.copy(picked = NewThreadChoice("mac", model = ThreadPick(Login("codex", "work"), ThreadSetup.Model("gpt-5", mapOf("effort" to "high"))),
                approval = ThreadSetup.Approval("plan")))
            store.saveThreads(withoutBot)
            assertEquals("what it runs on is kept too", withoutBot, LocalStore(context, scope).threads())
            store.erase()
            assertEquals(KeptThreads(), store.threads())
        } finally { store.erase(); other.erase() }
    }

    @Test fun aNewAccountTakesTheSignedOutKeysAndComputers() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val scope = "test-${java.util.UUID.randomUUID()}"
        val signedOut = LocalStore(context, "$scope-local")
        val account = LocalStore(context, scope)
        try {
            val identity = signedOut.identity()
            signedOut.saveComputers(listOf(computer(1, "Mac mini")))
            signedOut.saveLastComputer("last")
            signedOut.saveThreads(newThreadOverOne)
            assertEquals(LocalStore.Adoption(1, MovedKeys.Moved), account.adopt(signedOut))
            assertEquals(identity.publicKey, account.identity().publicKey)
            assertEquals(listOf("Mac mini"), account.computers().map { it.name })
            assertEquals("last", account.lastComputer())
            assertEquals(newThreadOverOne, account.threads())
            assertFalse(signedOut.hasIdentity())
            assertTrue(signedOut.computers().isEmpty())
            assertNull("nothing left to move", account.adopt(signedOut))
        } finally { signedOut.erase(); account.erase() }
    }

    @Test fun aNewAccountsDraftsAndQueuedMessagesKeepTheirFiles() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val scope = "test-${java.util.UUID.randomUUID()}"
        val signedOut = LocalStore(context, "$scope-local")
        val account = LocalStore(context, scope)
        try {
            signedOut.identity()
            val mac = computer(1, "Mac mini")
            signedOut.saveComputers(listOf(mac))
            val photo = File(File(signedOut.directory, "outgoing").apply { mkdirs() }, java.util.UUID.randomUUID().toString()).apply { writeText("photo") }
            val file = OutgoingFile(photo.path, "photo.jpg", photo.length())
            DraftBook(signedOut.directory, mac.id).save(listOf(ComposerDraft("bot", "draft", listOf(file))))
            MirrorDatabase(context, signedOut.directory, mac.id).use { it.save(PendingSend("queued", "bot", "queued", 1, files = listOf(file))) }
            assertEquals(LocalStore.Adoption(1, MovedKeys.Moved), account.adopt(signedOut))
            val draft = DraftBook(account.directory, mac.id).read().single().files.single()
            val queued = MirrorDatabase(context, account.directory, mac.id).use { it.snapshot().pending.single().files.single() }
            for (moved in listOf(draft, queued)) {
                assertEquals(File(account.directory, "outgoing"), File(moved.path).parentFile)
                assertEquals("photo", File(moved.path).readText())
            }
            assertFalse("the signed-out folder is gone", photo.exists())
        } finally { signedOut.erase(); account.erase() }
    }

    @Test fun anAccountInUseKeepsItsKeyAndMergesTheComputers() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val scope = "test-${java.util.UUID.randomUUID()}"
        val signedOut = LocalStore(context, "$scope-local")
        val account = LocalStore(context, scope)
        try {
            val own = account.identity()
            account.saveComputers(listOf(computer(1, "Account copy")))
            signedOut.identity()
            signedOut.saveComputers(listOf(computer(1, "Signed-out copy"), computer(2, "Linux box")))
            assertEquals(LocalStore.Adoption(2, MovedKeys.Rescan), account.adopt(signedOut))
            assertEquals(own.publicKey, account.identity().publicKey)
            assertEquals(listOf("Account copy", "Linux box"), account.computers().map { it.name })
            assertFalse(signedOut.hasIdentity())
        } finally { signedOut.erase(); account.erase() }
    }

    @Test fun theShortcutsLeadIsSavedPerAccountAndAutomaticIsNone() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val store = LocalStore(context, "test-${java.util.UUID.randomUUID()}")
        try {
            assertNull(store.shortcutLead())
            store.saveShortcutLead("linux")
            assertEquals("linux", store.shortcutLead())
            store.saveShortcutLead(null)
            assertNull(store.shortcutLead())
        } finally { store.erase() }
    }

    @Test fun theLastNewThreadIsSavedPerAccount() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val scope = "test-${java.util.UUID.randomUUID()}"
        val store = LocalStore(context, scope)
        val other = LocalStore(context, "$scope-other")
        try {
            assertNull(store.lastNewThread())
            val choice = NewThreadChoice("laptop", "scout", cwd = "/p/pace", place = ThreadPlace.Worktree,
                model = ThreadPick(Login("claude", "work"), ThreadSetup.Model("opus", mapOf("effort" to "high"))))
            store.saveLastNewThread(choice)
            assertEquals(choice, LocalStore(context, scope).lastNewThread())
            assertNull(other.lastNewThread())
        } finally { store.erase(); other.erase() }
    }

    @Test fun anIdentityFromBeforeXWingKeepsItsDeviceKeyAndGetsAFreshPushKey() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val scope = "test-${java.util.UUID.randomUUID()}"
        val store = LocalStore(context, scope)
        try {
            store.identity() // Makes this scope's Keystore key.
            // The record before X-Wing: the signing seed, then an X25519 push seed, 64 bytes sealed the same way.
            val signing = ByteArray(32) { 3 }
            val oldPush = ByteArray(32) { 12 }
            val scopeId = java.security.MessageDigest.getInstance("SHA-256").digest(scope.toByteArray()).joinToString("") { "%02x".format(it) }
            val keys = java.security.KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
            val cipher = javax.crypto.Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(javax.crypto.Cipher.ENCRYPT_MODE, keys.getKey("codync.identity.$scopeId", null) as javax.crypto.SecretKey)
            cipher.updateAAD(scopeId.toByteArray())
            File(store.directory, "identity").writeBytes(cipher.iv + cipher.doFinal(signing + oldPush))

            val upgraded = store.identity()
            val classical = DeviceIdentity(signing, oldPush)
            // Computers still know this phone; the push key is new, never the old seed's.
            assertEquals(classical.publicKey, upgraded.publicKey)
            assertNotEquals(classical.pushKey, upgraded.pushKey)
            assertEquals(1216, java.util.Base64.getUrlDecoder().decode(upgraded.pushKey).size)
            // Upgraded once, in place.
            assertEquals(upgraded.pushKey, LocalStore(context, scope).identity().pushKey)
        } finally { store.erase() }
    }

    @Test fun aComputerSavedWithAClassicalBoxKeyStaysWithItsKeyUnpinned() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val store = LocalStore(context, "test-${java.util.UUID.randomUUID()}")
        try {
            val computer = computer(1, "Mac mini")
            val classical = computer.copy(boxKey = java.util.Base64.getUrlEncoder().withoutPadding().encodeToString(ByteArray(32) { 2 }))
            File(store.directory, "computers.json").writeText(Json.encodeToString(listOf(classical)))
            assertEquals(listOf(computer), store.computers())
        } finally { store.erase() }
    }

    @Test fun cryptoOpensTheSharedPushVectorOnAndroidWithoutARegisteredProvider() {
        val assets = InstrumentationRegistry.getInstrumentation().context.assets
        val fixture = assets.open("remote-relay-vectors.json").bufferedReader().use { Json.parseToJsonElement(it.readText()).jsonObject }
        val keys = fixture.getValue("keys").jsonObject
        val push = fixture.getValue("push").jsonObject
        val identity = DeviceIdentity(ByteArray(32) { 3 }, ByteArray(32) { 12 })
        assertEquals(keys.getValue("deviceSignPub").jsonPrimitive.content, identity.publicKey)
        assertEquals(push.getValue("pushPub").jsonPrimitive.content, identity.pushKey)
        val result = identity.openPush(push.getValue("sealed").jsonPrimitive.content, keys.getValue("computerId").jsonPrimitive.content)
        assertEquals(push.getValue("plaintext").jsonPrimitive.content, result.toString(Charsets.UTF_8))
    }
}

