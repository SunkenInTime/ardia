package com.ardia.android.chatgpt

import com.ardia.chatgpt.ChatGPTFailure
import com.ardia.chatgpt.LoopbackRequest
import java.net.InetAddress
import java.net.Socket
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ChatGPTLoopbackTest {
    private val server = ChatGPTLoopback.start().apply { expect("state", null) }

    @After
    fun stop() = server.stop()

    private fun browserReturns(): String = Socket(InetAddress.getByName("127.0.0.1"), server.port).use { browser ->
        browser.soTimeout = 10_000
        browser.getOutputStream().write("GET /auth/callback?state=state&code=code&client_id=client HTTP/1.1\r\nHost: 127.0.0.1:${server.port}\r\n\r\n".toByteArray())
        browser.getInputStream().bufferedReader().readLine()
    }

    private fun endedWith(failure: ChatGPTFailure) = runBlocking { runCatching { server.answerOr(failure) } }

    @Test
    fun anAnswerAfterSignInGaveUpIsRefused() {
        assertEquals(ChatGPTFailure.SignInIncomplete, endedWith(ChatGPTFailure.SignInIncomplete).exceptionOrNull())
        assertEquals("HTTP/1.1 404 Not Found", browserReturns())
        assertEquals(ChatGPTFailure.SignInIncomplete, endedWith(ChatGPTFailure.Cancelled).exceptionOrNull())
    }

    @Test
    fun aCancelledSignInTakesNoAnswer() {
        server.stop()
        assertFalse(server.outcome.complete(LoopbackRequest.Outcome.Code("code", "client")))
    }

    @Test
    fun anAnswerThatCameFirstIsKept() {
        assertEquals("HTTP/1.1 302 Found", browserReturns())
        assertTrue(server.outcome.isCompleted)
        assertEquals(LoopbackRequest.Outcome.Code("code", "client"), endedWith(ChatGPTFailure.Cancelled).getOrThrow())
    }
}
