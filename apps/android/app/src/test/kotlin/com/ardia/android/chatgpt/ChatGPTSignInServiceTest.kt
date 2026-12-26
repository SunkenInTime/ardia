package com.ardia.android.chatgpt

import android.app.Application
import android.content.ComponentName
import android.content.pm.ServiceInfo
import android.os.Looper
import java.io.File
import java.time.Duration
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ServiceController
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class ChatGPTSignInServiceTest {
    private val app = RuntimeEnvironment.getApplication()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var browserOpened = false
    private var service: ServiceController<ChatGPTSignInService>? = null

    private fun settle(millis: Long = 10) = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(millis))

    private fun startsAsked() {
        val asked = checkNotNull(shadowOf(app).nextStartedService) { "the service was never asked for" }
        assertEquals(ChatGPTSignInService::class.java.name, asked.component?.className)
        service = Robolectric.buildService(ChatGPTSignInService::class.java, asked).create().startCommand(0, 1)
        settle()
    }

    private fun <T> signIn(wait: suspend (Deferred<Unit>) -> T): Deferred<T> = scope.async {
        ChatGPTSignInService.keepingAwake(app) { tooLong ->
            browserOpened = true
            wait(tooLong)
        }
    }.also { settle() }

    private fun asksToStop() = shadowOf(app).nextStoppedService?.component?.className == ChatGPTSignInService::class.java.name

    @Test
    fun ardiaIsInTheForegroundBeforeTheBrowserOpensAndUntilSignInEnds() {
        val answer = CompletableDeferred<String>()
        val signedIn = signIn { answer.await() }
        assertFalse("the browser waits for the service", browserOpened)
        startsAsked()
        assertTrue(browserOpened)
        val shadow = shadowOf(service!!.get())
        assertNotNull(shadow.lastForegroundNotification)
        assertEquals(ServiceInfo.FOREGROUND_SERVICE_TYPE_SHORT_SERVICE, service!!.get().foregroundServiceType)
        assertNull("still waiting", shadowOf(app).nextStoppedService)
        answer.complete("code")
        settle()
        assertEquals("code", signedIn.getCompleted())
        assertTrue(asksToStop())
    }

    @Test
    fun aSignInThatFailsOrIsCancelledStopsTheService() {
        val failed = signIn { error("refused") }
        startsAsked()
        assertNotNull(failed.getCompletionExceptionOrNull())
        assertTrue(asksToStop())
        val cancelled = signIn { awaitCancellation() }
        startsAsked()
        cancelled.cancel()
        settle()
        assertTrue(asksToStop())
    }

    @Test
    fun whenAndroidsTimeIsUpTheServiceStopsAndSignInHears() {
        val signedIn = signIn { it.await(); "gave up" }
        startsAsked()
        service!!.get().onTimeout(1)
        settle()
        assertTrue(shadowOf(service!!.get()).isStoppedBySelf)
        assertEquals("gave up", signedIn.getCompleted())
    }

    @Test
    fun aServiceThatNeverStartsDoesNotKeepSignInFromOpening() {
        val signedIn = signIn { "code" }
        assertFalse(browserOpened)
        settle(2_100)
        assertTrue(browserOpened)
        assertEquals("code", signedIn.getCompleted())
    }

    @Test
    fun theBrowserIsOnlyOpenedInsideItAndTheTimeLimitEndsTheWait() {
        val account = File("src/main/kotlin/com/ardia/android/chatgpt/ChatGPTAccount.kt").readText()
        assertTrue("return ChatGPTSignInService.keepingAwake(activity.applicationContext) { tooLong -> authorize(activity, endpoints, tooLong) }" in account)
        assertEquals(1, Regex("""(?<!fun )authorize\(activity, endpoints, tooLong\)""").findAll(account).count())
        assertEquals(1, Regex("""(?<!fun )openBrowser\(""").findAll(account).count())
        assertTrue("tooLong.onAwait { server.answerOr(ChatGPTFailure.SignInIncomplete) }" in account)
        assertTrue("raced ?: server.answerOr(ChatGPTFailure.Cancelled)" in account)
        val info = app.packageManager.getServiceInfo(ComponentName(app, ChatGPTSignInService::class.java), 0)
        assertEquals(ServiceInfo.FOREGROUND_SERVICE_TYPE_SHORT_SERVICE, info.foregroundServiceType)
        assertFalse(info.exported)
    }
}
