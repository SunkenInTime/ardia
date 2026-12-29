package com.ardia.browser

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.security.KeyFactory
import java.security.MessageDigest
import java.security.Signature
import java.security.spec.X509EncodedKeySpec
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class SoftwarePasskeysTest {
    private val context = InstrumentationRegistry.getInstrumentation().context

    @Test
    fun aRegisteredPasskeySignsInWithASignatureItsPublicKeyVerifies() {
        val rpId = "rp${System.nanoTime()}.example"
        val created = JSONObject(
            SoftwarePasskeys.register(
                context,
                JSONObject().put("rp", JSONObject().put("id", rpId)).put("user", JSONObject().put("id", SoftwarePasskeys.b64url("user".toByteArray())).put("name", "tester")).put("challenge", "Y2hhbGxlbmdl").toString(),
                "https://$rpId",
            ),
        )
        val publicKey = KeyFactory.getInstance("EC").generatePublic(X509EncodedKeySpec(SoftwarePasskeys.fromB64url(created.getJSONObject("response").getString("publicKey"))))
        val hash = MessageDigest.getInstance("SHA-256").digest("client data".toByteArray())
        val asserted = JSONObject(SoftwarePasskeys.assert(context, JSONObject().put("rpId", rpId).put("challenge", "Y2hhbGxlbmdl").toString(), "https://$rpId", hash, null)!!)
        assertEquals(created.getString("id"), asserted.getString("id"))
        val response = asserted.getJSONObject("response")
        val authData = SoftwarePasskeys.fromB64url(response.getString("authenticatorData"))
        assertArrayEquals(MessageDigest.getInstance("SHA-256").digest(rpId.toByteArray()), authData.copyOfRange(0, 32))
        assertArrayEquals("user".toByteArray(), SoftwarePasskeys.fromB64url(response.getString("userHandle")))
        val verified = Signature.getInstance("SHA256withECDSA").run {
            initVerify(publicKey)
            update(authData)
            update(hash)
            verify(SoftwarePasskeys.fromB64url(response.getString("signature")))
        }
        assertTrue(verified)
        assertNull(SoftwarePasskeys.assert(context, JSONObject().put("rpId", "other.example").put("challenge", "Y2hhbGxlbmdl").toString(), "https://other.example", hash, null))
    }
}
