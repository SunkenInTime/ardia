package com.ardia.browser

import android.annotation.SuppressLint
import android.content.Context
import android.webkit.CookieManager
import android.webkit.GeolocationPermissions
import android.webkit.WebStorage
import android.webkit.WebViewDatabase
import androidx.webkit.WebStorageCompat
import androidx.webkit.WebViewFeature
import kotlin.coroutines.resume
import kotlinx.coroutines.suspendCancellableCoroutine

internal object SiteStorage {
    val confirmsDeletion: Boolean
        get() = WebViewFeature.isFeatureSupported(WebViewFeature.DELETE_BROWSING_DATA)

    suspend fun forget(context: Context, withCache: Boolean, stillWanted: () -> Boolean): Boolean {
        suspendCancellableCoroutine { continuation ->
            CookieManager.getInstance().removeAllCookies { continuation.resume(Unit) }
        }
        CookieManager.getInstance().flush()
        if (!stillWanted()) return false
        delete(withCache)
        if (!stillWanted()) return false
        GeolocationPermissions.getInstance().clearAll()
        @Suppress("DEPRECATION")
        WebViewDatabase.getInstance(context).clearHttpAuthUsernamePassword()
        return true
    }

    @SuppressLint("RequiresFeature")
    private suspend fun delete(withCache: Boolean) {
        val storage = WebStorage.getInstance()
        if (!withCache || !confirmsDeletion) {
            storage.deleteAllData()
            return
        }
        suspendCancellableCoroutine { continuation ->
            WebStorageCompat.deleteBrowsingData(storage) { continuation.resume(Unit) }
        }
    }
}
