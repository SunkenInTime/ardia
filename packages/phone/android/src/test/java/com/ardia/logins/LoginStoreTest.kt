package com.ardia.logins

import com.ardia.sync.LoginConnection
import com.ardia.sync.SyncedLogin
import java.io.File
import java.nio.file.Files
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LoginStoreTest {
    @After
    fun removeDirectories() = Rig.removeAll()

    private fun ready(rig: Rig = Rig()): Rig {
        assertFalse(rig.store.session(connection("s1")))
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse"), rig.replica.login("https://bank.example:8443", "luke", "hunter2")))
        assertEquals(2, rig.store.count)
        return rig
    }

    private fun waitersSeen(rig: Rig): Boolean {
        val until = System.currentTimeMillis() + 5_000
        while (!rig.store.lockWaiters && System.currentTimeMillis() < until) Thread.sleep(5)
        return rig.store.lockWaiters
    }

    private fun holdsNothing(rig: Rig) {
        assertEquals(0, rig.store.count)
        assertEquals(emptyList<String>(), rig.onDisk())
        assertEquals(emptyList<String>(), rig.keys.activations())
    }

    @Test
    fun theRuleTableDecidesEveryInput() {
        val base = LoginInputs(confirmed = true, connected = true, stored = StoredBinding.BOUND_HERE, leftovers = false, switchOn = true, capable = Readiness.READY, lock = Readiness.READY, key = Readiness.READY, view = ViewState.CHANGED)
        val rows = listOf(
            base.copy(confirmed = false, connected = false) to Decision.HOLD,
            base.copy(confirmed = false, connected = false, switchOn = false, lock = Readiness.NOT_READY) to Decision.HOLD,
            base.copy(connected = false) to Decision.REVOKE,
            base.copy(connected = false, lock = Readiness.UNKNOWN, stored = StoredBinding.UNREADABLE) to Decision.REVOKE,
            base.copy(stored = StoredBinding.BOUND_ELSEWHERE) to Decision.REVOKE,
            base.copy(stored = StoredBinding.DAMAGED, view = ViewState.SAME) to Decision.REVOKE,
            base.copy(stored = StoredBinding.DAMAGED, lock = Readiness.UNKNOWN) to Decision.REVOKE,
            base.copy(switchOn = false) to Decision.REVOKE,
            base.copy(capable = Readiness.NOT_READY) to Decision.REVOKE,
            base.copy(capable = Readiness.UNKNOWN) to Decision.HOLD,
            base.copy(capable = Readiness.UNKNOWN, lock = Readiness.NOT_READY) to Decision.REVOKE,
            base.copy(lock = Readiness.NOT_READY) to Decision.REVOKE,
            base.copy(key = Readiness.NOT_READY) to Decision.REVOKE,
            base.copy(lock = Readiness.UNKNOWN) to Decision.HOLD,
            base.copy(key = Readiness.UNKNOWN) to Decision.HOLD,
            base.copy(stored = StoredBinding.UNREADABLE) to Decision.HOLD,
            base.copy(stored = StoredBinding.NONE, leftovers = null) to Decision.HOLD,
            base.copy(stored = StoredBinding.NONE, leftovers = true) to Decision.REVOKE,
            base.copy(view = ViewState.UNREAD) to Decision.HOLD,
            base.copy(view = ViewState.SAME) to Decision.HOLD,
            base to Decision.ACTIVATE,
            base.copy(stored = StoredBinding.NONE, view = ViewState.CHANGED) to Decision.ACTIVATE,
            base.copy(stored = StoredBinding.NONE, view = ViewState.UNREAD) to Decision.HOLD,
        )
        for ((inputs, expected) in rows) assertEquals(inputs.toString(), expected, LoginRules.decide(inputs))
    }

    @Test
    fun theStoreFollowsTheTable() {
        data class Row(val name: String, val act: (Rig) -> Unit, val held: Boolean)
        val rows = listOf(
            Row("no connection revokes", { it.store.endConnection() }, false),
            Row("another connection revokes before its first view", { it.store.session(connection("s2")) }, false),
            Row("not supported any more revokes", { it.conditions.capable = Readiness.NOT_READY; it.store.reconcile() }, false),
            Row("capability unknown changes nothing", { it.conditions.capable = Readiness.UNKNOWN; it.store.reconcile() }, true),
            Row("switch off revokes on the observation itself", { it.conditions.on = false; it.store.reconcile() }, false),
            Row("lock gone revokes", { it.conditions.lock = Readiness.NOT_READY; it.store.reconcile() }, false),
            Row("key gone revokes", { it.keys.invalidated += it.keys.pairs.keys; it.store.reconcile() }, false),
            Row("lock unknown changes nothing", { it.conditions.lock = Readiness.UNKNOWN; it.view(owner("p1")) }, true),
            Row("key unknown changes nothing", { it.keys.unknown = true; it.view(owner("p1")) }, true),
            Row("an unread view changes nothing", { it.view(owner("p1"), current = false) }, true),
            Row("a view for another transition changes nothing", { it.view(owner("p1"), session = connection("s1", 7)) }, true),
        )
        for (row in rows) {
            val rig = ready()
            row.act(rig)
            if (row.held) {
                assertEquals(row.name, listOf(LoginFiles.INDEX, LoginFiles.KEY, LoginFiles.STATE), rig.onDisk())
                assertEquals(row.name, 1, rig.keys.activations()!!.size)
            } else {
                holdsNothing(rig)
            }
        }
    }

    @Test
    fun anUnchangedViewKeepsItsActivationAndAChangeMakesANewOne() {
        val rig = ready()
        val first = rig.store.activation
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse"), rig.replica.login("https://bank.example:8443", "luke", "hunter2")))
        assertEquals(first, rig.store.activation)
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse")))
        assertNotEquals(first, rig.store.activation)
        assertEquals(listOf(rig.store.activation), rig.keys.activations())
        assertEquals("correct horse", rig.password(rig.offered("https://shop.example").single()))
        assertTrue(rig.offered("https://bank.example:8443").isEmpty())
    }

    @Test
    fun aCrashAtAnyStepOfActivationLeavesNothingFillable() {
        for (step in listOf(LoginFiles.KEY, LoginFiles.INDEX, LoginFiles.STATE)) {
            val rig = ready()
            val before = rig.offered("https://shop.example").single()
            val cipher = rig.authorize(before)
            rig.files.crashOn = step
            try {
                rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "new password")))
                error("the pass should have died at $step")
            } catch (crash: Crash) {
            }
            val restarted = rig.fresh()
            assertEquals(step, 0, restarted.store.count)
            assertNull(step, restarted.store.dispatch(before, cipher) { String(it) })
            assertTrue(step, restarted.store.session(connection("s1")).not())
            assertEquals(step, 0, restarted.store.count)
            holdsNothing(restarted)
            restarted.view(owner("p1", restarted.replica.login("https://shop.example", "ada", "new password")))
            assertEquals(step, "new password", restarted.password(restarted.offered("https://shop.example").single()))
        }
    }

    @Test
    fun aFailedActivationMeansNoPasswordsNotThePreviousList() {
        for (fail in listOf<(Rig) -> Unit>({ it.keys.creatable = false }, { it.files.failOn = LoginFiles.INDEX }, { it.files.failOn = LoginFiles.STATE })) {
            val rig = ready()
            val old = rig.offered("https://bank.example:8443").single()
            val cipher = rig.authorize(old)
            fail(rig)
            rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse")))
            assertEquals(0, rig.store.count)
            assertTrue(rig.offered("https://bank.example:8443").isEmpty())
            assertNull(rig.store.dispatch(old, cipher) { String(it) })
            holdsNothing(rig)
            assertTrue(rig.counted.contains("passwords_store_failed" to 1))
        }
    }

    @Test
    fun aViewThatRemovesALoginWhileActivationFailsLeavesNothingFillable() {
        val rig = ready()
        val removed = rig.offered("https://bank.example:8443").single()
        val cipher = rig.authorize(removed)
        rig.keys.creatable = false
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse")))
        assertNull(rig.store.dispatch(removed, cipher) { String(it) })
        assertTrue(rig.offered("https://shop.example").isEmpty())
        holdsNothing(rig)
    }

    @Test
    fun revokeLeavesNoKeyPairAndNoFiles() {
        val rig = ready()
        File(rig.directory, "logins.json").writeText("{}")
        assertTrue(rig.store.revoke())
        holdsNothing(rig)
        assertFalse(rig.store.revokeFailed)
    }

    @Test
    fun aReaderThatReconcilesOnEveryChangeSettlesAfterStopSyncing() {
        val rig = ready()
        var seen = LoginStore.changes.value
        assertEquals(1L, rig.store.endConnection())
        var rounds = 0
        while (LoginStore.changes.value != seen && rounds < 20) {
            seen = LoginStore.changes.value
            assertFalse(rig.store.reconcile())
            rounds += 1
        }
        assertTrue("a reader reconciled $rounds times", rounds <= 2)
        assertEquals(1, rig.lab.count { it.startsWith("revoked") })
        holdsNothing(rig)
        assertFalse(rig.store.revokeFailed)
    }

    @Test
    fun aReaderThatReconcilesOnEveryChangeSettlesWhenCleanupKeepsFailing() {
        val rig = ready()
        rig.files.stuckDelete = true
        var seen = LoginStore.changes.value
        rig.store.endConnection()
        assertTrue(rig.store.revokeFailed)
        var rounds = 0
        while (LoginStore.changes.value != seen && rounds < 20) {
            seen = LoginStore.changes.value
            rig.store.reconcile()
            rounds += 1
        }
        assertTrue("a reader reconciled $rounds times", rounds <= 2)
        assertTrue(rig.store.revokeFailed)
        assertEquals(1, rig.counted.count { it.first == "passwords_store_failed" })
        rig.files.stuckDelete = false
        rig.store.reconcile()
        assertFalse(rig.store.revokeFailed)
        assertNotEquals(seen, LoginStore.changes.value)
        holdsNothing(rig)
    }

    @Test
    fun aRevokeThatCantFinishSaysSoAndStillLeavesNothingFillable() {
        for (fault in listOf<(Rig) -> Unit>({ it.keys.stuck = true }, { it.keys.unreadable = true }, { it.files.stuckDelete = true })) {
            val rig = ready()
            val entry = rig.offered("https://shop.example").single()
            val cipher = rig.authorize(entry)
            fault(rig)
            assertFalse(rig.store.revoke())
            assertTrue(rig.store.revokeFailed)
            assertEquals(0, rig.store.count)
            assertNull(rig.store.dispatch(entry, cipher) { String(it) })
            assertTrue(rig.counted.contains("passwords_store_failed" to 1))
            if (!rig.files.stuckDelete) assertFalse(File(rig.directory, LoginFiles.STATE).exists())
            rig.keys.stuck = false
            rig.keys.unreadable = false
            rig.files.stuckDelete = false
            rig.store.reconcile()
            holdsNothing(rig)
            assertFalse(rig.store.revokeFailed)
        }
    }

    @Test
    fun aTransientReadErrorDeletesNothing() {
        val rig = ready()
        rig.files.unreadable = true
        rig.fresh().let { restarted ->
            restarted.files.unreadable = true
            assertFalse(restarted.store.session(connection("s1")))
            restarted.view(owner("p1"))
            assertEquals(0, restarted.store.count)
        }
        assertFalse(rig.store.session(connection("s1")))
        rig.view(owner("p1"))
        assertEquals(listOf(LoginFiles.INDEX, LoginFiles.KEY, LoginFiles.STATE), rig.onDisk())
        assertEquals(1, rig.keys.activations()!!.size)
        assertEquals(0, rig.store.count)
        rig.files.unreadable = false
        assertTrue(rig.store.reconcile())
        assertEquals(2, rig.store.count)
    }

    @Test
    fun aPickFromAnOlderActivationIsRefused() {
        val rig = ready()
        val old = rig.offered("https://shop.example").single()
        val cipher = rig.authorize(old)
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse")))
        assertNull(rig.store.dispatch(old, cipher) { String(it) })
        assertNull(rig.store.dispatch(old.copy(activation = rig.store.activation!!), cipher, authorizedFor = old.activation) { String(it) })
        assertEquals(0, rig.rebuilds)
        assertEquals("correct horse", rig.password(rig.offered("https://shop.example").single()))
    }

    @Test
    fun aDeletedThenRecreatedIdenticalLoginRefusesTheOldPick() {
        val rig = ready()
        val shop = rig.replica.login("https://shop.example", "ada", "correct horse")
        val bank = rig.replica.login("https://bank.example:8443", "luke", "hunter2")
        val old = rig.offered("https://shop.example").single()
        val cipher = rig.authorize(old)
        rig.view(owner("p1", bank))
        rig.view(owner("p1", shop, bank))
        val fresh = rig.offered("https://shop.example").single()
        assertEquals(old.id, fresh.id)
        assertNotEquals(old.activation, fresh.activation)
        assertNull(rig.store.dispatch(old, cipher) { String(it) })
        assertEquals("correct horse", rig.password(fresh))
    }

    @Test
    fun aWrappedKeyFromOneActivationWithAnIndexFromAnotherIsRefused() {
        for (forged in listOf<(String, String, String) -> String>({ keyA, _, _ -> keyA }, { keyA, activationA, activationB -> keyA.replace(activationA, activationB) })) {
            val rig = ready()
            val keyA = File(rig.directory, LoginFiles.KEY).readText()
            val activationA = rig.store.activation!!
            rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse")))
            val entryB = rig.offered("https://shop.example").single()
            File(rig.directory, LoginFiles.KEY).writeText(forged(keyA, activationA, entryB.activation))
            assertNull(rig.password(entryB))
            holdsNothing(rig)
        }
    }

    @Test
    fun aWrapThatStillDecodesButWontUnwrapIsRebuiltOnceWithABackoffAndTheSameViewFillsAgain() {
        val rig = ready()
        val view = { rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse"), rig.replica.login("https://bank.example:8443", "luke", "hunter2"))) }
        val garbage = java.util.Base64.getEncoder().encodeToString(ByteArray(256) { 7 })
        val damage = { File(rig.directory, LoginFiles.KEY).let { it.writeText(it.readText().replace(Regex("\"wrapped\":\"[^\"]+\""), "\"wrapped\":\"$garbage\"")) } }
        damage()
        assertNull(rig.password(rig.offered("https://shop.example").single()))
        holdsNothing(rig)
        assertEquals(1, rig.rebuilds)
        view()
        assertEquals(2, rig.store.count)
        damage()
        rig.clock += 1_000
        assertNull(rig.password(rig.offered("https://shop.example").single()))
        assertEquals(1, rig.rebuilds)
        assertEquals(listOf(LoginFiles.INDEX, LoginFiles.KEY, LoginFiles.STATE), rig.onDisk())
        rig.clock += LoginStore.REBUILD_BACKOFF_MILLIS
        assertNull(rig.password(rig.offered("https://shop.example").single()))
        assertEquals(2, rig.rebuilds)
        holdsNothing(rig)
    }

    @Test
    fun aReplacementActivationThatFilledGetsItsOwnRebuildInsideTheBackoff() {
        val rig = ready()
        val view = { rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse"), rig.replica.login("https://bank.example:8443", "luke", "hunter2"))) }
        File(rig.directory, LoginFiles.KEY).delete()
        assertNull(rig.password(rig.offered("https://shop.example").single()))
        assertEquals(1, rig.rebuilds)
        view()
        assertEquals("correct horse", rig.password(rig.offered("https://shop.example").single()))
        rig.clock += 60_000
        File(rig.directory, LoginFiles.KEY).delete()
        assertNull(rig.password(rig.offered("https://shop.example").single()))
        assertEquals(2, rig.rebuilds)
        holdsNothing(rig)
        view()
        assertEquals("correct horse", rig.password(rig.offered("https://shop.example").single()))
    }

    @Test
    fun aStateFileLostAfterPublishingIsRebuiltAndAnUnreadableOneChangesNothing() {
        val rig = ready()
        rig.files.unreadable = true
        assertNull(rig.password(rig.offered("https://shop.example").single()))
        assertEquals(0, rig.rebuilds)
        rig.files.unreadable = false
        assertEquals(2, rig.store.count)
        File(rig.directory, LoginFiles.STATE).delete()
        assertNull(rig.password(rig.offered("https://shop.example").single()))
        assertEquals(1, rig.rebuilds)
        holdsNothing(rig)
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse")))
        assertEquals("correct horse", rig.password(rig.offered("https://shop.example").single()))
    }

    @Test
    fun aRowWithAMalformedSealIsIndexedButNeverOffered() {
        val rig = Rig()
        rig.connect()
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse"), SyncedLogin("https://bad.example", "x", "AAAA"), SyncedLogin("https://bad.example", "y", "c2VhbGVk")))
        assertEquals(3, org.json.JSONObject(File(rig.directory, LoginFiles.INDEX).readText()).getJSONArray("rows").length())
        assertEquals(1, rig.store.count)
        assertTrue(rig.offered("https://bad.example").isEmpty())
        assertEquals("correct horse", rig.password(rig.offered("https://shop.example").single()))
        assertEquals(0, rig.rebuilds)
    }

    @Test
    fun aKeyFileLostAfterValidationIsRebuiltAndTheSameViewFillsAgain() {
        val rig = ready()
        val entry = rig.offered("https://shop.example").single()
        File(rig.directory, LoginFiles.KEY).delete()
        assertNull(rig.password(entry))
        assertEquals(1, rig.rebuilds)
        holdsNothing(rig)
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse"), rig.replica.login("https://bank.example:8443", "luke", "hunter2")))
        assertEquals("correct horse", rig.password(rig.offered("https://shop.example").single()))
    }

    @Test
    fun aCapabilityProbeThatThrowsChangesNothingAndOnlyARealNoRevokes() {
        var worlds: Boolean? = true
        val device = DeviceConditions(switch = { true }, offered = { true }, worlds = { worlds }, secure = { true }, answer = { android.hardware.biometrics.BiometricManager.BIOMETRIC_SUCCESS })
        val rig = ready(Rig(device = device))
        worlds = null
        assertEquals(Readiness.UNKNOWN, device.capable())
        assertEquals(Readiness.UNKNOWN, DeviceConditions(switch = { true }, offered = { true }, worlds = { throw IllegalStateException("probe failed") }, secure = { true }, answer = { null }).capable())
        rig.store.reconcile()
        assertEquals(listOf(LoginFiles.INDEX, LoginFiles.KEY, LoginFiles.STATE), rig.onDisk())
        worlds = true
        assertTrue(rig.store.reconcile())
        worlds = false
        rig.store.reconcile()
        holdsNothing(rig)
    }

    @Test
    fun aKeyWrappedForAnotherConnectionIsRefused() {
        val rig = ready()
        val entry = rig.offered("https://shop.example").single()
        val other = rig.replica.keys.wrapPasswordKey(rig.keys.pairs[entry.activation]!!.public, LoginRows.binding(entry.activation, "s9"))
        val key = File(rig.directory, LoginFiles.KEY).readText()
        val wrapped = Regex("\"wrapped\":\"([^\"]+)\"").find(key)!!.groupValues[1]
        File(rig.directory, LoginFiles.KEY).writeText(key.replace(wrapped, java.util.Base64.getEncoder().encodeToString(other)))
        assertNull(rig.password(entry))
    }

    @Test
    fun aFillPausedBeforeDispatchNeverCompletesAfterRevokeReturns() {
        val rig = ready()
        val entry = rig.offered("https://shop.example").single()
        val cipher = rig.authorize(entry)
        val inside = CountDownLatch(1)
        val release = CountDownLatch(1)
        val delivered = AtomicLong(0)
        val revoked = AtomicLong(0)
        val filler = Thread {
            rig.store.dispatch(entry, cipher) {
                inside.countDown()
                release.await(5, TimeUnit.SECONDS)
                delivered.set(System.nanoTime())
                true
            }
        }
        filler.start()
        assertTrue(inside.await(5, TimeUnit.SECONDS))
        val revoker = Thread {
            rig.store.revoke()
            revoked.set(System.nanoTime())
        }
        revoker.start()
        try {
            assertTrue(waitersSeen(rig))
            assertEquals(0, revoked.get())
        } finally {
            release.countDown()
        }
        filler.join(5_000)
        revoker.join(5_000)
        assertTrue(delivered.get() in 1 until revoked.get())
        assertNull(rig.store.dispatch(entry, cipher) { true })
    }

    @Test
    fun theDeliveredPasswordIsWipedAfterTheHandoff() {
        val rig = ready()
        var seen: CharArray? = null
        assertEquals(true, rig.store.dispatch(rig.offered("https://shop.example").single(), rig.authorize(rig.offered("https://shop.example").single())) { seen = it; String(it) == "correct horse" })
        assertTrue(seen!!.all { it == '\u0000' })
    }

    private fun opened(rig: Rig, origin: String = "https://shop.example"): OpenedLogin {
        val entry = rig.offered(origin).single()
        return rig.store.open(entry, { rig.authorize(entry) })!!
    }

    @Test
    fun anOpenedPasswordIsOnlyHandedOverWhileItsLoginIsStillTheOneOffered() {
        data class Change(val name: String, val act: (Rig, SyncedLogin, SyncedLogin) -> Unit)
        val changes = listOf(
            Change("revoked") { rig, _, _ -> rig.store.revoke() },
            Change("signed out") { rig, _, _ -> rig.store.endConnection(null) },
            Change("another connection") { rig, _, _ -> rig.connect("s2") },
            Change("switched off") { rig, _, _ -> rig.conditions.on = false },
            Change("password changed") { rig, _, bank -> rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "new password"), bank)) },
            Change("login removed") { rig, _, bank -> rig.view(owner("p1", bank)) },
            Change("the same logins activated again") { rig, shop, bank ->
                rig.store.revoke()
                rig.view(owner("p1", shop, bank))
            },
        )
        for ((name, change) in changes) {
            val rig = ready()
            val shop = rig.replica.login("https://shop.example", "ada", "correct horse")
            val bank = rig.replica.login("https://bank.example:8443", "luke", "hunter2")
            rig.view(owner("p1", shop, bank))
            val login = opened(rig)
            change(rig, shop, bank)
            var delivered = 0
            assertNull(name, rig.store.handOver(login) { delivered += 1 })
            assertEquals(name, 0, delivered)
            assertNull(name, login.take())
        }
    }

    @Test
    fun anOpenedPasswordOfAnotherRowOrConnectionIsRefused() {
        val rig = ready()
        val login = opened(rig)
        val others = listOf(
            OpenedLogin(login.activation, login.connection, login.row.copy(sealed = "another"), "correct horse".toCharArray()),
            OpenedLogin(login.activation, "s9", login.row, "correct horse".toCharArray()),
        )
        for (other in others) assertNull(rig.store.handOver(other) { String(it) })
        assertEquals("correct horse", rig.store.handOver(login) { String(it) })
    }

    @Test
    fun anOpenedPasswordIsStillHandedOverAfterTheSameLoginsWereReadAgain() {
        val rig = ready()
        val entry = rig.offered("https://shop.example").single()
        val login = opened(rig)
        rig.conditions.lock = Readiness.UNKNOWN
        rig.store.reconcile()
        assertEquals(0, rig.store.count)
        rig.conditions.lock = Readiness.READY
        assertTrue(rig.store.reconcile())
        assertEquals(entry, rig.offered("https://shop.example").single())
        assertEquals("correct horse", rig.store.handOver(login) { String(it) })
    }

    @Test
    fun anOpenedPasswordIsHandedOverOnceAndWipedEvenWhenTheHandOverThrows() {
        val rig = ready()
        val once = opened(rig)
        assertEquals("correct horse", rig.store.handOver(once) { String(it) })
        assertNull(rig.store.handOver(once) { String(it) })
        var seen: CharArray? = null
        assertTrue(runCatching { rig.store.handOver(opened(rig)) { seen = it; error("the page is gone") } }.isFailure)
        assertTrue(seen!!.all { it == '\u0000' })
        assertEquals("correct horse", rig.store.handOver(opened(rig)) { String(it) })
    }

    @Test
    fun aDroppedOpeningWipesThePasswordBeforeAndAfterItArrives() {
        val rig = ready()
        val row = IndexRow("id", "p1", null, "https://shop.example", "ada", "sealed")
        for (arrivesFirst in listOf(true, false)) {
            val password = "correct horse".toCharArray()
            val opening = LoginOpening(rig.authorize(rig.offered("https://shop.example").single()))
            val login = OpenedLogin("activation", "s1", row, password)
            if (arrivesFirst) opening.arrived(login)
            opening.drop()
            if (!arrivesFirst) opening.arrived(login)
            assertTrue(password.all { it == '\u0000' })
            assertNull(opening.login())
            assertNull(opening.takeKey())
        }
    }

    @Test
    fun aHandOverNeverTakesTheStoresLock() {
        val rig = ready()
        val login = opened(rig)
        assertTrue(runCatching { rig.store.handOver(login) { rig.store.revoke() } }.exceptionOrNull() is IllegalStateException)
        assertEquals(2, rig.store.count)
        val again = opened(rig)
        holdingTheStore(rig) {
            assertEquals("correct horse", rig.store.handOver(again) { String(it) })
            assertTrue(rig.store.lockHeld)
        }
    }

    @Test
    fun aRevokeStillDeletingItsFilesAlreadyRefusesTheHandOver() {
        val rig = ready()
        val login = opened(rig)
        val inside = CountDownLatch(1)
        val release = CountDownLatch(1)
        rig.files.beforeDelete = {
            inside.countDown()
            release.await(5, TimeUnit.SECONDS)
        }
        val revoker = Thread { rig.store.revoke() }
        revoker.start()
        try {
            assertTrue(inside.await(5, TimeUnit.SECONDS))
            assertNull(rig.store.handOver(login) { String(it) })
            assertTrue(rig.store.lockHeld)
        } finally {
            release.countDown()
            revoker.join()
        }
        holdsNothing(rig)
    }

    @Test
    fun onlyAHandedOverPasswordProvesARebuiltActivation() {
        for (handsOver in listOf(false, true)) {
            val rig = ready()
            File(rig.directory, LoginFiles.KEY).delete()
            assertNull(rig.password(rig.offered("https://shop.example").single()))
            assertEquals(1, rig.rebuilds)
            rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse")))
            val login = opened(rig)
            if (handsOver) assertEquals(true, rig.store.handOver(login) { true }) else assertNull(rig.store.handOver<Boolean>(login) { null })
            File(rig.directory, LoginFiles.KEY).delete()
            assertNull(rig.password(rig.offered("https://shop.example").single()))
            assertEquals(if (handsOver) 2 else 1, rig.rebuilds)
        }
    }

    @Test
    fun noFillWhileTheSwitchOrLockIsntReady() {
        for (change in listOf<(Rig) -> Unit>({ it.conditions.on = false }, { it.conditions.lock = Readiness.NOT_READY }, { it.conditions.lock = Readiness.UNKNOWN }, { it.conditions.capable = Readiness.UNKNOWN })) {
            val rig = ready()
            val entry = rig.offered("https://shop.example").single()
            val cipher = rig.authorize(entry)
            change(rig)
            assertNull(rig.store.dispatch(entry, cipher) { String(it) })
        }
    }

    @Test
    fun startupOffersNothingUntilTheConnectionIsConfirmedAndThenItsOwnIndex() {
        val rig = ready()
        val restarted = rig.fresh()
        assertEquals(0, restarted.store.count)
        restarted.view(owner("p1"))
        assertEquals(0, restarted.store.count)
        assertTrue(restarted.store.session(connection("s1")))
        assertEquals(2, restarted.store.count)
        val other = rig.fresh()
        other.store.session(connection("s2"))
        holdsNothing(other)
        assertNotNull(other.store.connection)
    }

    @Test
    fun beforeSyncNamesItsConnectionAtLaunchNothingIsOfferedAndNothingDeleted() {
        val rig = ready()
        val activation = rig.store.activation
        val restarted = rig.fresh()
        assertFalse(restarted.store.reconcile())
        restarted.view(owner("p1"))
        assertEquals(0, restarted.store.count)
        assertEquals(listOf(LoginFiles.INDEX, LoginFiles.KEY, LoginFiles.STATE), restarted.onDisk())
        assertEquals(listOf(activation), restarted.keys.activations())
        assertTrue(restarted.store.session(connection("s1")))
        assertEquals(activation, restarted.store.activation)
        assertEquals(2, restarted.store.count)
    }

    @Test
    fun aTamperedIndexOffersNothing() {
        val rig = ready()
        val index = File(rig.directory, LoginFiles.INDEX)
        index.writeText(index.readText().replace("bank.example", "evil.example"))
        val restarted = rig.fresh()
        restarted.store.session(connection("s1"))
        assertTrue(restarted.offered("https://evil.example:8443").isEmpty())
        assertEquals(0, restarted.store.count)
    }

    @Test
    fun aSessionNamedBeforeAStopIsRefusedEvenWithTheSameId() {
        val rig = ready()
        val begun = rig.store.transition()
        assertEquals(begun + 1, rig.store.endConnection())
        holdsNothing(rig)
        assertFalse(rig.store.session(connection("s1", begun)))
        assertNull(rig.store.connection)
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse")), session = connection("s1", begun))
        holdsNothing(rig)
        assertTrue(rig.lab.any { it.startsWith("session refused") })
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse")), session = rig.connect())
        assertEquals(1, rig.store.count)
    }

    @Test
    fun aTransitionBegunBeforeANewerOneIsRefusedAndLeavesTheNewerSessionAlone() {
        val rig = ready()
        val seen = rig.store.transition()
        val stop = rig.store.endConnection()!!
        val newer = LoginConnection("s2", stop)
        assertFalse(rig.store.session(newer))
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse")), session = newer)
        assertEquals(1, rig.store.count)
        assertNull(rig.store.endConnection(after = seen))
        assertEquals(1, rig.store.count)
        assertEquals(newer, rig.store.connection)
        assertEquals(stop + 1, rig.store.endConnection(after = stop))
        holdsNothing(rig)
    }

    @Test
    fun twoOwnersWithTheSameLoginKeepTwoEntriesToldApartByProfile() {
        val rig = Rig()
        rig.store.session(connection("s1"))
        val same = rig.replica.login("https://shop.example", "ada", "same")
        rig.view(owner("p1", same), owner("p2", same))
        assertEquals(setOf("Personal", "Work"), rig.offered("https://shop.example").map { it.profile }.toSet())
    }

    @Test
    fun aSealThatWontOpenIsCountedAtFillTimeAndFillsNothing() {
        val rig = Rig()
        rig.store.session(connection("s1"))
        val other = Replica(seed = 7)
        rig.view(owner("p1", other.login("https://shop.example", "ada", "elsewhere")))
        val entry = rig.offered("https://shop.example").single()
        assertNull(rig.password(entry))
        assertTrue(rig.counted.contains("passwords_open_failed" to 1))
    }

    @Test
    fun hostileRecordsNeverReachTheIndex() {
        val rig = Rig()
        rig.store.session(connection("s1"))
        val hostile = SharedFixtures.hostile.flatMap { (_, value) ->
            listOf(SyncedLogin(value, "ada", "c2VhbGVk"), SyncedLogin("https://$value", "ada", "c2VhbGVk"), SyncedLogin("https://shop.example", "ada$value", "c2VhbGVk"), SyncedLogin("https://shop.example", "ada", value))
        }
        rig.view(owner("p1", *hostile.toTypedArray()))
        val index = File(rig.directory, LoginFiles.INDEX).readText()
        val rows = org.json.JSONObject(index).getJSONArray("rows")
        assertTrue(rows.length() > 0)
        for (i in 0 until rows.length()) {
            val row = rows.getJSONObject(i)
            assertEquals(row.getString("origin"), LoginOrigin.parse(row.getString("origin"))?.serialized)
            assertTrue(LoginRows.escapedBytes(row.getString("username")) <= LoginRows.LONGEST_USERNAME_BYTES)
            assertTrue(LoginRows.isSeal(row.getString("sealed")))
        }
        val restarted = rig.fresh()
        restarted.store.session(connection("s1"))
        assertEquals((0 until rows.length()).count { com.ardia.sync.core.SyncKeys.isPasswordEnvelope(rows.getJSONObject(it).getString("sealed")) }, restarted.store.count)
    }

    @Test
    fun aPassWhoseGenerationMovedWhileItReadTheViewIsDropped() {
        val rig = ready()
        val before = rig.store.activation
        var fired = false
        val owners = object : java.util.AbstractList<com.ardia.sync.SyncedLoginOwner>() {
            private val real = listOf(owner("p1", rig.replica.login("https://shop.example", "ada", "stale")))

            override val size: Int get() = real.size

            override fun get(index: Int): com.ardia.sync.SyncedLoginOwner {
                if (!fired) {
                    fired = true
                    rig.conditions.on = false
                    rig.store.revoke()
                    rig.conditions.on = true
                }
                return real[index]
            }
        }
        rig.store.mirror(connection("s1"), owners, false, rig.profiles, true, rig.replica.wrapper)
        assertTrue(fired)
        assertEquals(0, rig.store.count)
        holdsNothing(rig)
        assertTrue(rig.lab.any { it.startsWith("pass dropped") })
        assertNotEquals(before, rig.store.activation)
    }

    @Test
    fun aRevokeWaitsForAFillInFlightHowEverLongAndTheFillIsRefusedAfterIt() {
        val rig = ready()
        val entry = rig.offered("https://shop.example").single()
        val cipher = rig.authorize(entry)
        val inside = CountDownLatch(1)
        val delivered = AtomicLong(0)
        val revoked = AtomicLong(0)
        val answer = java.util.concurrent.atomic.AtomicReference<Boolean?>(null)
        val holder = Thread {
            rig.store.dispatch(entry, cipher) {
                inside.countDown()
                Thread.sleep(2_500)
                delivered.set(System.nanoTime())
                true
            }
        }
        holder.start()
        assertTrue(inside.await(5, TimeUnit.SECONDS))
        val revoker = Thread {
            answer.set(rig.store.revoke())
            revoked.set(System.nanoTime())
        }
        revoker.start()
        assertTrue(waitersSeen(rig))
        holder.join(10_000)
        revoker.join(10_000)
        assertEquals(true, answer.get())
        assertTrue(delivered.get() in 1 until revoked.get())
        assertFalse(rig.store.revokeFailed)
        assertNull(rig.store.dispatch(entry, cipher) { true })
        holdsNothing(rig)
    }

    @Test
    fun anActivationInFlightCantPublishAfterRevokeReturns() {
        val rig = Rig()
        rig.connect()
        val inside = CountDownLatch(1)
        val release = CountDownLatch(1)
        val returned = AtomicLong(0)
        val wrapper = com.ardia.sync.PasswordKeyWrapper { public, binding ->
            inside.countDown()
            release.await(5, TimeUnit.SECONDS)
            rig.replica.keys.wrapPasswordKey(public, binding)
        }
        val activating = Thread { rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse")), wrapper = wrapper) }
        activating.start()
        assertTrue(inside.await(5, TimeUnit.SECONDS))
        val revoker = Thread {
            rig.store.revoke()
            returned.set(System.nanoTime())
        }
        revoker.start()
        try {
            assertTrue(waitersSeen(rig))
            assertEquals(0, returned.get())
        } finally {
            release.countDown()
        }
        activating.join(5_000)
        revoker.join(5_000)
        assertTrue(returned.get() > 0)
        holdsNothing(rig)
    }

    @Test
    fun aDamagedIndexOrKeyFileUnderAGoodStateIsRevokedAndTheSameViewActivatesAgain() {
        val damage = listOf<Pair<String, (File) -> Unit>>(
            "truncated index" to { dir -> File(dir, LoginFiles.INDEX).let { it.writeText(it.readText().take(40)) } },
            "missing index" to { dir -> File(dir, LoginFiles.INDEX).delete() },
            "missing key file" to { dir -> File(dir, LoginFiles.KEY).delete() },
            "malformed key file" to { dir -> File(dir, LoginFiles.KEY).writeText("{\"format\":1}") },
            "a wrapped key cut short" to { dir -> File(dir, LoginFiles.KEY).let { it.writeText(it.readText().replace(Regex("\"wrapped\":\"[^\"]+\""), "\"wrapped\":\"AAAA\"")) } },
            "an index from another activation" to { dir -> File(dir, LoginFiles.INDEX).let { it.writeText(it.readText().replace(Regex("\"activation\":\"[^\"]+\""), "\"activation\":\"${"A".repeat(22)}\"")) } },
        )
        for ((name, harm) in damage) {
            val rig = ready()
            harm(rig.directory)
            val restarted = rig.fresh()
            assertFalse(name, restarted.store.session(connection("s1")))
            assertEquals(name, 0, restarted.store.count)
            assertTrue(name, restarted.lab.any { it.contains("revoking so the next view activates again") })
            restarted.view(owner("p1", restarted.replica.login("https://shop.example", "ada", "correct horse"), restarted.replica.login("https://bank.example:8443", "luke", "hunter2")))
            assertEquals(name, 2, restarted.store.count)
            assertEquals(name, "correct horse", restarted.password(restarted.offered("https://shop.example").single()))
        }
    }

    @Test
    fun aTransientBiometricErrorChangesNothingAndOnlyTheSavedSwitchTurnsItOff() {
        var answer: Int? = android.hardware.biometrics.BiometricManager.BIOMETRIC_SUCCESS
        var saved = true
        val device = DeviceConditions(switch = { saved }, offered = { true }, worlds = { true }, secure = { true }, answer = { answer })
        val rig = ready(Rig(device = device))
        answer = android.hardware.biometrics.BiometricManager.BIOMETRIC_ERROR_HW_UNAVAILABLE
        assertTrue(device.switchedOn())
        assertEquals(Readiness.UNKNOWN, device.lock())
        rig.store.reconcile()
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse"), rig.replica.login("https://bank.example:8443", "luke", "hunter2")))
        assertEquals(listOf(LoginFiles.INDEX, LoginFiles.KEY, LoginFiles.STATE), rig.onDisk())
        assertTrue(rig.lab.none { it.startsWith("revoked") })
        answer = android.hardware.biometrics.BiometricManager.BIOMETRIC_SUCCESS
        assertTrue(rig.store.reconcile())
        assertEquals(2, rig.store.count)
        answer = android.hardware.biometrics.BiometricManager.BIOMETRIC_ERROR_NONE_ENROLLED
        rig.store.reconcile()
        holdsNothing(rig)
        answer = android.hardware.biometrics.BiometricManager.BIOMETRIC_SUCCESS
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse")))
        assertEquals(1, rig.store.count)
        saved = false
        rig.store.reconcile()
        holdsNothing(rig)
    }

    @Test
    fun aSwitchOffThatCantBeSavedStillReadsOffRevokesAndIsSavedOnRetry() {
        var stored = true
        var writable = false
        val switch = LoginSwitch({ stored }, { on -> if (writable) true.also { stored = on } else false })
        val rig = ready(Rig(device = DeviceConditions(switch = switch::on, offered = { true }, worlds = { true }, secure = { true }, answer = { android.hardware.biometrics.BiometricManager.BIOMETRIC_SUCCESS })))
        assertFalse(switch.set(false))
        assertTrue(switch.offUnsaved)
        assertFalse(switch.on())
        assertTrue(rig.store.revoke())
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse")))
        holdsNothing(rig)
        assertFalse(switch.retry())
        writable = true
        assertTrue(switch.retry())
        assertFalse(switch.offUnsaved)
        assertFalse(stored)
        assertFalse(switch.on())
    }

    @Test(timeout = 20_000)
    fun aSwitchOnDuringARetryOfAnUnsavedOffEndsOn() {
        var stored = true
        var writable = false
        val inRetry = CountDownLatch(1)
        val finishRetry = CountDownLatch(1)
        val switch = LoginSwitch({ stored }, { on ->
            if (!writable) {
                false
            } else {
                if (!on && Thread.currentThread().name == "retry") {
                    inRetry.countDown()
                    finishRetry.await(10, TimeUnit.SECONDS)
                }
                stored = on
                true
            }
        })
        assertFalse(switch.set(false))
        writable = true
        val retry = Thread({ switch.retry() }, "retry").apply { start() }
        assertTrue(inRetry.await(5, TimeUnit.SECONDS))
        val turnOn = Thread { switch.set(true) }.apply { start() }
        turnOn.join(300)
        finishRetry.countDown()
        retry.join(5_000)
        turnOn.join(5_000)
        assertTrue(stored)
        assertTrue(switch.on())
        assertFalse(switch.offUnsaved)
    }

    @Test
    fun aCipherThatNeedsTheUserAgainIsRecognisedEvenWhenTheProviderWrapsTheError() {
        val needsTheUser = android.security.keystore.UserNotAuthenticatedException()
        assertTrue(LoginStore.needsTheUserAgain(needsTheUser))
        assertTrue(LoginStore.needsTheUserAgain(javax.crypto.IllegalBlockSizeException("doFinal").apply { initCause(needsTheUser) }))
        assertTrue(LoginStore.needsTheUserAgain(java.security.ProviderException("outer").apply { initCause(javax.crypto.IllegalBlockSizeException("inner").apply { initCause(android.security.keystore.KeyPermanentlyInvalidatedException()) }) }))
        assertFalse(LoginStore.needsTheUserAgain(javax.crypto.BadPaddingException("wrong key")))
        assertFalse(LoginStore.needsTheUserAgain(javax.crypto.IllegalBlockSizeException("doFinal").apply { initCause(IllegalStateException("broken")) }))
    }

    @Test
    fun aCountKeepsTheConsentWindowItsEventHappenedIn() {
        val rig = ready()
        rig.window = 1L
        rig.onLab = { line -> if (line.startsWith("activation failed")) rig.window = 2L }
        rig.keys.creatable = false
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "x")))
        assertEquals(listOf("passwords_store_failed" to 1L), rig.windows.filter { it.first == "passwords_store_failed" })
    }

    @Test
    fun goingToHoldWithNothingOfferedTellsJsOnceAndCancelsFills() {
        val rig = ready()
        val activation = rig.store.activation
        val before = LoginStore.changes.value
        rig.conditions.lock = Readiness.UNKNOWN
        assertFalse(rig.store.reconcile())
        assertEquals(0, rig.store.count)
        assertEquals(before + 1, LoginStore.changes.value)
        assertEquals(null, rig.activations.last())
        rig.store.reconcile()
        assertEquals(before + 1, LoginStore.changes.value)
        rig.conditions.lock = Readiness.READY
        assertTrue(rig.store.reconcile())
        assertEquals(activation, rig.activations.last())
    }

    @Test
    fun countsAreNeverSentWhileTheLockIsHeld() {
        val rig = ready()
        rig.keys.creatable = false
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "x")))
        rig.keys.creatable = true
        rig.view(owner("p1", Replica(seed = 3).login("https://shop.example", "ada", "x")))
        assertNull(rig.password(rig.offered("https://shop.example").single()))
        assertTrue(rig.counted.contains("passwords_store_failed" to 1))
        assertTrue(rig.counted.contains("passwords_open_failed" to 1))
        assertFalse(rig.countedUnderLock)
    }

    @Test
    fun aUsernameWithALoneSurrogateOrHiddenCharactersRoundTripsThroughTheIndex() {
        val rig = Rig()
        rig.connect()
        val names = listOf("ada\ud800", "\udc00x", "a\u202eb", "z\u0000\u2028")
        rig.view(owner("p1", *names.mapIndexed { i, name -> rig.replica.login("https://shop.example", name, "pw-$i") }.toTypedArray()))
        assertEquals(names.size, rig.store.count)
        val restarted = rig.fresh()
        restarted.store.session(connection("s1"))
        assertEquals(names.sorted(), restarted.offered("https://shop.example").map { it.username }.sorted())
        for (entry in restarted.offered("https://shop.example")) assertEquals("pw-${names.indexOf(entry.username)}", restarted.password(entry))
    }

    @Test
    fun theWorstCaseListTheCompanionCanEmitFitsTheIndexAndReadsBack() {
        val rig = Rig(directory = Files.createTempDirectory("worst").toFile())
        val ownerId = "o".repeat(128)
        val profileName = "\"".repeat(120)
        val profiles = listOf(profile(ownerId, profileName))
        val username = "\"".repeat(LoginRows.LONGEST_USERNAME_BYTES / 2)
        val envelope = java.util.Base64.getEncoder().encodeToString(ByteArray(29) { if (it == 0) 1 else 0 })
        val logins = (0 until LoginRows.MOST_LOGINS).map { i ->
            val host = "h$i-" + "x".repeat(55) + "." + "y".repeat(60) + "." + "z".repeat(60) + ".example"
            com.ardia.sync.SyncedLogin("https://$host", username, envelope)
        }
        val eligible = LoginRows.eligible(listOf(owner(ownerId, *logins.toTypedArray())), profiles, false)
        assertEquals(LoginRows.MOST_LOGINS, eligible.rows.size)
        assertFalse(eligible.truncated)
        assertTrue(eligible.rows.sumOf { LoginRows.charge(it).toLong() } <= LoginRows.MOST_LOGIN_BYTES)
        rig.store.session(connection("s1"))
        rig.store.mirror(connection("s1"), listOf(owner(ownerId, *logins.toTypedArray())), false, profiles, true, rig.replica.wrapper)
        assertEquals(LoginRows.MOST_LOGINS, rig.store.count)
        assertTrue(File(rig.directory, LoginFiles.INDEX).length() <= LoginRows.MOST_INDEX_BYTES)
        val restarted = rig.fresh()
        restarted.store.session(connection("s1"))
        assertEquals(LoginRows.MOST_LOGINS, restarted.store.count)
    }

    @Test
    fun aStrandedPartialIsRemovedWhenAnActivationStartsAndOnRevoke() {
        val rig = ready()
        File(rig.directory, "index.partial").writeText("half")
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse")))
        assertFalse(File(rig.directory, "index.partial").exists())
        File(rig.directory, "state.partial").writeText("half")
        rig.store.revoke()
        holdsNothing(rig)
    }

    @Test
    fun aSymlinkInPlaceOfAFileIsNeverFollowed() {
        val rig = ready()
        val elsewhere = File(rig.directory.parentFile, "elsewhere-${System.nanoTime()}")
        File(rig.directory, LoginFiles.STATE).renameTo(elsewhere)
        java.nio.file.Files.createSymbolicLink(File(rig.directory, LoginFiles.STATE).toPath(), elsewhere.toPath())
        assertEquals(Read.Malformed, rig.files.readState())
        val restarted = rig.fresh()
        restarted.store.session(connection("s1"))
        assertEquals(0, restarted.store.count)
        assertTrue(elsewhere.exists())
        elsewhere.delete()
    }
}
