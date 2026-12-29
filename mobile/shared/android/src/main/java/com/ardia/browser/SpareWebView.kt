package com.ardia.browser

import android.content.Context
import android.content.MutableContextWrapper
import android.content.res.Configuration
import android.os.Handler
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebView
import android.webkit.WebViewClient
import java.util.WeakHashMap

internal class SpareWebView(private val handler: Handler, private val baseContext: () -> Context) {
    private val wrappers = WeakHashMap<MutableContextWrapper, Unit>()
    private var held: WebView? = null
    private val expire = Runnable { discard() }

    private fun create(): WebView {
        val wrapper = MutableContextWrapper(baseContext())
        wrappers[wrapper] = Unit
        return PageMediaWebView(wrapper)
    }

    fun prepare() {
        if (held != null) {
            handler.removeCallbacks(expire)
            handler.postDelayed(expire, EXPIRE_MS)
            return
        }
        held = create().apply {
            webViewClient = object : WebViewClient() {
                override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                    if (held === view) discard()
                    return true
                }
            }
        }
        handler.postDelayed(expire, EXPIRE_MS)
    }

    fun acquire(isPrivate: Boolean): WebView = ((if (isPrivate) null else take()) ?: create()).also {
        (it as? PageMediaWebView)?.noPersonalizedLearning = isPrivate
    }

    private fun take(): WebView? {
        handler.removeCallbacks(expire)
        return held.also { held = null }
    }

    fun discard() {
        take()?.destroy()
    }

    fun rebind(context: Context) {
        for (wrapper in wrappers.keys) if (wrapper.baseContext !== context) wrapper.baseContext = context
    }

    fun dispatchConfigurationChanged(configuration: Configuration) {
        held?.dispatchConfigurationChanged(configuration)
    }

    private companion object {
        const val EXPIRE_MS = 8_000L
    }
}
