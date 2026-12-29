package com.ardia.browser

import android.content.Context
import android.util.Base64
import java.io.ByteArrayOutputStream
import java.security.KeyFactory
import java.security.KeyPairGenerator
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.Signature
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec
import java.security.spec.PKCS8EncodedKeySpec
import org.json.JSONArray
import org.json.JSONObject

object SoftwarePasskeys {
    const val ARDIA_DEV_PACKAGE = "com.ardia.browser.android.dev"
    const val ARDIA_DEBUG_CERTIFICATE = "FA:C6:17:45:DC:09:03:78:6F:B9:ED:E6:2A:96:2B:39:9F:73:48:F0:BB:6F:89:9B:83:32:66:75:91:03:3B:9C"

    val privilegedBrowsers: String = JSONObject()
        .put(
            "apps",
            JSONArray().put(
                JSONObject().put("type", "android").put(
                    "info",
                    JSONObject()
                        .put("package_name", ARDIA_DEV_PACKAGE)
                        .put("signatures", JSONArray().put(JSONObject().put("build", "release").put("cert_fingerprint_sha256", ARDIA_DEBUG_CERTIFICATE))),
                ),
            ),
        )
        .toString()

    private const val STORE = "ardia-test-passkeys"
    private const val FLAG_USER_PRESENT = 0x01
    private const val FLAG_USER_VERIFIED = 0x04
    private const val FLAG_ATTESTED = 0x40

    data class Stored(val id: ByteArray, val rpId: String, val userHandle: ByteArray, val userName: String, val privateKey: ByteArray)

    fun b64url(bytes: ByteArray): String = Base64.encodeToString(bytes, Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP)

    fun fromB64url(text: String): ByteArray = Base64.decode(text, Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP)

    private fun sha256(bytes: ByteArray): ByteArray = MessageDigest.getInstance("SHA-256").digest(bytes)

    private fun store(context: Context) = context.getSharedPreferences(STORE, Context.MODE_PRIVATE)

    fun all(context: Context, rpId: String): List<Stored> = store(context).all.values.mapNotNull { raw ->
        val row = runCatching { JSONObject(raw as String) }.getOrNull() ?: return@mapNotNull null
        Stored(fromB64url(row.getString("id")), row.getString("rp"), fromB64url(row.getString("user")), row.getString("name"), fromB64url(row.getString("key")))
            .takeIf { it.rpId == rpId }
    }

    fun clientData(type: String, challenge: String, origin: String): ByteArray =
        JSONObject().put("type", type).put("challenge", challenge).put("origin", origin).put("crossOrigin", false).toString().toByteArray()

    fun register(context: Context, requestJson: String, origin: String): String {
        val request = JSONObject(requestJson)
        val rpId = request.getJSONObject("rp").optString("id").ifEmpty { android.net.Uri.parse(origin).host!! }
        val user = request.getJSONObject("user")
        val clientDataJson = clientData("webauthn.create", request.getString("challenge"), origin)
        val generator = KeyPairGenerator.getInstance("EC").apply { initialize(ECGenParameterSpec("secp256r1")) }
        val pair = generator.generateKeyPair()
        val id = ByteArray(16).also(SecureRandom()::nextBytes)
        val authData = authenticatorData(rpId, FLAG_USER_PRESENT or FLAG_USER_VERIFIED or FLAG_ATTESTED, attestedCredential(id, pair.public as ECPublicKey))
        val attestation = Cbor.map(listOf(Cbor.text("fmt") to Cbor.text("none"), Cbor.text("attStmt") to Cbor.map(emptyList()), Cbor.text("authData") to Cbor.bytes(authData)))
        store(context).edit().putString(
            b64url(id),
            JSONObject().put("id", b64url(id)).put("rp", rpId).put("user", user.getString("id")).put("name", user.optString("name")).put("key", b64url(pair.private.encoded)).toString(),
        ).commit()
        return JSONObject()
            .put("id", b64url(id))
            .put("rawId", b64url(id))
            .put("type", "public-key")
            .put("authenticatorAttachment", "platform")
            .put("clientExtensionResults", JSONObject())
            .put(
                "response",
                JSONObject()
                    .put("clientDataJSON", b64url(clientDataJson))
                    .put("attestationObject", b64url(attestation))
                    .put("authenticatorData", b64url(authData))
                    .put("publicKey", b64url(pair.public.encoded))
                    .put("publicKeyAlgorithm", -7)
                    .put("transports", JSONArray().put("internal").put("hybrid")),
            )
            .toString()
    }

    fun assert(context: Context, requestJson: String, origin: String, clientDataHash: ByteArray?, credentialId: ByteArray?): String? {
        val request = JSONObject(requestJson)
        val rpId = request.optString("rpId").ifEmpty { android.net.Uri.parse(origin).host!! }
        val allowed = request.optJSONArray("allowCredentials")?.let { list -> (0 until list.length()).map { list.getJSONObject(it).getString("id") }.toSet() }
        val chosen = all(context, rpId).firstOrNull { (credentialId == null || it.id.contentEquals(credentialId)) && (allowed.isNullOrEmpty() || b64url(it.id) in allowed) } ?: return null
        val clientDataJson = clientData("webauthn.get", request.getString("challenge"), origin)
        val authData = authenticatorData(rpId, FLAG_USER_PRESENT or FLAG_USER_VERIFIED, ByteArray(0))
        val key = KeyFactory.getInstance("EC").generatePrivate(PKCS8EncodedKeySpec(chosen.privateKey))
        val signature = Signature.getInstance("SHA256withECDSA").run {
            initSign(key)
            update(authData)
            update(clientDataHash ?: sha256(clientDataJson))
            sign()
        }
        return JSONObject()
            .put("id", b64url(chosen.id))
            .put("rawId", b64url(chosen.id))
            .put("type", "public-key")
            .put("authenticatorAttachment", "platform")
            .put("clientExtensionResults", JSONObject())
            .put(
                "response",
                JSONObject()
                    .put("clientDataJSON", b64url(clientDataJson))
                    .put("authenticatorData", b64url(authData))
                    .put("signature", b64url(signature))
                    .put("userHandle", b64url(chosen.userHandle)),
            )
            .toString()
    }

    private fun authenticatorData(rpId: String, flags: Int, attested: ByteArray): ByteArray = ByteArrayOutputStream().apply {
        write(sha256(rpId.toByteArray()))
        write(flags)
        write(byteArrayOf(0, 0, 0, 0))
        write(attested)
    }.toByteArray()

    private fun attestedCredential(id: ByteArray, key: ECPublicKey): ByteArray {
        val x = unsigned32(key.w.affineX.toByteArray())
        val y = unsigned32(key.w.affineY.toByteArray())
        val cose = Cbor.map(listOf(Cbor.int(1) to Cbor.int(2), Cbor.int(3) to Cbor.int(-7), Cbor.int(-1) to Cbor.int(1), Cbor.int(-2) to Cbor.bytes(x), Cbor.int(-3) to Cbor.bytes(y)))
        return ByteArrayOutputStream().apply {
            write(ByteArray(16))
            write(id.size shr 8)
            write(id.size and 0xff)
            write(id)
            write(cose)
        }.toByteArray()
    }

    private fun unsigned32(value: ByteArray): ByteArray = when {
        value.size == 32 -> value
        value.size > 32 -> value.copyOfRange(value.size - 32, value.size)
        else -> ByteArray(32 - value.size) + value
    }

    object Cbor {
        private fun head(major: Int, length: Long): ByteArray = when {
            length < 24 -> byteArrayOf(((major shl 5) or length.toInt()).toByte())
            length < 0x100 -> byteArrayOf(((major shl 5) or 24).toByte(), length.toByte())
            length < 0x10000 -> byteArrayOf(((major shl 5) or 25).toByte(), (length shr 8).toByte(), length.toByte())
            else -> byteArrayOf(((major shl 5) or 26).toByte(), (length shr 24).toByte(), (length shr 16).toByte(), (length shr 8).toByte(), length.toByte())
        }

        fun int(value: Long): ByteArray = if (value >= 0) head(0, value) else head(1, -1 - value)

        fun int(value: Int): ByteArray = int(value.toLong())

        fun bytes(value: ByteArray): ByteArray = head(2, value.size.toLong()) + value

        fun text(value: String): ByteArray = value.toByteArray().let { head(3, it.size.toLong()) + it }

        fun map(entries: List<Pair<ByteArray, ByteArray>>): ByteArray =
            entries.fold(head(5, entries.size.toLong())) { encoded, (key, value) -> encoded + key + value }
    }
}
