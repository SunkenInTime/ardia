package com.ardia.logins

import android.app.Activity
import android.os.CancellationSignal
import android.view.View
import android.widget.FrameLayout
import androidx.webkit.JavaScriptExecutionException
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebViewOutcomeReceiver
import javax.crypto.Cipher
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PageLoginsUsernameOnlyTest {
    private val token = "0123456789abcdef0123456789abcdef"
    private val field = "fedcba9876543210fedcba9876543210"
    private val origin = "https://shop.example"

    private class RecordingReply : JavaScriptReplyProxy() {
        val messages = ArrayList<String>()

        override fun postMessage(message: String) {
            messages.add(message)
        }

        override fun postMessage(message: ByteArray) {}

        override fun executeJavaScript(javaScript: String, receiver: WebViewOutcomeReceiver<String, JavaScriptExecutionException>?) {}
    }

    private class RecordingAuthenticator : LoginAuthenticator {
        var calls = 0

        override fun authenticate(activity: Activity, site: String, cipher: Cipher, cancellation: CancellationSignal, succeeded: (Cipher?) -> Unit, failed: (cancelled: Boolean) -> Unit) {
            calls += 1
        }
    }

    private class RecordingChooser : LoginChooser {
        var shown: List<LoginEntry>? = null
        var pick: ((LoginEntry) -> Unit)? = null
        var dismiss: (() -> Unit)? = null

        override fun show(activity: Activity, site: String, entries: List<LoginEntry>, onPick: (LoginEntry) -> Unit, onDismiss: () -> Unit): () -> Unit {
            shown = entries
            pick = onPick
            dismiss = onDismiss
            return { onDismiss() }
        }
    }

    @After
    fun cleanUp() {
        Rig.removeAll()
        PageLogins.foreground = true
    }

    private fun shownView(activity: Activity): View {
        val root = FrameLayout(activity)
        val view = View(activity)
        root.addView(view)
        activity.setContentView(root)
        return view
    }

    @Test
    fun singleUsernameOnlyOfferFillsWithoutBiometricPrompt() {
        val rig = Rig()
        rig.view(owner("p1", rig.replica.login(origin, "ada@shop.example", "hunter2")), session = rig.connect())
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val view = shownView(activity)
        val auth = RecordingAuthenticator()
        val chooser = RecordingChooser()
        val reply = RecordingReply()
        val logins = PageLogins(activity, false, { "$origin/login" }, { rig.store }, authenticator = auth, chooser = chooser)
        logins.shown = true

        assertTrue(logins.heard("loginField:{\"t\":\"$token\",\"f\":\"$field\",\"p\":false,\"u\":true}", origin, true, reply, view))
        val offer = logins.offer.value
        assertNotNull(offer)
        assertTrue(offer!!.usernameOnly)
        assertEquals(1, offer.count)

        logins.fill(activity, view)
        assertEquals(0, auth.calls)
        assertNull(chooser.shown)
        assertEquals(1, reply.messages.size)
        assertTrue(reply.messages[0].startsWith(LoginFields.FILL_USERNAME))
        val payload = JSONObject(reply.messages[0].removePrefix(LoginFields.FILL_USERNAME))
        assertEquals(token, payload.getString("t"))
        assertEquals(field, payload.getString("f"))
        assertEquals("ada@shop.example", payload.getString("u"))
        assertFalse(payload.has("p"))
        assertNull(logins.offer.value)
    }

    @Test
    fun multipleUsernameOnlyEntriesUseChooserWithoutBiometricAndSkipEmptyUsernames() {
        val rig = Rig()
        rig.view(
            owner(
                "p1",
                rig.replica.login(origin, "", "no-user-secret"),
                rig.replica.login(origin, "ada@shop.example", "hunter2"),
                rig.replica.login(origin, "bob@shop.example", "hunter3"),
            ),
            session = rig.connect(),
        )
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val view = shownView(activity)
        val auth = RecordingAuthenticator()
        val chooser = RecordingChooser()
        val reply = RecordingReply()
        val logins = PageLogins(activity, false, { "$origin/login" }, { rig.store }, authenticator = auth, chooser = chooser)
        logins.shown = true

        assertTrue(logins.heard("loginField:{\"t\":\"$token\",\"f\":\"$field\",\"p\":false,\"u\":true}", origin, true, reply, view))
        assertEquals(2, logins.offer.value?.count)

        logins.fill(activity, view)
        assertEquals(0, auth.calls)
        assertEquals(listOf("ada@shop.example", "bob@shop.example"), chooser.shown?.map { it.username })
        chooser.pick!!(chooser.shown!![1])
        assertEquals(1, reply.messages.size)
        val payload = JSONObject(reply.messages[0].removePrefix(LoginFields.FILL_USERNAME))
        assertEquals("bob@shop.example", payload.getString("u"))
    }

    @Test
    fun emptyUsernameOnlyLoginsAreNotOfferedOnTwoStepStepOne() {
        val rig = Rig()
        rig.view(owner("p1", rig.replica.login(origin, "", "no-user-secret")), session = rig.connect())
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val view = shownView(activity)
        val reply = RecordingReply()
        val logins = PageLogins(activity, false, { "$origin/login" }, { rig.store }, authenticator = RecordingAuthenticator(), chooser = RecordingChooser())
        logins.shown = true

        assertTrue(logins.heard("loginField:{\"t\":\"$token\",\"f\":\"$field\",\"p\":false,\"u\":true}", origin, true, reply, view))
        assertNull(logins.offer.value)
    }
}
