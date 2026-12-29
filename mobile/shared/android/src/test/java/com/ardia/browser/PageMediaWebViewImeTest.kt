package com.ardia.browser

import android.app.Activity
import android.os.Handler
import android.os.Looper
import android.view.inputmethod.EditorInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PageMediaWebViewImeTest {
    @Test
    fun onCreateInputConnectionSetsNoPersonalizedLearningOnlyWhenEnabled() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val webView = PageMediaWebView(activity)

        val normalAttrs = EditorInfo().apply { imeOptions = EditorInfo.IME_ACTION_GO }
        webView.onCreateInputConnection(normalAttrs)
        assertEquals(0, normalAttrs.imeOptions and EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING)
        assertEquals(EditorInfo.IME_ACTION_GO, normalAttrs.imeOptions)

        webView.noPersonalizedLearning = true
        val privateAttrs = EditorInfo().apply { imeOptions = EditorInfo.IME_ACTION_GO }
        webView.onCreateInputConnection(privateAttrs)
        assertTrue((privateAttrs.imeOptions and EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING) != 0)
        assertEquals(EditorInfo.IME_ACTION_GO, privateAttrs.imeOptions and EditorInfo.IME_MASK_ACTION)
    }

    @Test
    fun spareWebViewSetsNoPersonalizedLearningBasedOnPrivacy() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val spare = SpareWebView(Handler(Looper.getMainLooper())) { activity }

        spare.prepare()
        val normal = spare.acquire(isPrivate = false) as PageMediaWebView
        assertFalse(normal.noPersonalizedLearning)

        val privateWeb = spare.acquire(isPrivate = true) as PageMediaWebView
        assertTrue(privateWeb.noPersonalizedLearning)

        normal.destroy()
        privateWeb.destroy()
    }
}
