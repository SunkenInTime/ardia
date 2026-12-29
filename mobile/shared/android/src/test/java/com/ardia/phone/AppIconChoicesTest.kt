package com.ardia.phone

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AppIconChoicesTest {
    private val app = "com.ardia.browser.android"

    private fun aliases(vararg enabled: String) = listOf(
        AppIconAlias("default", "$app.MainActivity", "default" in enabled),
        AppIconAlias("plum", "$app.icon.Plum", "plum" in enabled),
        AppIconAlias("plum-flat", "$app.icon.PlumFlat", "plum-flat" in enabled),
    )

    @Test
    fun theChoicesAreTheIdsTheManifestCarriesOnceEach() {
        assertEquals(listOf("default", "plum", "plum-flat"), AppIconChoices.choices(aliases("default")))
        assertEquals(listOf("default"), AppIconChoices.choices(listOf(AppIconAlias("default", "$app.MainActivity", true), AppIconAlias("default", "$app.icon.Again", false))))
    }

    @Test
    fun theCurrentIconIsTheEnabledAliasAndDefaultWhenNoneIs() {
        assertEquals("default", AppIconChoices.currentId(aliases("default")))
        assertEquals("plum-flat", AppIconChoices.currentId(aliases("plum-flat")))
        assertEquals("default", AppIconChoices.currentId(aliases()))
        assertEquals("default", AppIconChoices.currentId(emptyList()))
        assertEquals("a switch cut short leaves the new icon and the default on, and the new one is what the user chose", "plum", AppIconChoices.currentId(aliases("default", "plum")))
    }

    @Test
    fun choosingEnablesTheNewAliasAndDisablesEveryOtherEnabledOne() {
        assertEquals(AppIconSwitch(enable = "$app.icon.Plum", disable = listOf("$app.MainActivity")), AppIconChoices.switchTo("plum", aliases("default")))
        assertEquals(AppIconSwitch(enable = "$app.MainActivity", disable = listOf("$app.icon.PlumFlat")), AppIconChoices.switchTo("default", aliases("plum-flat")))
        assertEquals(AppIconSwitch(enable = null, disable = listOf("$app.MainActivity")), AppIconChoices.switchTo("plum", aliases("default", "plum")))
        assertEquals(AppIconSwitch(enable = "$app.icon.Plum", disable = emptyList()), AppIconChoices.switchTo("plum", aliases()))
    }

    @Test
    fun aChosenIconIsWantedUntilTheAppIsLeftAndThenTheEnabledOneIs() {
        assertEquals("plum", AppIconChoices.wanted("plum", aliases("default")))
        assertEquals("default", AppIconChoices.wanted(null, aliases("default")))
        assertEquals("plum-flat", AppIconChoices.wanted(null, aliases("plum-flat")))
        assertEquals("a saved id this build no longer carries falls back to the icon in use", "plum-flat", AppIconChoices.wanted("midnight", aliases("plum-flat")))
    }

    @Test
    fun choosingTheIconInUseAgainDropsWhatWasWaiting() {
        assertEquals("plum", AppIconChoices.pendingAfterChoosing("plum", aliases("default")))
        assertNull(AppIconChoices.pendingAfterChoosing("default", aliases("default")))
        assertNull(AppIconChoices.pendingAfterChoosing("plum-flat", aliases("plum-flat")))
    }

    @Test
    fun oneEnabledAliasNeedsNoRepair() {
        assertNull(AppIconChoices.repair(aliases("default")))
        assertNull(AppIconChoices.repair(aliases("plum-flat")))
    }

    @Test
    fun aSwitchCutShortIsFinishedByTurningTheOldAliasesOff() {
        assertEquals(AppIconSwitch(enable = null, disable = listOf("$app.MainActivity")), AppIconChoices.repair(aliases("default", "plum")))
        assertEquals(AppIconSwitch(enable = null, disable = listOf("$app.icon.PlumFlat")), AppIconChoices.repair(aliases("plum", "plum-flat")))
    }

    @Test
    fun anAppLeftWithNoLauncherEntryGetsTheDefaultOneBack() {
        assertEquals(AppIconSwitch(enable = "$app.MainActivity", disable = emptyList()), AppIconChoices.repair(aliases()))
        assertNull(AppIconChoices.repair(emptyList()))
    }

    @Test
    fun choosingTheCurrentIconChangesNothing() {
        assertTrue(AppIconChoices.switchTo("default", aliases("default"))!!.changesNothing)
        assertTrue(AppIconChoices.switchTo("plum-flat", aliases("plum-flat"))!!.changesNothing)
    }

    @Test
    fun onlyIdsTheManifestCarriesAreAccepted() {
        for (id in listOf("", "Plum", "plum ", "midnight", "$app.icon.Plum", "default".repeat(20))) {
            assertNull(id, AppIconChoices.switchTo(id, aliases("default")))
        }
    }
}
