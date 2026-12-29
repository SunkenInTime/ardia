package com.ardia.logins

import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import com.ardia.sync.core.SyncKeys
import java.security.KeyFactory
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.PrivateKey
import java.security.PublicKey
import java.security.spec.RSAKeyGenParameterSpec
import java.security.spec.X509EncodedKeySpec
import javax.crypto.Cipher

interface LoginKeyPairs {
    fun create(activation: String): PublicKey?

    fun state(activation: String): Readiness

    fun decrypter(activation: String): Cipher

    fun delete(activation: String): Boolean

    fun activations(): List<String>?
}

class KeystoreLoginKeys(private val prefix: String = PREFIX, private val legacy: String? = LEGACY) : LoginKeyPairs {
    override fun create(activation: String): PublicKey? {
        val alias = aliasFor(activation)
        return try {
            val spec = KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_DECRYPT)
                .setAlgorithmParameterSpec(RSAKeyGenParameterSpec(KEY_BITS, RSAKeyGenParameterSpec.F4))
                .setDigests(KeyProperties.DIGEST_SHA256)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_RSA_OAEP)
                .setUserAuthenticationRequired(true)
                .setInvalidatedByBiometricEnrollment(true)
                .apply {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM) setUnlockedDeviceRequired(true)
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG or KeyProperties.AUTH_DEVICE_CREDENTIAL)
                }
                .build()
            val pair = KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_RSA, PROVIDER).run {
                initialize(spec)
                generateKeyPair()
            }
            KeyFactory.getInstance("RSA").generatePublic(X509EncodedKeySpec(pair.public.encoded))
        } catch (error: Exception) {
            runCatching { keyStore().deleteEntry(alias) }
            null
        }
    }

    override fun state(activation: String): Readiness = try {
        val store = keyStore()
        val private = if (store.containsAlias(aliasFor(activation))) store.getKey(aliasFor(activation), null) as? PrivateKey else null
        if (private == null) {
            Readiness.NOT_READY
        } else {
            Cipher.getInstance(SyncKeys.KEY_WRAP).init(Cipher.DECRYPT_MODE, private, SyncKeys.KEY_WRAP_PARAMETERS)
            Readiness.READY
        }
    } catch (invalidated: KeyPermanentlyInvalidatedException) {
        Readiness.NOT_READY
    } catch (other: Exception) {
        Readiness.UNKNOWN
    }

    override fun decrypter(activation: String): Cipher {
        val private = keyStore().getKey(aliasFor(activation), null) as? PrivateKey ?: throw KeyPermanentlyInvalidatedException("the logins key for this activation is gone")
        return Cipher.getInstance(SyncKeys.KEY_WRAP).apply { init(Cipher.DECRYPT_MODE, private, SyncKeys.KEY_WRAP_PARAMETERS) }
    }

    override fun delete(activation: String): Boolean = try {
        val store = keyStore()
        store.deleteEntry(aliasFor(activation))
        !store.containsAlias(aliasFor(activation))
    } catch (error: Exception) {
        false
    }

    override fun activations(): List<String>? = try {
        keyStore().aliases().toList().filter { (legacy != null && it == legacy) || it.startsWith(prefix) }.map { if (it == legacy) "" else it.removePrefix(prefix) }
    } catch (error: Exception) {
        null
    }

    fun exists(activation: String): Boolean = runCatching { keyStore().containsAlias(aliasFor(activation)) }.getOrDefault(true)

    private fun keyStore(): KeyStore = KeyStore.getInstance(PROVIDER).apply { load(null) }

    fun aliasFor(activation: String): String = if (activation.isEmpty()) legacy ?: prefix else prefix + activation

    companion object {
        const val LEGACY = "Ardia Logins Key"
        const val PREFIX = "Ardia Logins Key/"
        const val AUTHENTICATORS = android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_STRONG or android.hardware.biometrics.BiometricManager.Authenticators.DEVICE_CREDENTIAL
        private const val PROVIDER = "AndroidKeyStore"
        private const val KEY_BITS = 2048

        const val TEST_PREFIX = "Ardia Logins Test Key/"
    }
}
