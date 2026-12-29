package com.ardia.browser

import android.content.Context
import android.webkit.ValueCallback
import android.webkit.WebView
import androidx.webkit.ScriptHandler
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class WebViewPagePinchZoomTest {
    @Implements(WebViewFeature::class)
    class ShadowNoDocumentStartFeature {
        companion object {
            @JvmStatic
            @Implementation
            fun isFeatureSupported(feature: String): Boolean = false
        }
    }

    @Implements(WebViewFeature::class)
    class ShadowDocumentStartOnlyFeature {
        companion object {
            @JvmStatic
            @Implementation
            fun isFeatureSupported(feature: String): Boolean = feature == WebViewFeature.DOCUMENT_START_SCRIPT
        }
    }

    @Implements(WebViewCompat::class)
    class ShadowDocumentStartCompat {
        companion object {
            val registered = mutableListOf<Pair<String, Set<String>>>()

            @JvmStatic
            @Implementation
            fun addDocumentStartJavaScript(webView: WebView, script: String, allowedOriginRules: Set<String>): ScriptHandler {
                registered += script to allowedOriginRules
                return ScriptHandler {}
            }
        }
    }

    private class ScriptRecordingWebView(context: Context) : WebView(context) {
        val evaluated = mutableListOf<String>()

        override fun evaluateJavascript(script: String, resultCallback: ValueCallback<String>?) {
            evaluated += script
            resultCallback?.onReceiveValue("null")
        }
    }

    @Test
    @Config(shadows = [ShadowDocumentStartOnlyFeature::class, ShadowDocumentStartCompat::class])
    fun registersAllowPinchZoomAtDocumentStartAndEnablesZoomControls() {
        ShadowDocumentStartCompat.registered.clear()
        val context: Context = RuntimeEnvironment.getApplication()
        val engine = DevelopmentWebViewEngine(context)
        engine.show("tab-zoom")
        val page = WebViewPage("tab-zoom", false, engine, PageSetup.fresh("https://example.com/", VisitKind.Typed), null)
        val web = ScriptRecordingWebView(context)
        page.webViewFactory = { web }
        try {
            page.makeLive()
            assertTrue(web.settings.builtInZoomControls)
            assertFalse(web.settings.displayZoomControls)
            assertTrue(ShadowDocumentStartCompat.registered.any { (script, origins) ->
                script == PageScripts.allowPinchZoom && origins == setOf("*")
            })
        } finally {
            page.release()
        }
    }

    @Test
    @Config(shadows = [ShadowNoDocumentStartFeature::class])
    fun evaluatesAllowPinchZoomOnPageStartedWhenDocumentStartScriptsAreUnavailable() {
        val context: Context = RuntimeEnvironment.getApplication()
        val engine = DevelopmentWebViewEngine(context)
        engine.show("tab-zoom-fallback")
        val page = WebViewPage("tab-zoom-fallback", false, engine, PageSetup.fresh("https://example.com/", VisitKind.Typed), null)
        val web = ScriptRecordingWebView(context)
        page.webViewFactory = { web }
        try {
            page.makeLive()
            page.pageStarted(web, "https://example.com/")
            assertTrue(web.evaluated.contains(PageScripts.allowPinchZoom))
        } finally {
            page.release()
        }
    }
}
