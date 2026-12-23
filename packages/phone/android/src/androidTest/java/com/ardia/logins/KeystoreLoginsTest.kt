package com.ardia.logins

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.ardia.sync.LoginConnection
import com.ardia.sync.PasswordKeyWrapper
import com.ardia.sync.SyncedLogin
import com.ardia.sync.SyncedLoginOwner
import com.ardia.sync.SyncedProfile
import com.ardia.sync.core.SyncKeys
import java.io.File
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class KeystoreLoginsTest {
    private val context get() = InstrumentationRegistry.getInstrumentation().targetContext
    private val keys = KeystoreLoginKeys(prefix = KeystoreLoginKeys.TEST_PREFIX, legacy = null)
    private val directory get() = File(context.noBackupFilesDir, "LoginsTest")
    private val sync = SyncKeys(ByteArray(32) { it.toByte() })
    private val shop = SyncedLogin("https://shop.example", "ada", sync.sealPassword("correct horse", "https://shop.example", "ada"))
    private val wrapper = PasswordKeyWrapper { public, binding -> runCatching { sync.wrapPasswordKey(public, binding) }.getOrNull() }
    private val deviceSecure: Boolean get() = LoginStore.deviceSecure(context)
    private val lockReady: Boolean get() = LoginStore.lock(context) == Readiness.READY

    @After
    fun cleanUp() {
        LoginStore(LoginFiles(directory), keys, object : LoginConditions {
            override fun switchedOn() = false

            override fun capable() = Readiness.READY

            override fun lock() = Readiness.READY
        }).revoke()
        directory.deleteRecursively()
    }

    private fun store(): LoginStore {
        val store = LoginStore(LoginFiles(directory), keys, object : LoginConditions {
            override fun switchedOn() = true

            override fun capable() = Readiness.READY

            override fun lock() = LoginStore.lock(context)
        })
        store.session(LoginConnection("s1", 0))
        store.mirror(LoginConnection("s1", 0), listOf(SyncedLoginOwner("p1", listOf(shop))), false, listOf(SyncedProfile(syncId = "p1", name = "Personal", isDefault = true, loginsOwner = "p1")), true, wrapper)
        return store
    }

    @Test
    fun cleanupNeverTouchesTheAppsOwnLoginKeys() {
        val store = java.security.KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val canary = KeystoreLoginKeys.PREFIX + "canary-" + System.nanoTime()
        java.security.KeyPairGenerator.getInstance(android.security.keystore.KeyProperties.KEY_ALGORITHM_RSA, "AndroidKeyStore").apply {
            initialize(android.security.keystore.KeyGenParameterSpec.Builder(canary, android.security.keystore.KeyProperties.PURPOSE_DECRYPT).setKeySize(2048).build())
            generateKeyPair()
        }
        try {
            assertTrue(store.containsAlias(canary))
            cleanUp()
            assertTrue("the test's cleanup deleted a key in the app's namespace", java.security.KeyStore.getInstance("AndroidKeyStore").apply { load(null) }.containsAlias(canary))
            assertFalse(keys.activations()!!.any { it.startsWith("canary-") })
        } finally {
            runCatching { java.security.KeyStore.getInstance("AndroidKeyStore").apply { load(null) }.deleteEntry(canary) }
        }
    }

    @Test
    fun withoutAScreenLockNoKeyPairIsMadeAndNothingIsStored() {
        assumeTrue(!deviceSecure)
        val store = store()
        assertEquals(0, store.count)
        assertEquals(emptyList<String>(), keys.activations())
        assertTrue(directory.list().isNullOrEmpty())
    }

    @Test
    fun withAScreenLockTheIndexIsWrittenUnattendedTheKeyNeedsTheUserAndRevokeLeavesNoAliasAndNoFiles() {
        assumeTrue(deviceSecure && lockReady)
        val store = store()
        assertEquals(1, store.count)
        val activation = store.activation!!
        assertTrue(keys.exists(activation))
        assertEquals(listOf(LoginFiles.INDEX, LoginFiles.KEY, LoginFiles.STATE), directory.list()!!.sorted())
        assertFalse(File(directory, LoginFiles.INDEX).readText().contains("correct horse"))
        val entry = store.offers(PageOrigin("shop.example", null)).single()
        val wrapped = java.util.Base64.getDecoder().decode(Regex("\"wrapped\":\"([^\"]+)\"").find(File(directory, LoginFiles.KEY).readText())!!.groupValues[1])
        val refused = runCatching { keys.decrypter(activation).doFinal(wrapped) }.exceptionOrNull()
        val causes = generateSequence(refused) { it.cause }.toList()
        val needsTheUser = causes.any { cause ->
            cause is android.security.keystore.UserNotAuthenticatedException ||
                (android.os.Build.VERSION.SDK_INT >= 33 && cause is android.security.KeyStoreException && cause.requiresUserAuthentication())
        }
        assertTrue(causes.joinToString(" <- "), needsTheUser)
        assertNull(store.open(entry, { keys.decrypter(activation) }))
        assertTrue(keys.exists(activation))
        assertTrue(store.revoke())
        assertFalse(keys.exists(activation))
        assertEquals(emptyList<String>(), keys.activations())
        assertTrue(directory.list().isNullOrEmpty())
        assertEquals(0, store.count)
    }
}
