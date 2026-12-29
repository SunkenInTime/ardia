package com.ardia.sync

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import com.ardia.browser.BuildConfig
import com.ardia.phone.PendingCounts
import com.ardia.phone.UsageConsent
import com.ardia.sync.core.SyncStorageUnavailable
import com.google.android.gms.auth.api.identity.AuthorizationRequest
import com.google.android.gms.auth.api.identity.AuthorizationResult
import com.google.android.gms.auth.api.identity.ClearTokenRequest
import com.google.android.gms.auth.api.identity.Identity
import com.google.android.gms.common.api.ApiException
import com.google.android.gms.common.api.CommonStatusCodes
import com.google.android.gms.common.api.Scope
import com.google.android.gms.tasks.Task
import com.google.android.gms.tasks.Tasks
import java.util.concurrent.ExecutionException
import java.util.concurrent.TimeUnit

internal class GoogleDriveAuthorization private constructor(private val context: Context) {
    private class Credential(val token: String, val expiresAt: Long)

    private val credentials = mutableMapOf<String, Credential>()
    private val reconnect = hashSetOf<String>()
    private val previous401 = hashSetOf<String>()
    private var generation = 0L

    fun begin(activity: Activity): Task<AuthorizationResult> =
        Identity.getAuthorizationClient(activity).authorize(request(selectAccount = true))

    fun finish(activity: Activity, data: Intent): AuthorizationResult =
        Identity.getAuthorizationClient(activity).getAuthorizationResultFromIntent(data)

    fun verify(result: AuthorizationResult, expectedAccount: String?): String {
        val issuedAt = synchronized(this) { generation }
        val credential = credential(result)
        val actual = GoogleDriveClient({ credential.token }).accountId()
        if (expectedAccount != null && actual != expectedAccount) throw DriveAccessRequired()
        synchronized(this) {
            if (generation != issuedAt) throw DriveAccessRequired()
            credentials[actual] = credential
            reconnect.remove(actual)
            previous401.remove(actual)
            generation++
        }
        return actual
    }

    fun storage(account: String): GoogleDriveSyncStorage = GoogleDriveSyncStorage(
        GoogleDriveClient(
            { token(account) },
            { status, token -> refused(account, status, token) },
            cachedToken = { cachedToken(account) },
        ),
    )

    @Synchronized
    fun hasAccess(account: String): Boolean = configured && account !in reconnect

    @Synchronized
    fun disconnect(account: String) {
        generation++
        credentials.remove(account)?.let { clear(it) }
        reconnect.remove(account)
        previous401.remove(account)
    }

    @Synchronized
    private fun cachedToken(account: String): String? =
        credentials[account]?.takeIf { it.expiresAt > SystemClock.elapsedRealtime() }?.token

    private fun token(account: String): String {
        val issuedAt = synchronized(this) {
            if (!hasAccess(account)) throw DriveAccessRequired()
            cachedToken(account)?.let { return it }
            generation
        }
        val result = try {
            Tasks.await(Identity.getAuthorizationClient(context).authorize(request(selectAccount = false)), 8, TimeUnit.SECONDS)
        } catch (error: ExecutionException) {
            val status = (error.cause as? ApiException)?.statusCode
            if (status == CommonStatusCodes.SIGN_IN_REQUIRED) {
                synchronized(this) {
                    if (generation == issuedAt) refused(account, 403)
                }
                throw DriveAccessRequired()
            }
            throw unavailable()
        } catch (error: java.util.concurrent.TimeoutException) {
            throw unavailable()
        } catch (error: InterruptedException) {
            Thread.currentThread().interrupt()
            throw unavailable()
        }
        val next = try {
            credential(result)
        } catch (error: DriveAccessRequired) {
            synchronized(this) {
                if (generation == issuedAt) refused(account, 403)
            }
            throw error
        }
        val actual = try {
            GoogleDriveClient({ next.token }).accountId()
        } catch (problem: DriveAccessRequired) {
            synchronized(this) {
                if (generation == issuedAt) refused(account, 403)
            }
            throw problem
        }
        synchronized(this) {
            if (generation != issuedAt || !hasAccess(account)) throw DriveAccessRequired()
            if (actual != account) {
                refused(account, 403)
                throw DriveAccessRequired()
            }
            credentials[account] = next
            return next.token
        }
    }

    @Synchronized
    private fun refused(account: String, status: Int, bearer: String? = null) {
        if (bearer != null && credentials[account]?.token != bearer) return
        generation++
        credentials.remove(account)?.let { clear(it) }
        if (status == 401 && previous401.add(account)) return
        if (reconnect.add(account)) {
            UsageConsent.window(context)?.let { window ->
                PendingCounts.add(context, PendingCounts.SYNC_DRIVE_ACCESS_LOST, window = window)
            }
        }
    }

    private fun clear(credential: Credential) {
        Identity.getAuthorizationClient(context)
            .clearToken(ClearTokenRequest.builder().setToken(credential.token).build())
    }

    private fun credential(result: AuthorizationResult): Credential {
        val token = result.accessToken
        if (result.hasResolution() || SCOPE !in result.grantedScopes || token.isNullOrEmpty()) throw DriveAccessRequired()
        return Credential(token, SystemClock.elapsedRealtime() + TimeUnit.MINUTES.toMillis(45))
    }

    private fun request(selectAccount: Boolean): AuthorizationRequest = AuthorizationRequest.builder()
        .setRequestedScopes(listOf(Scope(SCOPE)))
        .setOptOutIncludingGrantedScopes(true)
        .setPrompt(if (selectAccount) AuthorizationRequest.Prompt.SELECT_ACCOUNT else AuthorizationRequest.Prompt.NOT_SET)
        .build()

    private fun unavailable() = SyncStorageUnavailable("Google Drive authorization is unavailable.")

    companion object {
        private const val SCOPE = "https://www.googleapis.com/auth/drive.appdata"
        val configured: Boolean get() = BuildConfig.ARDIA_LAB && BuildConfig.ARDIA_GOOGLE_DRIVE_ANDROID_CLIENT_ID.isNotEmpty()

        private var instance: GoogleDriveAuthorization? = null

        @Synchronized
        fun forApp(context: Context): GoogleDriveAuthorization =
            instance ?: GoogleDriveAuthorization(context.applicationContext ?: context).also { instance = it }
    }
}
