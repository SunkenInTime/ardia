package com.ardia.browser

import android.app.Activity
import android.app.PendingIntent
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.os.OutcomeReceiver
import android.util.Log
import androidx.annotation.RequiresApi
import androidx.credentials.CreatePublicKeyCredentialRequest
import androidx.credentials.CreatePublicKeyCredentialResponse
import androidx.credentials.GetCredentialResponse
import androidx.credentials.GetPublicKeyCredentialOption
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.ClearCredentialException
import androidx.credentials.exceptions.CreateCredentialException
import androidx.credentials.exceptions.CreateCredentialUnknownException
import androidx.credentials.exceptions.GetCredentialException
import androidx.credentials.exceptions.GetCredentialUnknownException
import androidx.credentials.provider.BeginCreateCredentialRequest
import androidx.credentials.provider.BeginCreateCredentialResponse
import androidx.credentials.provider.BeginCreatePublicKeyCredentialRequest
import androidx.credentials.provider.BeginGetCredentialRequest
import androidx.credentials.provider.BeginGetCredentialResponse
import androidx.credentials.provider.BeginGetPublicKeyCredentialOption
import androidx.credentials.provider.CallingAppInfo
import androidx.credentials.provider.CreateEntry
import androidx.credentials.provider.CredentialProviderService
import androidx.credentials.provider.PendingIntentHandler
import androidx.credentials.provider.ProviderClearCredentialStateRequest
import androidx.credentials.provider.PublicKeyCredentialEntry
import org.json.JSONObject

private const val TAG = "ArdiaTestPasskeys"
private const val CREATE = "com.ardia.browser.test.PASSKEY_CREATE"
private const val GET = "com.ardia.browser.test.PASSKEY_GET"
private const val CREDENTIAL_ID = "credentialId"

private fun privilegedOrigin(info: CallingAppInfo): String? = runCatching { info.getOrigin(SoftwarePasskeys.privilegedBrowsers) }.getOrNull()

@RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
class TestPasskeyProvider : CredentialProviderService() {
    private var requestCodes = 0

    private fun pending(action: String, extras: Bundle = Bundle()): PendingIntent =
        PendingIntent.getActivity(
            this,
            ++requestCodes,
            Intent(this, TestPasskeyActivity::class.java).setAction(action).putExtras(extras),
            PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )

    override fun onBeginCreateCredentialRequest(
        request: BeginCreateCredentialRequest,
        cancellationSignal: CancellationSignal,
        callback: OutcomeReceiver<BeginCreateCredentialResponse, CreateCredentialException>,
    ) {
        val caller = request.callingAppInfo
        Log.i(TAG, "begin create from ${caller?.packageName} origin=${caller?.let(::privilegedOrigin)}")
        if (request !is BeginCreatePublicKeyCredentialRequest || (caller != null && privilegedOrigin(caller) == null)) {
            callback.onResult(BeginCreateCredentialResponse())
            return
        }
        callback.onResult(BeginCreateCredentialResponse(createEntries = listOf(CreateEntry.Builder("Ardia test passkeys", pending(CREATE)).build())))
    }

    override fun onBeginGetCredentialRequest(
        request: BeginGetCredentialRequest,
        cancellationSignal: CancellationSignal,
        callback: OutcomeReceiver<BeginGetCredentialResponse, GetCredentialException>,
    ) {
        val caller = request.callingAppInfo
        Log.i(TAG, "begin get from ${caller?.packageName} origin=${caller?.let(::privilegedOrigin)}")
        if (caller != null && privilegedOrigin(caller) == null) {
            callback.onResult(BeginGetCredentialResponse())
            return
        }
        val entries = request.beginGetCredentialOptions.filterIsInstance<BeginGetPublicKeyCredentialOption>().flatMap { option ->
            val rpId = runCatching { JSONObject(option.requestJson).optString("rpId") }.getOrNull().orEmpty()
            SoftwarePasskeys.all(this, rpId).map { stored ->
                val extras = Bundle().apply { putString(CREDENTIAL_ID, SoftwarePasskeys.b64url(stored.id)) }
                PublicKeyCredentialEntry.Builder(this, if (caller == null) "Ardia test passkey" else stored.userName.ifEmpty { "Ardia test passkey" }, pending(GET, extras), option).build()
            }
        }
        callback.onResult(BeginGetCredentialResponse(credentialEntries = entries))
    }

    override fun onClearCredentialStateRequest(
        request: ProviderClearCredentialStateRequest,
        cancellationSignal: CancellationSignal,
        callback: OutcomeReceiver<Void?, ClearCredentialException>,
    ) {
        callback.onResult(null)
    }
}

@RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
class TestPasskeyActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val result = Intent()
        when (intent.action) {
            CREATE -> answerCreate(result)
            GET -> answerGet(result)
        }
        setResult(RESULT_OK, result)
        finish()
    }

    private fun answerCreate(result: Intent) {
        val request = PendingIntentHandler.retrieveProviderCreateCredentialRequest(intent)
        val call = request?.callingRequest as? CreatePublicKeyCredentialRequest
        val origin = request?.callingAppInfo?.let(::privilegedOrigin)
        Log.i(TAG, "create from ${request?.callingAppInfo?.packageName} origin=$origin")
        if (call == null || origin == null) {
            PendingIntentHandler.setCreateCredentialException(result, CreateCredentialUnknownException("caller is not an allowed browser"))
            return
        }
        val json = runCatching { SoftwarePasskeys.register(this, call.requestJson, origin.trimEnd('/')) }.getOrNull()
        if (json == null) {
            PendingIntentHandler.setCreateCredentialException(result, CreateCredentialUnknownException("the request could not be read"))
            return
        }
        PendingIntentHandler.setCreateCredentialResponse(result, CreatePublicKeyCredentialResponse(json))
    }

    private fun answerGet(result: Intent) {
        val request = PendingIntentHandler.retrieveProviderGetCredentialRequest(intent)
        val option = request?.credentialOptions?.filterIsInstance<GetPublicKeyCredentialOption>()?.firstOrNull()
        val origin = request?.callingAppInfo?.let(::privilegedOrigin)
        Log.i(TAG, "get from ${request?.callingAppInfo?.packageName} origin=$origin")
        val chosen = intent.getStringExtra(CREDENTIAL_ID)?.let(SoftwarePasskeys::fromB64url)
        val json = if (option != null && origin != null) runCatching { SoftwarePasskeys.assert(this, option.requestJson, origin.trimEnd('/'), option.clientDataHash, chosen) }.getOrNull() else null
        if (json == null) {
            PendingIntentHandler.setGetCredentialException(result, GetCredentialUnknownException("caller is not an allowed browser, or the request could not be read"))
            return
        }
        PendingIntentHandler.setGetCredentialResponse(result, GetCredentialResponse(PublicKeyCredential(json)))
    }
}
