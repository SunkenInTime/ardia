package com.ardia.android.sync

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

internal class PairingChanges(private val scope: CoroutineScope) {
    private val turns = Mutex()

    suspend fun <T> hold(change: suspend () -> T): T = turns.withLock {
        withContext(NonCancellable) { change() }
    }

    fun <T> launch(released: suspend (T?) -> Unit, change: suspend () -> T) {
        scope.launch {
            var made: T? = null
            try {
                made = turns.withLock { change() }
            } finally {
                released(made)
            }
        }
    }
}
