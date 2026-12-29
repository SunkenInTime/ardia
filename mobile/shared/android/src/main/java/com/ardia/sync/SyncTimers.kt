package com.ardia.sync

import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit

fun interface SyncCancellable {
    fun cancel()
}

interface SyncTimers {
    fun now(): Long

    fun after(delayMs: Long, action: () -> Unit): SyncCancellable
}

class SystemSyncTimers : SyncTimers {
    private val scheduler = ScheduledThreadPoolExecutor(1) { work -> Thread(work, "ardia-sync-timers").apply { isDaemon = true } }.apply {
        removeOnCancelPolicy = true
    }

    override fun now(): Long = System.currentTimeMillis()

    override fun after(delayMs: Long, action: () -> Unit): SyncCancellable {
        val scheduled = scheduler.schedule({ runCatching(action) }, delayMs, TimeUnit.MILLISECONDS)
        return SyncCancellable { scheduled.cancel(false) }
    }

    fun shutdown() {
        scheduler.shutdownNow()
    }
}
