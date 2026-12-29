package com.ardia.phone

import android.view.HapticFeedbackConstants
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class HapticChoicesTest {
    @Test
    fun newerPhonesGetTheGestureConstantsAndOlderOnesTheClosestTheyHave() {
        assertEquals(HapticFeedbackConstants.SEGMENT_FREQUENT_TICK, HapticChoices.constantFor("detent", 34))
        assertEquals(HapticFeedbackConstants.CLOCK_TICK, HapticChoices.constantFor("detent", 33))
        assertEquals(HapticFeedbackConstants.GESTURE_THRESHOLD_ACTIVATE, HapticChoices.constantFor("thresholdArm", 34))
        assertEquals(HapticFeedbackConstants.CONTEXT_CLICK, HapticChoices.constantFor("thresholdArm", 30))
        assertEquals(HapticFeedbackConstants.VIRTUAL_KEY, HapticChoices.constantFor("thresholdArm", 29))
        assertEquals(HapticFeedbackConstants.GESTURE_END, HapticChoices.constantFor("land", 30))
        assertEquals(HapticFeedbackConstants.VIRTUAL_KEY, HapticChoices.constantFor("land", 29))
        assertEquals(HapticFeedbackConstants.CONFIRM, HapticChoices.constantFor("success", 30))
        assertEquals(HapticFeedbackConstants.REJECT, HapticChoices.constantFor("error", 30))
        assertEquals(HapticFeedbackConstants.LONG_PRESS, HapticChoices.constantFor("warning", 29))
    }

    @Test
    fun disarmUsesAClockTickOnOlderPhonesAndUnknownEventsAreIgnored() {
        assertEquals(HapticFeedbackConstants.GESTURE_THRESHOLD_DEACTIVATE, HapticChoices.constantFor("thresholdDisarm", 34))
        for (sdk in 29..33) {
            assertEquals(HapticFeedbackConstants.CLOCK_TICK, HapticChoices.constantFor("thresholdDisarm", sdk))
        }
        assertNull(HapticChoices.constantFor("barPress", 34))
    }
}
