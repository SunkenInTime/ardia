package com.ardia.sync

import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.TimeUnit

class CycleCount {
    private val lock = Object()
    private var count = 0L

    fun now(): Long = synchronized(lock) { count }

    fun ended() = synchronized(lock) {
        count += 1
        lock.notifyAll()
    }

    fun endsAfter(before: Long, timeoutMs: Long, stopped: () -> Boolean): Boolean = synchronized(lock) {
        val deadline = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(timeoutMs)
        while (count == before && !stopped()) {
            val left = TimeUnit.NANOSECONDS.toMillis(deadline - System.nanoTime())
            if (left <= 0) return@synchronized false
            lock.wait(left)
        }
        count != before
    }
}

fun SyncSnapshot.holdsLogin(prepared: PreparedLogin, origin: String, username: String): Boolean =
    logins?.firstOrNull { it.owner == prepared.owner }?.logins?.any { it.origin == origin && it.username == username && it.sealed == prepared.sealed } == true

object SyncLoginWork {
    const val CONFIRM_MS = 30_000L
    private val work = Executors.newSingleThreadExecutor { task -> Thread(task, "ardia-sync-logins").apply { isDaemon = true } }

    fun prepare(device: SyncDevice?, origin: String, username: String, password: CharArray, tab: () -> TabProfile?, done: (PreparedLogin?) -> Unit) {
        val task = Runnable {
            val prepared = try {
                val profile = runCatching(tab).getOrNull()
                if (device == null || profile == null) null else runCatching { device.prepareLogin(origin, username, password, profile) }.getOrNull()
            } finally {
                password.fill('\u0000')
            }
            done(prepared)
        }
        try {
            work.execute(task)
        } catch (shutDown: RejectedExecutionException) {
            password.fill('\u0000')
            done(null)
        }
    }

    fun confirm(cycles: CycleCount, before: Long, stopped: () -> Boolean, holds: () -> Boolean, done: (Boolean) -> Unit) {
        Thread({ done(cycles.endsAfter(before, CONFIRM_MS, stopped) && holds()) }, "ardia-sync-login-confirm").start()
    }
}
