package com.ardia.android.filtering

import android.content.SharedPreferences
import com.ardia.android.core.CoreStore
import com.ardia.android.core.ExpoDatabase
import com.ardia.android.core.ExpoUpgradeReport
import com.ardia.android.testing.MemorySharedPreferences
import com.ardia.mobile.Core
import com.ardia.mobile.CoreConfig
import com.ardia.mobile.CoreException
import com.ardia.mobile.SettingKey
import com.ardia.mobile.SettingValue
import com.ardia.mobile.StorageCode
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class CoreBlockingStoreTest {
    @get:Rule
    val folder = TemporaryFolder()

    @Test
    fun aHeldValueIsReleasedOnlyOnceTheCoreHasSavedItsReplacement() = runBlocking {
        val core = open("core")
        val scope = CoroutineScope(Dispatchers.Unconfined)
        val store = CoreStore(core, scope, ExpoUpgradeReport(ExpoDatabase.NoExpoData, 0, 0))
        val local = MemorySharedPreferences()
        val key = "filters.myFilters"
        val held = "$key.heldLocally"
        val refused = "x".repeat(1024 * 1024 + 1)
        val accepted = "||ads.example^"

        val fails: () -> Unit = { throw CoreException.Storage(StorageCode.BUSY) }
        var save: () -> Unit = fails
        val blocking = CoreBlockingStore(store, local, scope) { save() }
        blocking.setString(key, refused)
        assertEquals(refused, local.getString(held, null))
        blocking.setString(key, accepted)
        assertEquals(accepted, store.text(SettingKey.MY_FILTERS))
        assertEquals(accepted, local.getString(held, null))

        val newer = "||newer.example^"
        save = {
            save = fails
            blocking.setString(key, newer)
        }
        blocking.setString(key, "||saving.example^")
        assertEquals(newer, store.text(SettingKey.MY_FILTERS))
        assertEquals(newer, local.getString(held, null))

        store.setText(SettingKey.MY_FILTERS, "||older.example^")
        val reopened = CoreBlockingStore(store, local, scope)
        assertNull(local.getString(held, null))
        assertEquals(newer, reopened.string(key))
        File(folder.root, "core").copyRecursively(File(folder.root, "killed"))
        val relaunched = open("killed")
        assertEquals(SettingValue.Text(newer), relaunched.settings().get(SettingKey.MY_FILTERS))
        relaunched.shutdown()
        core.shutdown()
    }

    @Test
    fun aHeldValueIsReplacedOnDiskBeforeTheCoreAndSurvivesAFailedRemoval() = runBlocking {
        val core = open("core")
        val scope = CoroutineScope(Dispatchers.Unconfined)
        val store = CoreStore(core, scope, ExpoUpgradeReport(ExpoDatabase.NoExpoData, 0, 0))
        val key = "filters.myFilters"
        val held = "$key.heldLocally"
        val commits = mutableListOf<Pair<String?, String?>>()
        var commitsReachDisk = false
        val local = CommittingPreferences { heldNow ->
            commits += heldNow(held) to store.text(SettingKey.MY_FILTERS)
            commitsReachDisk
        }
        val blocking = CoreBlockingStore(store, local, scope) {}
        blocking.setString(key, "x".repeat(1024 * 1024 + 1))

        val first = "||first.example^"
        val before = store.text(SettingKey.MY_FILTERS)
        blocking.setString(key, first)
        assertEquals(listOf(first to before, null to first), commits)
        assertEquals(first, local.getString(held, null))

        commitsReachDisk = true
        val second = "||second.example^"
        blocking.setString(key, second)
        assertEquals(second to first, commits[2])
        assertNull(local.getString(held, null))
        assertEquals(second, blocking.string(key))
        core.shutdown()
    }

    private class CommittingPreferences(private val onCommit: ((String) -> String?) -> Boolean) : SharedPreferences {
        private val stored = MemorySharedPreferences()

        override fun getAll(): Map<String, *> = stored.all

        override fun getString(key: String, defValue: String?): String? = stored.getString(key, defValue)

        override fun getStringSet(key: String, defValues: Set<String>?): Set<String>? = stored.getStringSet(key, defValues)

        override fun getInt(key: String, defValue: Int): Int = stored.getInt(key, defValue)

        override fun getLong(key: String, defValue: Long): Long = stored.getLong(key, defValue)

        override fun getFloat(key: String, defValue: Float): Float = stored.getFloat(key, defValue)

        override fun getBoolean(key: String, defValue: Boolean): Boolean = stored.getBoolean(key, defValue)

        override fun contains(key: String): Boolean = key in stored

        override fun edit(): SharedPreferences.Editor = Editor(stored.edit())

        override fun registerOnSharedPreferenceChangeListener(listener: SharedPreferences.OnSharedPreferenceChangeListener) = Unit

        override fun unregisterOnSharedPreferenceChangeListener(listener: SharedPreferences.OnSharedPreferenceChangeListener) = Unit

        private inner class Editor(private val editor: SharedPreferences.Editor) : SharedPreferences.Editor by editor {
            override fun putString(key: String, value: String?) = apply { editor.putString(key, value) }

            override fun remove(key: String) = apply { editor.remove(key) }

            override fun commit(): Boolean {
                editor.commit()
                return onCommit { stored.getString(it, null) }
            }
        }
    }

    private suspend fun open(name: String): Core {
        val group = folder.newFolder("$name-group").absolutePath
        return Core.open(CoreConfig(File(folder.root, name).absolutePath, group, null, 2u, true))
    }
}
