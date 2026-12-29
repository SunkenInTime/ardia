package com.ardia.android.talk

import com.ardia.android.core.CoreStore
import com.ardia.android.core.ExpoDatabase
import com.ardia.android.core.ExpoUpgradeReport
import com.ardia.android.testing.MemorySharedPreferences
import com.ardia.mobile.Core
import com.ardia.mobile.CoreConfig
import com.ardia.mobile.SettingKey
import com.ardia.talk.TalkToMe
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class TalkToMePreferencesTest {
    @get:Rule
    val folder = TemporaryFolder()

    private val old = MemorySharedPreferences()

    private fun launch(test: (CoreStore) -> Unit) = runBlocking {
        val core = Core.open(CoreConfig(dataDir = folder.root.path, appGroupDir = null, legacyExpoDb = null, workerThreads = 2u, checkIntegrity = false))
        try {
            test(CoreStore(core, this, ExpoUpgradeReport(ExpoDatabase.NoExpoData, 0, 0)))
        } finally {
            core.shutdown()
        }
    }

    private fun choices(store: CoreStore) = with(TalkToMePreferences(store, old)) {
        Triple(flag(TalkToMe.ON_KEY), text(TalkToMe.VOICE_KEY), text(TalkToMe.SPEED_KEY))
    }

    private fun saveOldChoices() =
        old.edit().putBoolean(TalkToMe.ON_KEY, true).putString(TalkToMe.VOICE_KEY, "Maeve").putString(TalkToMe.SPEED_KEY, "1.25").apply()

    @Test
    fun startsOffWithHarperAtNormalSpeed() = launch { store ->
        assertEquals(Triple(false, "Harper", "1.0"), choices(store))
        assertFalse(store.isExplicit(SettingKey.TALK_TO_ME))
    }

    @Test
    fun keepsTheOldChoicesUntilALaterLaunchFindsThemInRust() {
        saveOldChoices()
        launch { store ->
            assertEquals(Triple(true, "Maeve", "1.25"), choices(store))
            assertEquals(3, old.all.size)
        }
        launch { store ->
            assertEquals(Triple(true, "Maeve", "1.25"), choices(store))
            assertEquals(emptyMap<String, Any?>(), old.all)
        }
    }

    @Test
    fun choicesAlreadyInRustWin() = launch { store ->
        saveOldChoices()
        store.setFlag(SettingKey.TALK_TO_ME, false)
        store.setText(SettingKey.TALK_TO_ME_VOICE, "Hugh")
        store.setNumber(SettingKey.TALK_TO_ME_SPEED, 0.9)
        assertEquals(Triple(false, "Hugh", "0.9"), choices(store))
        assertEquals(emptyMap<String, Any?>(), old.all)
    }

    @Test
    fun onlyTurningOffRetiresAnOldChoiceAtOnceAndEverySpeedStaysExact() {
        saveOldChoices()
        launch { store ->
            val preferences = TalkToMePreferences(store, old)
            preferences.save(TalkToMe.ON_KEY, true)
            preferences.save(TalkToMe.VOICE_KEY, "Hugh")
            for (speed in TalkToMe.SPEEDS) {
                preferences.save(TalkToMe.SPEED_KEY, speed.toString())
                assertEquals(speed.toString(), preferences.text(TalkToMe.SPEED_KEY))
            }
            assertEquals(3, old.all.size)
            preferences.save(TalkToMe.ON_KEY, false)
            assertEquals(setOf(TalkToMe.VOICE_KEY, TalkToMe.SPEED_KEY), old.all.keys)
        }
        launch { store ->
            assertEquals(Triple(false, "Hugh", "1.5"), choices(store))
            assertEquals(emptyMap<String, Any?>(), old.all)
        }
    }

    @Test
    fun unusableOldChoicesAreNotCarried() = launch { store ->
        old.edit().putString(TalkToMe.ON_KEY, "true").putString(TalkToMe.VOICE_KEY, "Nobody").putFloat(TalkToMe.SPEED_KEY, 1.25f).apply()
        assertEquals(Triple(false, "Harper", "1.0"), choices(store))
        old.edit().putString(TalkToMe.SPEED_KEY, "7").apply()
        assertEquals(Triple(false, "Harper", "1.0"), choices(store))
        assertFalse(store.isExplicit(SettingKey.TALK_TO_ME_SPEED))
    }
}
