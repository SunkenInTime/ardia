package com.ardia.android.browse

import com.ardia.browser.PageDownload
import org.junit.Assert.assertEquals
import org.junit.Test

class DownloadRetriesTest {
    private enum class Step { Retry, PageShown, Asks, AnotherTabAsks }

    private val file = PageDownload("https://files.example/a.zip", "a.zip", null, -1, null, null, null, isPrivate = false)

    @Test
    fun onlyATabThatRetryOpenedAndThatNeverShowedAPageCloses() {
        val steps = Step.entries
        val length = 6
        var sequences = 1
        repeat(length) { sequences *= steps.size }
        for (sequence in 0 until sequences) {
            val asked = mutableListOf<String?>()
            val closed = mutableListOf<String>()
            val retries = DownloadRetries({ asked += it.retryOf; true }, { closed += it })
            val expectedAsked = mutableListOf<String?>()
            var expectedClosed = 0
            var waiting: String? = null
            var rest = sequence
            val taken = mutableListOf<Step>()
            for (at in 0 until length) {
                val step = steps[rest % steps.size]
                rest /= steps.size
                taken += step
                when (step) {
                    Step.Retry -> { retries.opened("tab", "row-$at"); waiting = "row-$at" }
                    Step.PageShown -> { retries.forget("tab"); waiting = null }
                    Step.Asks -> {
                        retries.ask("tab", file)
                        expectedAsked += waiting
                        if (waiting != null) expectedClosed += 1
                        waiting = null
                    }
                    Step.AnotherTabAsks -> {
                        retries.ask("another", file)
                        expectedAsked += null
                    }
                }
            }
            assertEquals("$taken", if (waiting == null) null else "tab", retries.tabFor(waiting ?: "row-0"))
            assertEquals("$taken", expectedAsked, asked)
            assertEquals("$taken", List(expectedClosed) { "tab" }, closed)
        }
    }

    @Test
    fun theEmptyTabClosesEvenWhenTheSameFileIsAlreadyBeingAskedFor() {
        val closed = mutableListOf<String>()
        val prompts = PendingDownloads()
        val retries = DownloadRetries(prompts::offer) { closed += it }
        retries.opened("first", "row")
        retries.opened("second", "row")
        retries.ask("first", file)
        retries.ask("second", file)
        assertEquals(listOf("first", "second"), closed)
        assertEquals(1, prompts.size)
        assertEquals("row", prompts.head.value?.retryOf)
    }
}
