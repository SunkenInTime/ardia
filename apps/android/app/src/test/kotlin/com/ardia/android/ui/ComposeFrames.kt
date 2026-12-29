package com.ardia.android.ui

import android.os.SystemClock
import android.view.Choreographer
import androidx.compose.ui.platform.AndroidUiDispatcher
import kotlin.coroutines.ContinuationInterceptor
import org.junit.rules.ExternalResource

class ComposeFrames : ExternalResource() {
    override fun before() {
        val dispatcher = checkNotNull(AndroidUiDispatcher.Main[ContinuationInterceptor])
        val frame = AndroidUiDispatcher::class.java.getDeclaredField("dispatchCallback").apply { isAccessible = true }
        (frame.get(dispatcher) as Choreographer.FrameCallback).doFrame(SystemClock.uptimeMillis() * 1_000_000)
    }
}
