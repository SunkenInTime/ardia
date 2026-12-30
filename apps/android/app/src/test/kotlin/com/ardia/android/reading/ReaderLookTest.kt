package com.ardia.android.reading

import com.ardia.android.chatgpt.ChatGPTAccount
import com.ardia.android.chatgpt.ChatGPTLoopback
import com.ardia.android.core.CoreStore
import com.ardia.android.core.ExpoDatabase
import com.ardia.android.core.ExpoUpgradeReport
import com.ardia.android.testing.MemorySharedPreferences
import com.ardia.chatgpt.ChatGPTFailure
import com.ardia.chatgpt.LoopbackRequest
import com.ardia.mobile.Core
import com.ardia.mobile.CoreConfig
import com.ardia.mobile.SettingKey
import java.io.File
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class ReaderLookTest {
    @get:Rule
    val folder = TemporaryFolder()

    private fun withStore(directory: File = folder.newFolder(), test: suspend CoroutineScope.(CoreStore) -> Unit) = runBlocking {
        val core = Core.open(CoreConfig(dataDir = directory.path, appGroupDir = null, legacyExpoDb = null, workerThreads = 2u, checkIntegrity = false))
        try {
            coroutineScope { test(CoreStore(core, this, ExpoUpgradeReport(ExpoDatabase.NoExpoData, 0, 0))) }
        } finally {
            core.shutdown()
        }
    }

    @Test
    fun startsLikeExpoReader() = withStore { store ->
        val choices = ReadingChoices(store, MemorySharedPreferences(), this)
        assertFalse(choices.summariesOn.value)
        assertTrue(store.isExplicit(SettingKey.PAGE_SUMMARIES))
        val look = choices.readerLook.value
        assertEquals(ReaderLook.DEFAULT_STEP, look.step)
        assertTrue(look.serif)
        assertNull(look.theme)
        assertEquals(19f, look.bodySize, 0.001f)
        assertEquals(ReaderTheme.Dark, look.shownTheme(systemDark = true))
        assertEquals(ReaderTheme.Light, look.shownTheme(systemDark = false))
    }

    @Test
    fun stepsStopAtTheEndsAndPersist() {
        val directory = folder.newFolder()
        withStore(directory) { store ->
            val choices = ReadingChoices(store, MemorySharedPreferences(), this)
            repeat(10) { choices.stepReader(larger = true) }
            assertTrue(choices.readerLook.value.isLargest)
            assertEquals(19f * 1.6f, choices.readerLook.value.bodySize, 0.001f)
            assertFalse(choices.stepReader(larger = true))
            assertTrue(choices.chooseReaderTheme(ReaderTheme.Sepia))
            assertTrue(choices.chooseReaderSerif(false))
        }
        withStore(directory) { store ->
            val reopened = ReadingChoices(store, MemorySharedPreferences(), this).readerLook.value
            assertEquals(ReaderLook.STEPS.lastIndex, reopened.step)
            assertEquals(ReaderTheme.Sepia, reopened.theme)
            assertFalse(reopened.serif)
        }
    }

    @Test
    fun carriesLocalChoicesOnceAndFollowsCoreChanges() {
        val directory = folder.newFolder()
        val local = MemorySharedPreferences()
        local.edit().putBoolean("enabled", true).putString("provider", "chatgpt")
            .putFloat("readerStep", 5f).putBoolean("readerSerif", false).putString("readerTheme", "dark")
            .putBoolean("readerSerif.carried", true).apply()
        withStore(directory) { store ->
            store.setNumber(SettingKey.READER_SIZE_STEP, 4.0)
            store.setText(SettingKey.READER_THEME, "sepia")
            val choices = ReadingChoices(store, local, this)
            assertEquals(ReaderLook(5, false, ReaderTheme.Dark), choices.readerLook.value)
            assertTrue(choices.summariesOn.value)
            assertTrue(store.isExplicit(SettingKey.PAGE_SUMMARIES))
            assertEquals(SummaryWriterChoice.ChatGPT, choices.writer.value)
            val watch = launch(start = CoroutineStart.UNDISPATCHED) { choices.followSettings {} }
            try {
                store.setText(SettingKey.READER_THEME, "light")
                store.setFlag(SettingKey.PAGE_SUMMARIES, false)
                withTimeout(5_000) {
                    choices.readerLook.first { it.theme == ReaderTheme.Light }
                    choices.summariesOn.first { !it }
                }
                assertEquals(1L, choices.revision)
            } finally {
                watch.cancelAndJoin()
            }
        }
        assertTrue(local.contains("enabled"))
        assertEquals(5f, local.all["readerStep"])
        assertEquals(false, local.all["readerSerif"])
        assertEquals("dark", local.all["readerTheme"])
        withStore(directory) { store ->
            assertEquals(5.0, store.number(SettingKey.READER_SIZE_STEP))
            assertFalse(store.flag(SettingKey.READER_SERIF))
            assertEquals("light", store.text(SettingKey.READER_THEME))
            assertTrue(store.isExplicit(SettingKey.PAGE_SUMMARIES))
            val reopened = ReadingChoices(store, local, this)
            assertFalse(reopened.summariesOn.value)
            assertEquals(ReaderTheme.Light, reopened.readerLook.value.theme)
            assertEquals(mapOf("provider" to "chatgpt"), local.all)
        }
    }

    @Test
    fun failedCarryDoesNotAcknowledgeAnImportedValue() = withStore { store ->
        val local = MemorySharedPreferences()
        local.edit().putString("readerTheme", "dark").apply()
        store.setText(SettingKey.READER_THEME, "sepia")
        coroutineScope {
            ReadingChoices(store, local, this) { error("busy") }
        }
        assertFalse(local.contains("readerTheme.carried"))
        assertEquals("dark", local.all["readerTheme"])
    }

    @Test
    fun rapidTogglesPersistTheLastChoiceAcrossReopen() {
        for (initial in listOf(false, true)) for (count in 1..3) {
            val directory = folder.newFolder()
            val local = MemorySharedPreferences()
            local.edit().putBoolean("enabled", initial).apply()
            var expected = initial
            withStore(directory) { store ->
                val choices = ReadingChoices(store, local, this)
                repeat(count) {
                    expected = !expected
                    choices.turnSummaries(expected)
                    assertEquals(expected, choices.summariesOn.value)
                }
            }
            assertTrue(local.all.isEmpty())
            withStore(directory) { store ->
                assertTrue(store.isExplicit(SettingKey.PAGE_SUMMARIES))
                assertEquals(expected, store.flag(SettingKey.PAGE_SUMMARIES))
            }
        }
    }

    @Test
    fun onlyTheLatestConfirmedToggleCanRetireThePendingChoice() {
        for (firstSaved in listOf(false, true)) for (lastSaved in listOf(false, true)) {
            val local = MemorySharedPreferences()
            local.edit().putBoolean("enabled", true).apply()
            withStore { store ->
                val firstStarted = CompletableDeferred<Unit>()
                val finishFirst = CompletableDeferred<Unit>()
                var first = true
                coroutineScope {
                    val choices = ReadingChoices(store, local, this) {
                        if (first) {
                            first = false
                            firstStarted.complete(Unit)
                            withTimeout(5_000) { finishFirst.await() }
                            check(firstSaved)
                        } else {
                            finishFirst.complete(Unit)
                            check(lastSaved)
                        }
                    }
                    choices.turnSummaries(false)
                    assertFalse(choices.summariesOn.value)
                    withTimeout(5_000) { firstStarted.await() }
                    assertFalse(local.contains("enabled"))
                    assertEquals(false, local.all["enabled.pending"])
                    choices.turnSummaries(true)
                    assertTrue(choices.summariesOn.value)
                }
                assertEquals(if (lastSaved) null else true, local.all["enabled.pending"])
            }
            if (!lastSaved) {
                withStore { store ->
                    store.setFlag(SettingKey.PAGE_SUMMARIES, false)
                    assertTrue(ReadingChoices(store, local, this).summariesOn.value)
                }
                assertTrue(local.all.isEmpty())
            }
        }
    }

    @Test
    fun headerMatchesExpo() {
        assertEquals(1, ReaderLook.readingMinutes(0))
        assertEquals(4, ReaderLook.readingMinutes(1000))
        assertEquals("Site · Ada", ReaderLook.source("Site", "Ada"))
        assertEquals("Site", ReaderLook.source("Site", null))
        assertNull(ReaderLook.source("", null))
        assertEquals(0.75f, ReaderLook.leadAspect(100, 400)!!, 0.001f)
        assertEquals(2f, ReaderLook.leadAspect(800, 400)!!, 0.001f)
        assertNull(ReaderLook.leadAspect(1, 400))
    }

    @Test
    fun signInReturnsToThisAppNotExpo() {
        val finished = String(ChatGPTLoopback.response(LoopbackRequest.Reply.Finish(LoopbackRequest.Outcome.Incomplete), ChatGPTLoopback.RETURN_URL))
        assertTrue(finished.startsWith("HTTP/1.1 302 Found\r\n"))
        assertTrue(finished.contains("Location: ardiarust-chatgpt://signed-in\r\n"))
        assertFalse(finished.contains("ardia-chatgpt://"))
        assertTrue(String(ChatGPTLoopback.response(LoopbackRequest.Reply.NotFound, ChatGPTLoopback.RETURN_URL)).startsWith("HTTP/1.1 404"))
    }

    @Test
    fun failuresReportAsFixedWords() {
        assertEquals("usage_limit", ChatGPTAccount.failureKind(ChatGPTFailure.UsageLimit))
        assertEquals("rejected", ChatGPTAccount.failureKind(ChatGPTFailure.Rejected(401)))
        assertEquals("cancelled", ChatGPTAccount.failureKind(ChatGPTFailure.Cancelled))
    }
}
