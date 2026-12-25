package com.ardia.android.sync

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PairingChangesTest {
    private val app = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
    private val page = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
    private val changes = PairingChanges(app)
    private val gate = CompletableDeferred<Unit>()
    private val order = mutableListOf<String>()

    @Test
    fun aLaunchedChangeFinishesAfterItsPageCloses() = runBlocking {
        page.launch {
            changes.launch(released = { order += "released" }) {
                order += "began"
                gate.await()
                order += "finished"
            }
        }
        page.cancel()
        gate.complete(Unit)
        assertEquals(listOf("began", "finished", "released"), order)
    }

    @Test
    fun aHeldChangeFinishesAfterItsCallerIsCancelledAndOnlyThenDoesTheNextRun() = runBlocking {
        page.launch {
            changes.hold {
                gate.await()
                order += "connect"
            }
        }
        changes.launch(released = {}) { order += "stop" }
        page.cancel()
        assertEquals(emptyList<String>(), order)
        gate.complete(Unit)
        assertEquals(listOf("connect", "stop"), order)
    }

    @Test
    fun aCallerCancelledWhileWaitingNeverRunsAndLaterChangesDo() = runBlocking {
        changes.launch(released = {}) { gate.await() }
        page.launch { changes.hold { order += "cancelled" } }
        page.cancel()
        gate.complete(Unit)
        changes.launch(released = {}) { order += "later" }
        assertEquals(listOf("later"), order)
    }

    @Test
    fun aRenameAfterAStopFindsNothingToSave() = runBlocking {
        var stored: String? = "phone"
        var renamed: Boolean? = null
        changes.launch(released = {}) {
            gate.await()
            stored = null
        }
        changes.launch(released = { renamed = it }) {
            val found = stored != null
            if (found) stored = "renamed"
            found
        }
        assertNull(renamed)
        assertEquals("phone", stored)
        gate.complete(Unit)
        assertEquals(false, renamed)
        assertNull(stored)
    }
}
