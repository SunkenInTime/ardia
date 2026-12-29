package com.ardia.sync

import java.util.concurrent.Executor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SyncLoginsTest {
    private class RecordingSink(val calls: MutableList<String>) : LoginSink {
        @Volatile
        private var transitions = 0L

        @Volatile
        var onEnd: () -> Unit = {}

        override fun transition(): Long = transitions

        override fun endConnection(after: Long?): Long? {
            calls += "end"
            onEnd()
            transitions += 1
            return transitions
        }

        override fun session(connection: LoginConnection): Boolean {
            calls += "session ${connection.id}"
            return true
        }

        override fun mirror(connection: LoginConnection, owners: List<SyncedLoginOwner>?, truncated: Boolean, profiles: List<SyncedProfile>, current: Boolean, wrapper: PasswordKeyWrapper, countEvents: Boolean) {
            calls += "mirror"
        }

        override fun revoke(): Boolean {
            calls += "revoke"
            return true
        }
    }

    private class HeldExecutor : Executor {
        val waiting = ArrayList<Runnable>()

        override fun execute(command: Runnable) {
            synchronized(waiting) { waiting += command }
        }

        fun runAll() {
            while (true) {
                val next = synchronized(waiting) { waiting.removeFirstOrNull() } ?: return
                next.run()
            }
        }
    }

    private fun rig(sink: (MutableList<String>) -> RecordingSink = ::RecordingSink): Triple<FakeDevice, HeldExecutor, SyncController> {
        val device = FakeDevice()
        val held = HeldExecutor()
        val controller = SyncController(makeDevice = { device }, timers = ManualTimers(), executor = held, logins = sink(device.calls))
        held.runAll()
        device.calls.clear()
        return Triple(device, held, controller)
    }

    @Test
    fun stopSyncingEndsTheLoginSessionBeforeWaitingForTheSyncThread() = runBlocking {
        val (device, held, controller) = rig()
        val stopping = launch(Dispatchers.Default) { controller.stopSyncing() }
        val deadline = System.currentTimeMillis() + 5_000
        while (!device.calls.contains("end") && System.currentTimeMillis() < deadline) Thread.sleep(10)
        assertEquals(listOf("requestStop", "end"), device.calls.toList())
        assertFalse(stopping.isCompleted)
        held.runAll()
        stopping.join()
        assertTrue(device.calls.indexOf("end") < device.calls.indexOf("stop"))
    }

    @Test
    fun aStopWhoseCallerIsCancelledWhileItRevokesStillRunsToTheEnd() = runBlocking {
        val inEnd = java.util.concurrent.CountDownLatch(1)
        val release = java.util.concurrent.CountDownLatch(1)
        val (device, held, controller) = rig { calls ->
            RecordingSink(calls).apply {
                onEnd = {
                    inEnd.countDown()
                    release.await(5, java.util.concurrent.TimeUnit.SECONDS)
                }
            }
        }
        val stopping = launch(Dispatchers.Default) { controller.stopSyncing() }
        assertTrue(inEnd.await(5, java.util.concurrent.TimeUnit.SECONDS))
        stopping.cancel()
        release.countDown()
        val deadline = System.currentTimeMillis() + 5_000
        while (synchronized(held.waiting) { held.waiting.isEmpty() } && System.currentTimeMillis() < deadline) Thread.sleep(10)
        held.runAll()
        stopping.join()
        assertTrue(device.calls.toString(), device.calls.contains("stop"))
    }

    @Test
    fun connectingLeavesTheSessionToTheSyncThreadAndNamesItOnlyAfterTheEngineConnected() = runBlocking {
        val (device, held, controller) = rig()
        val connecting = launch { controller.connect("words", SyncFolderPick.Tree("content://tree")) }
        yield()
        assertEquals(emptyList<String>(), device.calls.toList())
        held.runAll()
        connecting.join()
        val connected = device.calls.indexOfFirst { it.startsWith("connect") }
        assertTrue(device.calls.toString(), connected >= 0)
        assertFalse(device.calls.toString(), device.calls.contains("end"))
        assertTrue(device.calls.toString(), device.calls.indexOf("session connection-1") > connected)
    }

    @Test
    fun changingTheFolderLeavesTheSessionToTheSyncThreadAndNamesItAfter() = runBlocking {
        val (device, held, controller) = rig()
        val changing = launch { controller.changeFolder(SyncFolderPick.Tree("content://other")) }
        yield()
        assertEquals(emptyList<String>(), device.calls.toList())
        held.runAll()
        changing.join()
        val changed = device.calls.indexOf("changeFolder")
        assertTrue(device.calls.toString(), changed >= 0)
        assertFalse(device.calls.toString(), device.calls.contains("end"))
        assertTrue(device.calls.toString(), device.calls.indexOf("session connection-1") > changed)
    }

    @Test
    fun acknowledgingAResetLeavesTheSessionToTheSyncThread() = runBlocking {
        val (device, held, controller) = rig()
        val acknowledging = launch { controller.acknowledgeReset() }
        yield()
        assertEquals(emptyList<String>(), device.calls.toList())
        held.runAll()
        acknowledging.join()
        assertTrue(device.calls.toString(), device.calls.contains("acknowledgeReset"))
        assertFalse(device.calls.toString(), device.calls.contains("end"))
    }

    @Test
    fun aSnapshotFromAnOlderCacheHasUnknownLogins() {
        val old = syncJson.decodeFromString(SyncSnapshot.serializer(), """{"profiles":[{"syncId":"p1","name":"Personal","isDefault":true}]}""")
        assertNull(old.logins)
        assertNull(old.profiles.single().loginsOwner)
        val roundTwo = syncJson.decodeFromString(SyncSnapshot.serializer(), """{"logins":[{"owner":"p1","complete":true,"present":[{"origin":"https://shop.example","username":"ada"}],"logins":[]}]}""")
        assertEquals(SyncedLoginOwner("p1", emptyList()), roundTwo.logins!!.single())
        val current = syncJson.decodeFromString(SyncSnapshot.serializer(), """{"profiles":[{"syncId":"p1","name":"Personal","isDefault":true,"loginsOwner":"p1"}],"logins":[{"owner":"p1","logins":[{"origin":"https://shop.example","username":"ada","sealed":"c2VhbGVk"}]}],"loginsTruncated":true}""")
        assertEquals(SyncedLoginOwner("p1", listOf(SyncedLogin("https://shop.example", "ada", "c2VhbGVk"))), current.logins!!.single())
        assertTrue(current.loginsTruncated)
    }

    @Test
    fun onlyACycleOfTheCurrentConnectionThatDeliveredAViewEndsTheWait() {
        val view = SyncSnapshot(profiles = listOf(SyncedProfile(syncId = "p1", name = "Personal", isDefault = true)))
        assertTrue(SyncService.viewIsCurrentAfter(cycleView = view, before = false, sameConnection = true))
        assertFalse(SyncService.viewIsCurrentAfter(cycleView = null, before = false, sameConnection = true))
        assertFalse(SyncService.viewIsCurrentAfter(cycleView = view, before = false, sameConnection = false))
        assertTrue(SyncService.viewIsCurrentAfter(cycleView = null, before = true, sameConnection = true))
    }
}
