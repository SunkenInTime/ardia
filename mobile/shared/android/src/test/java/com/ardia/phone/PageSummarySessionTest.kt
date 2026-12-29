package com.ardia.phone

import android.content.Context
import android.os.Looper
import com.ardia.browser.ReadableContent
import kotlinx.coroutines.CompletableDeferred
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PageSummarySessionTest {
    private val context: Context = RuntimeEnvironment.getApplication()

    private class Cloud(override val isConnected: Boolean, val reply: String? = null) : PageSummaryCloud {
        var asked = 0

        override suspend fun stream(instructions: String, prompt: String, onText: (String) -> Unit): String {
            asked++
            if (reply != null) {
                onText(reply)
                return "GPT-5"
            }
            throw IllegalStateException("offline")
        }
    }

    private class Local(
        val availability: OnDeviceWriter.Availability,
        val gate: CompletableDeferred<Unit>? = null,
        val reply: String = "- Half a summary, then all of it",
    ) : PageSummaryLocal {
        var asked = 0

        override suspend fun availability(): OnDeviceWriter.Availability = availability

        override suspend fun characterBudget(): Int = 4_000

        override suspend fun stream(instructions: String, prompt: String, onText: (String) -> Unit) {
            asked++
            onText("- Half")
            gate?.await()
            onText(reply)
        }
    }

    private val extracted = ReadableContent(
        "https://example.com/story", "The quiet harbour", "Example News", null, "A town keeps its harbour quiet at night.", null, "en",
        listOf(
            "The harbour of a small coastal town has kept a strict quiet rule at night for forty years, and the fishermen planned their week around it.",
            "Boats leave before dawn and come back before dusk. The council says the rule keeps the seals that rest on the breakwater from leaving.",
        ),
        "", 0, true,
    )

    private val settled = mutableListOf<PageSummarySession>()

    @Before
    fun turnOn() {
        PageSummaryChoice.enable(context, true)
    }

    private fun session(
        provider: PageSummaryProvider,
        cloud: PageSummaryCloud,
        local: PageSummaryLocal,
        isPrivate: Boolean = false,
        read: suspend () -> ReadableContent = { extracted },
    ): PageSummarySession {
        val revision = PageSummaryChoice.revision
        return PageSummarySession(
            trigger = PageSummarySession.Trigger.Pinch,
            pageId = "p1",
            document = 1L,
            isPrivate = isPrivate,
            title = "Story",
            url = "https://example.com/story",
            provider = provider,
            writing = PageSummaryWriting(cloud, local),
            read = read,
            isCurrent = { PageSummaryChoice.revision == revision },
        ).also { it.onSettled = { done -> settled += done } }
    }

    private fun idle() = shadowOf(Looper.getMainLooper()).idle()

    @Test
    fun anUnavailableModelFailsWithPlainWordsAndCountsAsFailed() {
        val made = session(PageSummaryProvider.OnDevice, Cloud(isConnected = true), Local(OnDeviceWriter.Availability.NotOffered))
        made.start()
        idle()
        assertEquals(PageSummarySession.Phase.Failed("Google lets apps use Gemini Nano only on newer phones, such as the Pixel 9 and Galaxy S25."), made.phase)
        assertEquals("", made.text)
        assertEquals("failed", made.outcome)
        assertEquals("not_offered", made.geminiNanoMissing)
        assertEquals(listOf(made), settled)
    }

    @Test
    fun whenNeitherChatGPTNorTheModelWritesTheSummaryFailsAndIsCountedOnce() {
        val cloud = Cloud(isConnected = true)
        val made = session(PageSummaryProvider.ChatGPT, cloud, Local(OnDeviceWriter.Availability.Downloading))
        made.start()
        idle()
        assertEquals(1, cloud.asked)
        val phase = made.phase as PageSummarySession.Phase.Failed
        assertTrue(phase.message.endsWith(PageSummaryWriting.NANO_DOWNLOADING))
        assertEquals("failed", made.outcome)
        assertEquals(1, settled.size)
    }

    @Test
    fun turningSummariesOffMidAnswerStopsTheWriterFromShowingOrSettlingEvenIfTheyComeBackOn() {
        val gate = CompletableDeferred<Unit>()
        val made = session(PageSummaryProvider.OnDevice, Cloud(isConnected = false), Local(OnDeviceWriter.Availability.Available, gate))
        made.start()
        idle()
        assertEquals("- Half", made.text)
        PageSummaryChoice.enable(context, false)
        PageSummaryChoice.enable(context, true)
        gate.complete(Unit)
        idle()
        assertEquals("- Half", made.text)
        assertTrue(made.phase is PageSummarySession.Phase.Writing)
        assertTrue(settled.isEmpty())
    }

    @Test
    fun privateTabStaysOnDeviceUntilExplicitChatGPTOptInAndHidesButtonWhenUnreadableOrDisconnected() {
        val cloud = Cloud(isConnected = true, reply = "- Cloud summary")
        val local = Local(OnDeviceWriter.Availability.Available)
        val made = session(PageSummaryProvider.ChatGPT, cloud, local, isPrivate = true)
        made.start()
        idle()
        assertEquals(0, cloud.asked)
        assertEquals(1, local.asked)
        assertEquals(PageSummarySession.Phase.Done, made.phase)
        assertTrue(made.canUseChatGPTOnPrivate)
        assertEquals("This summary was written on your phone by Gemini Nano.", made.note)

        made.useChatGPTOnPrivate()
        idle()
        assertEquals(1, cloud.asked)
        assertEquals("- Cloud summary", made.text)
        assertFalse(made.canUseChatGPTOnPrivate)

        val disconnected = session(PageSummaryProvider.ChatGPT, Cloud(isConnected = false), Local(OnDeviceWriter.Availability.Available), isPrivate = true)
        disconnected.start()
        idle()
        assertFalse(disconnected.canUseChatGPTOnPrivate)

        val unreadable = session(PageSummaryProvider.ChatGPT, Cloud(isConnected = true), Local(OnDeviceWriter.Availability.Available), isPrivate = true, read = { throw IllegalStateException("blocked") })
        unreadable.start()
        idle()
        assertFalse(unreadable.canUseChatGPTOnPrivate)
    }

    @Test
    fun interruptedSummaryPreservesPartialTextAndRetriesCleanly() {
        var shouldFail = true
        val local = object : PageSummaryLocal {
            override suspend fun availability(): OnDeviceWriter.Availability = OnDeviceWriter.Availability.Available
            override suspend fun characterBudget(): Int = 4_000
            override suspend fun stream(instructions: String, prompt: String, onText: (String) -> Unit) {
                onText("- Partial summary")
                if (shouldFail) throw IllegalStateException("drop")
                onText("- Complete summary")
            }
        }
        val made = session(PageSummaryProvider.OnDevice, Cloud(isConnected = false), local)
        made.start()
        idle()
        assertTrue(made.phase is PageSummarySession.Phase.Interrupted)
        assertEquals("- Partial summary", made.text)

        shouldFail = false
        made.retry()
        idle()
        assertEquals(PageSummarySession.Phase.Done, made.phase)
        assertEquals("- Complete summary", made.text)
    }

    @Test
    fun privateTabRetryingLocallyAfterACloudAttemptDoesNotClaimItStayedOnThisPhone() {
        val cloud = Cloud(isConnected = true)
        val local = Local(OnDeviceWriter.Availability.Available)
        val made = session(PageSummaryProvider.ChatGPT, cloud, local, isPrivate = true)
        made.start()
        idle()
        assertTrue(made.canUseChatGPTOnPrivate)
        assertEquals("This summary was written on your phone by Gemini Nano.", made.note)

        made.useChatGPTOnPrivate()
        idle()
        made.retry()
        idle()
        assertEquals(PageSummarySession.Phase.Done, made.phase)
        assertFalse(made.note?.contains("stayed on this phone") == true)
        assertFalse(made.note?.contains("didn’t leave the phone") == true)

        made.cloudConnectivityChanged(false)
        assertFalse(made.canUseChatGPTOnPrivate)
        made.retry()
        idle()
        assertEquals(PageSummarySession.Phase.Done, made.phase)
        assertFalse(made.note?.contains("didn’t leave the phone") == true)
    }

    @Test
    fun privateTabOffersOneTapChatGPTOptInEvenWhenDefaultProviderIsOnDevice() {
        val cloud = Cloud(isConnected = true, reply = "- Cloud summary")
        val local = Local(OnDeviceWriter.Availability.Available)
        val made = session(PageSummaryProvider.OnDevice, cloud, local, isPrivate = true)
        made.start()
        idle()
        assertEquals(PageSummarySession.Phase.Done, made.phase)
        assertEquals(0, cloud.asked)
        assertTrue(made.canUseChatGPTOnPrivate)

        made.useChatGPTOnPrivate()
        idle()
        assertEquals(1, cloud.asked)
        assertEquals("- Cloud summary", made.text)
        assertFalse(made.canUseChatGPTOnPrivate)
    }

    @Test
    fun shareTextIncludesTitleCleanedSummaryAndSourceUrl() {
        val local = Local(OnDeviceWriter.Availability.Available, reply = "- Point one [1]\n- Point two")
        val made = session(PageSummaryProvider.OnDevice, Cloud(isConnected = false), local)
        made.start()
        idle()
        assertEquals(PageSummarySession.Phase.Done, made.phase)
        assertEquals("The quiet harbour\n\n• Point one\n• Point two\n\nhttps://example.com/story", made.shareText())
    }
}
