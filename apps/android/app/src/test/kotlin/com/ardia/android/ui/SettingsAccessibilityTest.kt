package com.ardia.android.ui

import java.io.File
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsAccessibilityTest {
    private fun function(file: String, name: String): String {
        val source = File("src/main/kotlin/com/ardia/android/ui/$file.kt").readText()
        return source.substringAfter("fun $name(", "").substringBefore("\n}")
    }

    @Test
    fun searchKeepsItsLabelWhenPopulated() {
        val search = function("SettingsHome", "SettingsSearch")
        assertTrue(search.contains("label = { Text(label) }"))
    }

    @Test
    fun informationalRowsHaveNoClickAction() {
        val row = function("SettingsKit", "SettingsSegmentedRow")
        val passive = row.substringAfter("if (onClick == null) {", "").substringBefore("} else {")
        assertTrue(passive.contains("SegmentedListItem("))
        assertFalse(passive.contains("onClick"))
        assertFalse(passive.contains("enabled = false"))
    }

    @Test
    fun onlyChoiceRowsUseRadioButtons() {
        val row = function("SettingsKit", "SettingsSegmentedRow")
        assertTrue(row.contains("actionRole: Role = Role.Button"))
        assertTrue(row.contains("role = actionRole"))
        assertFalse(Regex("""(?m)^\s*selected\s*=""").containsMatchIn(row))
        assertTrue(function("SettingsKit", "SettingsCheckRow").contains("actionRole = Role.RadioButton"))
        val toggle = function("SettingsKit", "SettingsToggleRow")
        assertTrue(toggle.contains("actionRole = Role.Switch"))
        assertTrue(toggle.contains("toggleableState = ToggleableState(on)"))
    }

    @Test
    fun controlsKeepTheirFullTouchSize() {
        val shrinks = Regex("""\.(scale|size|requiredSize|height|requiredHeight|heightIn)\(""")
        for (name in listOf("SettingsBarBackButton", "SettingsSwitch", "SettingsSegmentedRow")) {
            val control = function("SettingsKit", name)
            assertTrue(name, control.isNotEmpty())
            assertFalse("$name sets its own size", shrinks.containsMatchIn(control))
        }
        assertFalse("The search field sets its own size", shrinks.containsMatchIn(function("SettingsHome", "SettingsSearch")))
    }
}
