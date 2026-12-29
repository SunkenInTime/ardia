package com.ardia.android

import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.os.BatteryManager
import android.os.Bundle
import android.os.Debug
import android.os.Process
import android.os.SystemClock
import com.ardia.browser.Page
import com.ardia.mobile.SettingKey
import com.ardia.mobile.TabOrigin
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.UUID
import java.util.concurrent.Executors
import kotlin.concurrent.thread
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout

open class EngineComparison : Instrumentation() {
    protected var measuring = false
        private set

    override fun onCreate(arguments: Bundle?) {
        measuring = arguments?.getString("measure") == "true"
        start()
    }

    override fun onStart() {
        val result = runCatching {
            val token = UUID.randomUUID().toString()
            val html = workload().toByteArray()
            val workers = Executors.newFixedThreadPool(4)
            try {
                ServerSocket(0, 8, InetAddress.getByName("127.0.0.1")).use { http ->
                    thread(isDaemon = true) {
                        while (!http.isClosed) {
                            val client = runCatching { http.accept() }.getOrNull() ?: break
                            workers.execute { client.use { runCatching { serve(it, token, html) } } }
                        }
                    }
                    runBlocking { withTimeout(60000) { measure("http://127.0.0.1:${http.localPort}/$token") } }
                }
            } finally {
                workers.shutdownNow()
            }
        }
        finish(if (result.isSuccess) Activity.RESULT_OK else Activity.RESULT_CANCELED, Bundle().apply {
            putString("stream", result.getOrElse { it.stackTraceToString() })
        })
    }

    private fun serve(socket: Socket, token: String, html: ByteArray) {
        socket.soTimeout = 5000
        val input = socket.getInputStream().bufferedReader()
        val ok = input.readLine() == "GET /$token HTTP/1.1"
        while (!input.readLine().isNullOrEmpty()) Unit
        val status = if (ok) "200 OK" else "404 Not Found"
        val size = if (ok) html.size else 0
        socket.getOutputStream().apply {
            write(("HTTP/1.1 $status\r\nContent-Type: text/html\r\nCache-Control: no-store\r\n" +
                "Content-Length: $size\r\nConnection: close\r\n\r\n").toByteArray())
            if (ok) write(html)
        }
    }

    protected open fun checkEngine(page: Page) {
        check(page.view.value is android.webkit.WebView)
    }

    private suspend fun measure(url: String): String {
        val app = targetContext.applicationContext as ArdiaRustApp
        val battery = app.getSystemService(BatteryManager::class.java)
        fun charge() = battery.getLongProperty(BatteryManager.BATTERY_PROPERTY_CHARGE_COUNTER)
        val browser = (app.launch.first { it !is Launch.Opening } as Launch.Ready).browser
        withContext(Dispatchers.Main) {
            browser.store.setFlag(SettingKey.FINISHED_ONBOARDING, true)
            browser.store.setFlag(SettingKey.AUTO_OPEN_KEYBOARD, false)
        }
        val activity = startActivitySync(Intent(app, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        val frame = CompletableDeferred<Long>()
        withContext(Dispatchers.Main) {
            val decor = activity.window.decorView
            decor.viewTreeObserver.registerFrameCommitCallback { frame.complete(SystemClock.uptimeMillis()) }
            decor.invalidate()
        }
        val startup = frame.await() - Process.getStartUptimeMillis()
        val before = charge()
        val charging = battery.isCharging
        val start = SystemClock.elapsedRealtime()
        val page = withContext(Dispatchers.Main) {
            val id = requireNotNull(browser.openTab(url, TabOrigin.SEARCH, false))
            requireNotNull(browser.shownPage.value).also { check(it.id == id) }
        }
        val title = page.state.first { it.title.startsWith("measured-") }.title
        val duration = SystemClock.elapsedRealtime() - start
        val after = charge()
        val used = if (!charging && !battery.isCharging && after in 1 until before) before - after else null
        val (load, p95, frames, distance) = title.removePrefix("measured-").split("-").map(String::toInt)
        check(distance > 0 && frames > 0 && p95 > 0)
        val memory = Debug.getPss()
        withContext(Dispatchers.Main) {
            checkEngine(page)
            check(page.view.value?.isAttachedToWindow == true)
            browser.closeTab(page.id)
        }
        return "ARDIA_MEASURE package=${app.packageName} startupMs=$startup loadMs=$load frameP95Ms=$p95 " +
            "frames=$frames browserPssKiB=$memory elapsedMs=$duration deviceChargeUah=$used"
    }

    private fun workload() = buildString {
        append("<!doctype html><meta name=viewport content='width=device-width'><style>article{padding:20px;background:linear-gradient(30deg,#fff,#deb)}</style>")
        repeat(1200) { append("<article><strong>Article $it</strong><p>Ardia Android scrolling sample</p></article>") }
        append("""
            <script>
            onload = () => requestAnimationFrame(() => requestAnimationFrame(start => {
              const gaps = [];
              let last = start;
              function step(now) {
                gaps.push(now - last);
                last = now;
                scrollTo(0, Math.floor(now - start) * 2);
                if (now - start < 10000) return requestAnimationFrame(step);
                gaps.sort((a,b) => a-b);
                const p95 = gaps[Math.ceil(gaps.length * 0.95) - 1];
                document.title = ['measured',Math.round(start),Math.round(p95),gaps.length,Math.round(scrollY)].join('-');
              }
              requestAnimationFrame(step);
            }));
            </script>
        """.trimIndent())
    }
}
