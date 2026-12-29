package com.ardia.blocking

import java.util.concurrent.Executors
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.asCoroutineDispatcher

internal object BlockingWorker {
    const val STACK_BYTES = 32L shl 20

    val dispatcher: CoroutineDispatcher = Executors.newSingleThreadExecutor { task ->
        Thread(null, task, "blocking-worker", STACK_BYTES).also { it.isDaemon = true }
    }.asCoroutineDispatcher()
}
