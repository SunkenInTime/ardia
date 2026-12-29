package com.ardia.android

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import com.ardia.browser.Page
import com.ardia.mobile.SettingKey
import com.ardia.mobile.TabOrigin
import java.net.InetAddress
import java.net.ServerSocket
import kotlin.concurrent.thread
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.chromium.ardia.ArdiaTabManager

class ChromiumSmoke : EngineComparison() {
    override fun checkEngine(page: Page) {
        val manager = page.view.value as ArdiaTabManager
        check(!requireNotNull(manager.activeTab).webContents.isDestroyed)
    }

    override fun onStart() {
        if (measuring) return super.onStart()
        val result = runCatching {
            ServerSocket(0, 8, InetAddress.getByName("127.0.0.1")).use { http ->
                thread(isDaemon = true) {
                    while (!http.isClosed) {
                        val socket = runCatching { http.accept() }.getOrNull() ?: break
                        socket.use {
                            val reader = it.getInputStream().bufferedReader()
                            val request = reader.readLine().orEmpty()
                            var userAgent = ""
                            while (true) {
                                val header = reader.readLine() ?: break
                                if (header.isEmpty()) break
                                if (header.startsWith("User-Agent:", ignoreCase = true)) {
                                    userAgent = header.substringAfter(":").trim()
                                }
                            }
                            val name = request.substringAfter("GET /").substringBefore(" ")
                            val body = if (name == "ua") "<title>$userAgent</title>" else "<title>$name</title><p>Ardia</p>"
                            it.getOutputStream().write(("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n" +
                                "Content-Length: ${body.length}\r\nConnection: close\r\n\r\n$body").toByteArray())
                        }
                    }
                }
                runBlocking { withTimeout(60000) { exercise("http://127.0.0.1:${http.localPort}") } }
            }
        }
        finish(if (result.isSuccess) Activity.RESULT_OK else Activity.RESULT_CANCELED, Bundle().apply {
            putString("stream", result.exceptionOrNull()?.stackTraceToString() ?: "ARDIA_CHROMIUM_TAB_PASS")
        })
    }

    private suspend fun exercise(base: String) {
        val app = targetContext.applicationContext as ArdiaRustApp
        val browser = (app.launch.first { it !is Launch.Opening } as Launch.Ready).browser
        withContext(Dispatchers.Main) {
            browser.store.setFlag(SettingKey.FINISHED_ONBOARDING, true)
            browser.store.setFlag(SettingKey.AUTO_OPEN_KEYBOARD, false)
        }
        startActivitySync(Intent(app, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        waitForIdleSync()
        withContext(Dispatchers.Main) {
            fun open(name: String, isPrivate: Boolean = false): Page {
                val id = requireNotNull(browser.openTab("$base/$name", TabOrigin.SEARCH, isPrivate))
                return requireNotNull(browser.shownPage.value).also { check(it.id == id) }
            }
            val major = BuildConfig.CHROMIUM_VERSION.substringBefore('.')
            val page = open("ua")
            val ua = page.state.first { it.title.contains("Chrome/") && !it.isLoading }.title
            check(ua.contains("Chrome/$major.")) { "Expected Chrome/$major in UA, got: $ua" }
            check(!ua.contains("Chrome/999")) { "Unexpected Content Shell UA: $ua" }
            page.load("$base/first")
            page.state.first { it.title == "first" && !it.isLoading }
            val surface = page.view.value as ArdiaTabManager
            val contents = requireNotNull(surface.activeTab).webContents
            check(surface.isAttachedToWindow)
            page.zoomIn()
            check(page.state.value.pageZoom > 1.0)
            page.zoomOut()
            check(page.state.value.pageZoom == 1.0)
            page.load("$base/second")
            page.state.first { it.title == "second" && it.canGoBack && !it.isLoading }
            val other = open("other")
            other.state.first { it.title == "other" && !it.isLoading }
            check(requireNotNull(surface.activeTab).webContents !== contents)
            val privatePage = open("incognito", isPrivate = true)
            privatePage.state.first { it.title == "incognito" && !it.isLoading }
            check(requireNotNull(surface.activeTab).isPrivate)
            browser.closeTab(privatePage.id)
            browser.showTab(page.id)
            check(requireNotNull(surface.activeTab).webContents === contents)
            check(page.goBack())
            page.state.first { it.title == "first" && it.canGoForward && !it.isLoading }
            browser.closeTab(other.id)
            check(page.goForward())
            page.state.first { it.title == "second" && !it.isLoading }
            val loads = page.state.value.loadCompletions
            page.reload()
            page.state.first { it.loadCompletions > loads }
            page.stop()
            browser.closeTab(page.id)
            check(browser.pageOf(page.id) == null)
        }
    }
}
