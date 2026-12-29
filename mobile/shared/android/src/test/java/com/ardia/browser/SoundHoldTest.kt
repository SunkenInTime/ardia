package com.ardia.browser

import org.junit.Assert.assertEquals
import org.junit.Test

class SoundHoldTest {
    private var clock = 0L
    private val hold = SoundHold { clock }

    @Test
    fun aPagesReportAloneIsNotHeard() {
        assertEquals(SoundHold.State.Down, hold.update(pagesReport = true, deviceListsPlayer = false))
        clock += 5_000
        assertEquals(SoundHold.State.Down, hold.update(pagesReport = true, deviceListsPlayer = false))
        assertEquals(0L, hold.lingerLeft)
    }

    @Test
    fun aPlayerOnTheDeviceAloneIsNotHeard() {
        assertEquals(SoundHold.State.Down, hold.update(pagesReport = false, deviceListsPlayer = true))
    }

    @Test
    fun aReportAndAPlayerTogetherAreHeard() {
        assertEquals(SoundHold.State.Heard, hold.update(pagesReport = true, deviceListsPlayer = true))
    }

    @Test
    fun soundThatStopsLingersForTheGraceAndThenIsDown() {
        hold.update(pagesReport = true, deviceListsPlayer = true)
        clock = 1_000
        assertEquals(SoundHold.State.Lingering, hold.update(pagesReport = false, deviceListsPlayer = false))
        assertEquals(SoundHold.GRACE_MILLIS, hold.lingerLeft)
        clock = 1_000 + SoundHold.GRACE_MILLIS - 1
        assertEquals(SoundHold.State.Lingering, hold.update(pagesReport = false, deviceListsPlayer = false))
        assertEquals(1L, hold.lingerLeft)
        clock = 1_000 + SoundHold.GRACE_MILLIS
        assertEquals(SoundHold.State.Down, hold.update(pagesReport = false, deviceListsPlayer = false))
    }

    @Test
    fun aStallLingersTheSameWayWhileThePageStillReports() {
        hold.update(pagesReport = true, deviceListsPlayer = true)
        assertEquals(SoundHold.State.Lingering, hold.update(pagesReport = true, deviceListsPlayer = false))
        clock = SoundHold.GRACE_MILLIS
        assertEquals(SoundHold.State.Down, hold.update(pagesReport = true, deviceListsPlayer = false))
    }

    @Test
    fun soundThatIsBackWhenTheGraceRunsOutIsHeardNotStopped() {
        hold.update(pagesReport = true, deviceListsPlayer = true)
        hold.update(pagesReport = true, deviceListsPlayer = false)
        clock = SoundHold.GRACE_MILLIS + 5_000
        assertEquals(SoundHold.State.Heard, hold.update(pagesReport = true, deviceListsPlayer = true))
        assertEquals(0L, hold.lingerLeft)
    }

    @Test
    fun aPageCannotStretchTheGraceByChangingWhatItReports() {
        hold.update(pagesReport = true, deviceListsPlayer = true)
        hold.update(pagesReport = true, deviceListsPlayer = false)
        clock = 10_000
        assertEquals(SoundHold.State.Lingering, hold.update(pagesReport = false, deviceListsPlayer = false))
        clock = 20_000
        assertEquals(SoundHold.State.Lingering, hold.update(pagesReport = true, deviceListsPlayer = false))
        assertEquals(SoundHold.GRACE_MILLIS - 20_000, hold.lingerLeft)
        clock = SoundHold.GRACE_MILLIS
        assertEquals(SoundHold.State.Down, hold.update(pagesReport = false, deviceListsPlayer = false))
    }

    @Test
    fun onceDownNothingButHeardSoundHoldsAgain() {
        hold.update(pagesReport = true, deviceListsPlayer = true)
        hold.update(pagesReport = true, deviceListsPlayer = false)
        clock = SoundHold.GRACE_MILLIS
        hold.update(pagesReport = true, deviceListsPlayer = false)
        clock += 1_000
        assertEquals(SoundHold.State.Down, hold.update(pagesReport = false, deviceListsPlayer = true))
        assertEquals(SoundHold.State.Down, hold.update(pagesReport = true, deviceListsPlayer = false))
        assertEquals(0L, hold.lingerLeft)
        assertEquals(SoundHold.State.Heard, hold.update(pagesReport = true, deviceListsPlayer = true))
    }
}
