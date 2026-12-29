package com.ardia.browser

import android.annotation.SuppressLint
import android.content.Context
import android.webkit.WebSettings
import androidx.core.content.pm.PackageInfoCompat
import androidx.webkit.WebSettingsCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature

object PagePasskeys {
    private const val PREFERENCES = "ardia-page-passkeys"
    private const val ENTITLED = "entitled"
    private const val PROVIDER = "provider"

    fun featureSupported(): Boolean = runCatching { WebViewFeature.isFeatureSupported(WebViewFeature.WEB_AUTHENTICATION) }.getOrDefault(false)

    @SuppressLint("RequiresFeature")
    fun allowForAnySite(settings: WebSettings, supported: Boolean): Boolean {
        if (!supported) return false
        return runCatching {
            WebSettingsCompat.setWebAuthenticationSupport(settings, WebSettingsCompat.WEB_AUTHENTICATION_SUPPORT_FOR_BROWSER)
            WebSettingsCompat.getWebAuthenticationSupport(settings) == WebSettingsCompat.WEB_AUTHENTICATION_SUPPORT_FOR_BROWSER
        }.getOrDefault(false)
    }

    private fun preferences(context: Context) = (context.applicationContext ?: context).getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE)

    fun webViewProvider(context: Context): String? = runCatching {
        WebViewCompat.getCurrentWebViewPackage(context.applicationContext ?: context)?.let { "${it.packageName}/${PackageInfoCompat.getLongVersionCode(it)}" }
    }.getOrNull()

    fun noteEntitled(context: Context, entitled: Boolean, provider: String? = webViewProvider(context)) {
        val stored = preferences(context)
        if (stored.contains(ENTITLED) && stored.getBoolean(ENTITLED, false) == entitled && stored.getString(PROVIDER, null) == provider) return
        stored.edit().putBoolean(ENTITLED, entitled).putString(PROVIDER, provider).apply()
    }

    fun entitled(context: Context, provider: String? = webViewProvider(context)): Boolean? {
        val stored = preferences(context)
        if (provider == null || !stored.contains(ENTITLED) || stored.getString(PROVIDER, null) != provider) return null
        return stored.getBoolean(ENTITLED, false)
    }
}
