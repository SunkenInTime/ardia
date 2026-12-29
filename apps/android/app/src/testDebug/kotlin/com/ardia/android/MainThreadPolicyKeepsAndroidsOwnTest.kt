package com.ardia.android

import android.app.Application
import android.os.StrictMode
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class MainThreadPolicyKeepsAndroidsOwnTest {
    private val original = StrictMode.getThreadPolicy()

    @After
    fun putBack() = StrictMode.setThreadPolicy(original)

    private fun rules(): Int = checkNotNull(Regex("mask=(-?\\d+)").find("${StrictMode.getThreadPolicy()}")).groupValues[1].toInt()

    @Test
    fun networkOnTheMainThreadStillStopsTheApp() {
        StrictMode.setThreadPolicy(StrictMode.ThreadPolicy.Builder().detectNetwork().penaltyDeathOnNetwork().build())
        val androidsOwn = rules()
        MainThreadPolicy().onCreate()
        assertNotEquals("Robolectric kept no rules", 0, androidsOwn)
        assertEquals("a rule of Android's own is gone", androidsOwn, rules() and androidsOwn)
        assertNotEquals("nothing was added", androidsOwn, rules())
    }
}
