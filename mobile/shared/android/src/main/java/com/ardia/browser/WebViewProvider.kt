package com.ardia.browser

import android.content.Context
import android.content.pm.PackageInfo
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewOutcomeReceiver
import androidx.webkit.WebViewStartUpConfig
import androidx.webkit.WebViewStartUpResult
import androidx.webkit.WebViewStartupException
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.asExecutor

internal fun webViewProviderDetails(provider: PackageInfo?): String {
    val version = provider?.versionName?.takeIf { it.isNotBlank() } ?: "Version unavailable"
    return listOfNotNull(version, provider?.packageName?.takeIf { it.isNotBlank() }).joinToString("\n")
}

@androidx.annotation.OptIn(WebViewCompat.ExperimentalAsyncStartUp::class)
class WebViewWarmUp {
    private val requested = AtomicBoolean()

    fun request(appContext: Context) {
        if (!requested.compareAndSet(false, true)) return
        runCatching {
            val config = WebViewStartUpConfig.Builder(Dispatchers.IO.asExecutor()).build()
            val receiver = object : WebViewOutcomeReceiver<WebViewStartUpResult, WebViewStartupException> {
                override fun onResult(result: WebViewStartUpResult) = Unit

                override fun onError(error: WebViewStartupException) {
                    requested.set(false)
                }
            }
            WebViewCompat.startUpWebView(appContext, config, receiver)
        }.onFailure { requested.set(false) }
    }
}
