package com.ardia.phone

import android.app.Activity
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.TextView
import expo.modules.kotlin.AppContext
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PageViewLoginChipTest {
    private val activity: Activity = Robolectric.buildActivity(Activity::class.java).setup().get()

    private val appContext: AppContext = run {
        val unsafe = Class.forName("sun.misc.Unsafe").getDeclaredField("theUnsafe").apply { isAccessible = true }.get(null)
        unsafe.javaClass.getMethod("allocateInstance", Class::class.java).invoke(unsafe, AppContext::class.java) as AppContext
    }

    private class Shown(val root: FrameLayout, val page: PageView, val field: EditText)

    private fun shown(): Shown {
        val root = FrameLayout(activity)
        val page = PageView(activity, appContext)
        val field = EditText(activity)
        root.addView(page, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        root.addView(field, FrameLayout.LayoutParams(400, 120))
        activity.setContentView(root)
        root.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(2000, View.MeasureSpec.EXACTLY))
        root.layout(0, 0, 1080, 2000)
        assertTrue(field.requestFocus())
        return Shown(root, page, field)
    }

    private fun chipOf(page: PageView): TextView {
        val fill = activity.getString(com.ardia.browser.R.string.ardia_logins_fill)
        return (0 until page.childCount).map { page.getChildAt(it) }.filterIsInstance<TextView>().single { it.text.toString() == fill }
    }

    @Test
    fun theFillChipIsReachableAndActivatedByKeyboardWithoutTakingFocusFromThePageField() {
        val shown = shown()
        var taps = 0
        shown.page.offerLoginChip { taps += 1 }
        val chip = chipOf(shown.page)
        assertTrue(shown.field.isFocused)
        val keyboard = ArrayList<View>()
        shown.root.addFocusables(keyboard, View.FOCUS_FORWARD, View.FOCUSABLES_ALL)
        assertTrue(keyboard.contains(chip))
        val touch = ArrayList<View>()
        shown.root.addFocusables(touch, View.FOCUS_FORWARD, View.FOCUSABLES_TOUCH_MODE)
        assertFalse(touch.contains(chip))
        chip.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER))
        chip.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ENTER))
        assertEquals(1, taps)
        val node = chip.createAccessibilityNodeInfo()
        assertTrue(node.isFocusable)
        assertTrue(node.isClickable)
        assertEquals(android.widget.Button::class.java.name, node.className)
        assertEquals(chip.text.toString(), node.contentDescription.toString())
    }

    @Test
    fun theChipMovesWhenTheSummaryInsetChangesWhileTheSummaryIsHidden() {
        val shown = shown()
        shown.page.offerLoginChip {}
        val chip = chipOf(shown.page)
        val before = chip.bottom
        assertTrue(before > 0)
        shown.page.summaryBottomInset = 120.0
        assertNotEquals(before, chip.bottom)
        assertTrue(chip.bottom < before)
    }

    @Test
    fun theChipClearsTheMiniPlayerWhileItShowsAndReturnsWhenItGoes() {
        val shown = shown()
        shown.page.toneInsets = 0.0 to 64.0
        shown.page.offerLoginChip {}
        val chip = chipOf(shown.page)
        val alone = chip.bottom
        val density = activity.resources.displayMetrics.density
        shown.page.floatingBottomRoom = 66.0
        assertEquals(alone - Math.round(66 * density), chip.bottom)
        shown.page.floatingBottomRoom = 0.0
        assertEquals(alone, chip.bottom)
    }

    @Test
    fun theChipLabelSwitchesBetweenFillUsernameAndFillPassword() {
        val shown = shown()
        val usernameLabel = activity.getString(com.ardia.browser.R.string.ardia_logins_fill_username)
        val passwordLabel = activity.getString(com.ardia.browser.R.string.ardia_logins_fill)
        shown.page.offerLoginChip(usernameLabel) {}
        val chip = (0 until shown.page.childCount).map { shown.page.getChildAt(it) }.filterIsInstance<TextView>().single { it.text.toString() == usernameLabel }
        assertEquals(usernameLabel, chip.contentDescription.toString())
        shown.page.offerLoginChip(passwordLabel) {}
        assertEquals(passwordLabel, chip.text.toString())
        assertEquals(passwordLabel, chip.contentDescription.toString())
    }
}
