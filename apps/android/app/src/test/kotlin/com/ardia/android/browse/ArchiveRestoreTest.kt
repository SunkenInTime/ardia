package com.ardia.android.browse

import com.ardia.android.core.CoreStore
import com.ardia.android.core.ExpoDatabase
import com.ardia.android.core.ExpoUpgradeReport
import com.ardia.mobile.Core
import com.ardia.mobile.CoreConfig
import com.ardia.mobile.OpenRequest
import com.ardia.mobile.TabAction
import com.ardia.mobile.TabOrigin
import java.io.File
import java.util.concurrent.Executors
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

@OptIn(ExperimentalCoroutinesApi::class)
class ArchiveRestoreTest {
    @get:Rule
    val folder = TemporaryFolder()

    private val main = Executors.newSingleThreadExecutor().asCoroutineDispatcher()
    private val scope = CoroutineScope(SupervisorJob())
    private val archiveOpen = MutableStateFlow(true)
    private val shown = mutableListOf<String>()
    private lateinit var core: Core
    private lateinit var store: CoreStore
    private lateinit var archived: String
    private lateinit var current: String

    @Before
    fun archiveATab() = runBlocking {
        Dispatchers.setMain(main)
        core = Core.open(
            CoreConfig(
                dataDir = File(folder.root, "core").absolutePath,
                appGroupDir = File(folder.root, "group").apply { mkdirs() }.absolutePath,
                legacyExpoDb = null,
                workerThreads = 2u,
                checkIntegrity = true,
            ),
        )
        store = CoreStore(core, scope, ExpoUpgradeReport(ExpoDatabase.NoExpoData, 0, 0))
        archived = open("https://archived.example/")
        current = open("https://current.example/")
        store.apply(TabAction.Archive(listOf(archived), false))
        Unit
    }

    @After
    fun close() = runBlocking {
        core.shutdown()
        scope.cancel()
        Dispatchers.resetMain()
        main.close()
    }

    private fun open(url: String): String {
        val request = OpenRequest(url = url, title = null, origin = TabOrigin.TYPED, isPrivate = false, after = null, selecting = true, spaceId = null, received = null, pinnedKey = null)
        return checkNotNull(store.apply(TabAction.Open(request))?.opened).id
    }

    private fun restore(fetch: suspend (String) -> Boolean = store::fetchArchived) = runBlocking {
        ArchiveRestore(store, archiveOpen, { shown += it }, fetch).restore(archived)
    }

    private val openIds get() = store.snapshot.value.open.map { it.id }.toSet()

    @Test
    fun aFailedFetchLeavesTheArchiveOpenAndTheTabsAlone() {
        val idTheCoreRefuses = ""
        restore { store.fetchArchived(idTheCoreRefuses) }
        assertTrue("the archive closed after a failed fetch", archiveOpen.value)
        assertEquals(emptyList<String>(), shown)
        assertEquals(setOf(current), openIds)
        assertEquals(current, store.snapshot.value.selectedId)
    }

    @Test
    fun aTabThatIsNoLongerArchivedClosesTheArchiveAndShowsNothing() {
        store.apply(TabAction.DeleteArchived(listOf(archived)))
        restore()
        assertFalse(archiveOpen.value)
        assertEquals("a tab that isn't open was shown", emptyList<String>(), shown)
        assertEquals(setOf(current), openIds)
        assertEquals(current, store.snapshot.value.selectedId)
    }

    @Test
    fun aRestoredTabIsShownAndTheArchiveCloses() {
        restore()
        assertFalse(archiveOpen.value)
        assertEquals(listOf(archived), shown)
        assertEquals(archived, store.snapshot.value.selectedId)
    }

    @Test
    fun aTabRestoredAfterThePersonMovedOnIsNotShown() {
        restore { id -> store.fetchArchived(id).also { archiveOpen.value = false } }
        assertEquals(emptyList<String>(), shown)
        assertEquals(setOf(archived, current), openIds)
        assertEquals(current, store.snapshot.value.selectedId)
    }
}
