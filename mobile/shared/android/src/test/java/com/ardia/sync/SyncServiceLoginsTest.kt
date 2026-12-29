package com.ardia.sync

import com.ardia.logins.Rig
import com.ardia.logins.owner
import com.ardia.phone.BrowserDatabaseFiles
import com.ardia.phone.JdbcRows
import com.ardia.phone.PhoneBrowsingSource
import com.ardia.phone.PhoneInbox
import com.ardia.phone.PhoneTestDatabase
import com.ardia.phone.tab
import com.ardia.sync.core.Base32
import com.ardia.sync.core.FileKeyStore
import com.ardia.sync.core.RecoveryPhrase
import com.ardia.sync.core.SyncKeys
import java.io.File
import java.nio.file.Files
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class SyncServiceLoginsTest {
    private val sync = Files.createTempDirectory("sync-logins").toFile()
    private val keys = File(sync, "Keys")
    private val entropy = ByteArray(RecoveryPhrase.ENTROPY_BYTES) { (it * 7 + 1).toByte() }
    private val phrase = RecoveryPhrase.words(entropy).joinToString(" ")
    private val working = folderWith(SyncKeys(entropy).chainTag)
    private val sameChain = folderWith(SyncKeys(entropy).chainTag)
    private val otherChain = folderWith(SyncKeys(ByteArray(RecoveryPhrase.ENTROPY_BYTES) { 9 }).chainTag)
    private val empty = Files.createTempDirectory("empty").toFile()

    @After
    fun removeFolders() {
        Rig.removeAll()
        listOf(sync, working, sameChain, otherChain, empty).forEach { it.deleteRecursively() }
    }

    private fun folderWith(tag: String): File = Files.createTempDirectory("folder").toFile().also { assertTrue(Base32.isTag(tag)); File(it, tag).mkdirs() }

    private class Hooked(private val before: () -> Unit) : LocalFolderAccess() {
        var armed = false

        override fun open(pick: SyncFolderPick): SyncFolderGrant? {
            if (armed) {
                armed = false
                before()
            }
            return super.open(pick)
        }
    }

    private fun activated(): Pair<Rig, String> {
        val rig = Rig()
        val id = SyncKeys.newFileId()
        assertTrue(FileKeyStore(keys).save(entropy, id))
        SyncFiles(sync).saveMeta(SyncMeta(deviceId = id, folder = SyncFolderLocation.Path(working.path, working.name), enabled = true))
        rig.view(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse"), rig.replica.login("https://bank.example:8443", "luke", "hunter2")), session = rig.connect(id))
        assertEquals(2, rig.store.count)
        return rig to id
    }

    private fun service(rig: Rig, folders: SyncFolderAccess = LocalFolderAccess()) = SyncService(sync, FileKeyStore(keys), RuntimeEnvironment.getApplication().assets, folders, logins = rig.store)

    private fun running(engines: FakeEngines, logins: LoginSink) =
        SyncService(sync, FileKeyStore(keys), RuntimeEnvironment.getApplication().assets, LocalFolderAccess(), logins = logins, engines = engines).also {
            it.start()
            assertTrue(it.isRunning)
        }

    @Test
    fun aFolderThatIsntThisSyncLeavesTheWorkingLoginsOffered() {
        val (rig, _) = activated()
        val service = service(rig)
        val before = rig.store.transition()
        assertEquals(ConnectResult.NoSyncData, service.changeFolder(SyncFolderPick.Folder(empty)))
        assertEquals(ConnectResult.Mismatch, service.changeFolder(SyncFolderPick.Folder(otherChain)))
        assertEquals(2, rig.store.count)
        assertEquals(before, rig.store.transition())
        assertTrue(rig.lab.none { it.startsWith("revoked") })
    }

    @Test
    fun anInvalidConnectLeavesTheWorkingLoginsOffered() {
        val (rig, _) = activated()
        val service = service(rig)
        val before = rig.store.transition()
        assertTrue(service.connect("not a recovery phrase", SyncFolderPick.Folder(working)) is ConnectResult.InvalidPhrase)
        assertEquals(ConnectResult.NoSyncData, service.connect(phrase, SyncFolderPick.Folder(empty)))
        assertEquals(ConnectResult.Mismatch, service.connect(phrase, SyncFolderPick.Folder(otherChain)))
        assertEquals(2, rig.store.count)
        assertEquals(before, rig.store.transition())
    }

    @Test
    fun aStopThatLandsAfterConnectReadTheStopFlagRefusesConnectsRevokeAndItsSession() {
        val (rig, _) = activated()
        lateinit var service: SyncService
        val folders = Hooked {
            service.requestStop()
            rig.store.endConnection()
        }
        service = service(rig, folders)
        folders.armed = true
        assertEquals(ConnectResult.Busy, service.connect(phrase, SyncFolderPick.Folder(sameChain)))
        assertEquals(0, rig.store.count)
        assertNull(rig.store.connection)
        service.loginSession()?.let { assertFalse(rig.store.session(it)) }
        assertNull(rig.store.connection)
        assertTrue(rig.lab.any { it.startsWith("a transition begun before a newer one was refused") })
    }

    @Test
    fun aStopThatLandsAfterChangeFolderReadTheStopFlagRefusesItsRevokeAndItsSession() {
        val (rig, _) = activated()
        lateinit var service: SyncService
        val folders = Hooked {
            service.requestStop()
            rig.store.endConnection()
        }
        service = service(rig, folders)
        folders.armed = true
        assertEquals(ConnectResult.Busy, service.changeFolder(SyncFolderPick.Folder(sameChain)))
        assertEquals(0, rig.store.count)
        assertNull(rig.store.connection)
        assertTrue(rig.lab.any { it.startsWith("a transition begun before a newer one was refused") })
    }

    @Test
    fun aStopRequestedBeforeConnectOrChangeFolderRunsMakesThemDoNothing() {
        val (rig, _) = activated()
        val service = service(rig)
        service.requestStop()
        val before = rig.store.transition()
        assertEquals(ConnectResult.Busy, service.connect(phrase, SyncFolderPick.Folder(sameChain)))
        assertEquals(ConnectResult.Busy, service.changeFolder(SyncFolderPick.Folder(sameChain)))
        assertEquals(before, rig.store.transition())
        assertEquals(2, rig.store.count)
    }

    @Test
    fun aChainThatDisappearsBetweenTheCheckAndTheMoveLeavesTheOldFolderInPlace() {
        val (rig, _) = activated()
        val vanishing = folderWith(SyncKeys(entropy).chainTag)
        val sink = object : LoginSink by rig.store {
            override fun endConnection(after: Long?): Long? = rig.store.endConnection(after).also { File(vanishing, SyncKeys(entropy).chainTag).deleteRecursively() }
        }
        val service = SyncService(sync, FileKeyStore(keys), RuntimeEnvironment.getApplication().assets, LocalFolderAccess(), logins = sink)
        assertEquals(ConnectResult.NoSyncData, service.changeFolder(SyncFolderPick.Folder(vanishing)))
        assertEquals(working.path, (SyncFiles(sync).loadMeta().folder as SyncFolderLocation.Path).path)
    }

    @Test
    fun afterFolderChangeMapsAFailureWhileRunningToRestore() {
        assertEquals(SyncService.FolderFollowUp.RESTORE, SyncService.afterFolderChange(ConnectResult.FolderUnavailable, running = true))
        assertEquals(SyncService.FolderFollowUp.RESTORE, SyncService.afterFolderChange(ConnectResult.KeyStoreFailed, running = true))
        assertEquals(SyncService.FolderFollowUp.RESUME, SyncService.afterFolderChange(ConnectResult.Connected, running = true))
        assertEquals(SyncService.FolderFollowUp.NOTHING, SyncService.afterFolderChange(ConnectResult.FolderUnavailable, running = false))
    }

    @Test
    fun aStopRequestedDuringACycleEndsTheRetryThatCycleAdmitted() {
        val (rig, _) = activated()
        val engines = FakeEngines()
        val service = running(engines, rig.store)
        service.source = NoBrowsing
        engines.visitsDue = setOf("https://shop.example/cart")
        engines.duringCycle = { service.requestStop() }
        service.syncNow()
        assertEquals(1, engines.opened.single().cycledOn.size)
        service.stopSyncing()
        assertTrue(engines.opened.single().stopped)
        assertEquals(SyncPhase.Off, service.phase)
    }

    @Test
    fun aQuarantinedDatabaseSkipsTheCycleUntilTheReplacementIsReady() {
        val (rig, _) = activated()
        val engines = FakeEngines()
        val service = running(engines, rig.store)
        val engine = engines.opened.single()
        val folder = File(sync, "SQLite")
        val database = File(folder, "browser.db")
        PhoneTestDatabase.create(database) { it.tab("first", "https://first.example/", 1) }
        service.source = PhoneBrowsingSource(JdbcRows(database), PhoneInbox(File(sync, "inbox.json")))
        service.syncNow()
        assertEquals(1, engine.cycledOn.size)

        assertTrue(BrowserDatabaseFiles.setAside(folder, database.name, "test"))
        service.localDidChange()
        service.syncNow()
        assertEquals(1, engine.cycledOn.size)
        assertTrue(service.hasUnsentChanges)

        PhoneTestDatabase.create(database) { it.tab("next", "https://next.example/", 2) }
        service.syncNow()
        assertEquals(2, engine.cycledOn.size)
        assertFalse(service.hasUnsentChanges)
    }

    @Test
    fun aFolderSwitchThatFailsPartWayLeavesTheEngineOnTheOldFolder() {
        val (rig, _) = activated()
        val engines = FakeEngines()
        val service = running(engines, rig.store)
        val engine = engines.opened.single()
        val original = engine.storage
        engines.refusesStorage = { it !== original }
        assertEquals(ConnectResult.FolderUnavailable, service.changeFolder(SyncFolderPick.Folder(sameChain)))
        assertSame(original, engine.storage)
        service.syncNow()
        assertSame(original, engine.cycledOn.single())
        assertEquals(working.path, (SyncFiles(sync).loadMeta().folder as SyncFolderLocation.Path).path)
    }

    @Test
    fun aChangeFolderThatFailsAfterItsRevokeOffersTheLoginsAgainOnTheNextCycle() {
        val (rig, id) = activated()
        val vanishing = folderWith(SyncKeys(entropy).chainTag)
        val sink = object : LoginSink by rig.store {
            override fun endConnection(after: Long?): Long? = rig.store.endConnection(after).also { File(vanishing, SyncKeys(entropy).chainTag).deleteRecursively() }
        }
        val engines = FakeEngines()
        engines.view = SyncSnapshot(profiles = rig.profiles, logins = listOf(owner("p1", rig.replica.login("https://shop.example", "ada", "correct horse"), rig.replica.login("https://bank.example:8443", "luke", "hunter2"))))
        engines.wrapper = rig.replica.wrapper
        val service = running(engines, sink)
        service.syncNow()
        assertEquals(2, rig.store.count)
        assertEquals(ConnectResult.NoSyncData, service.changeFolder(SyncFolderPick.Folder(vanishing)))
        assertEquals(0, rig.store.count)
        assertEquals(id, service.loginSession()?.id)
        service.syncNow()
        assertEquals(2, rig.store.count)
    }
}
