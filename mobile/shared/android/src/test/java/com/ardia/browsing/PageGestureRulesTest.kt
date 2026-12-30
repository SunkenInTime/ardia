package com.ardia.browsing

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PageGestureRulesTest {
    @Test
    fun formerThresholdPullDoesNotTriggerRefresh() {
        assertFalse(PullToRefreshRules.triggers(PullToRefreshRules.distance(126f)))
        assertFalse(PullToRefreshRules.triggers(PullToRefreshRules.distance(194f)))
    }

    @Test
    fun fullThresholdPullTriggersRefresh() {
        assertTrue(PullToRefreshRules.triggers(PullToRefreshRules.distance(195f)))
        assertTrue(PullToRefreshRules.triggers(PullToRefreshRules.distance(220f)))
    }
}
