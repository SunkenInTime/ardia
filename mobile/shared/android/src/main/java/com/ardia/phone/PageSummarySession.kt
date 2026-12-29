package com.ardia.phone

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.ardia.browser.ReadableContent
import com.ardia.research.PageSummaryDigest
import com.ardia.research.ResearchAnswer
import java.util.UUID
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

internal class PageSummarySession(
    val trigger: Trigger,
    val pageId: String,
    val document: Long,
    val isPrivate: Boolean,
    title: String,
    val url: String = "",
    private val provider: PageSummaryProvider,
    private val writing: PageSummaryWriting,
    private val read: suspend () -> ReadableContent,
    private val isCurrent: () -> Boolean,
) {
    enum class Trigger(val raw: String) {
        Pinch("pinch"),
        Menu("menu"),
    }

    sealed class Phase {
        data object Reading : Phase()
        data object Writing : Phase()
        data object Done : Phase()
        data class Interrupted(val message: String) : Phase()
        data class Failed(val message: String) : Phase()
    }

    val id: String = UUID.randomUUID().toString()
    var title: String by mutableStateOf(title)
        private set
    var phase: Phase by mutableStateOf<Phase>(Phase.Reading)
        private set
    var text: String by mutableStateOf("")
        private set
    var note: String? by mutableStateOf<String?>(null)
        private set
    var writer: PageSummaryWriting.Writer? by mutableStateOf(null)
        private set
    var chatGPTFellBack = false
        private set
    var geminiNanoMissing: String? = null
        private set
    var cloudConnected: Boolean by mutableStateOf(writing.isCloudConnected)
        private set
    var sentToCloud: Boolean by mutableStateOf(false)
        private set
    var onSettled: ((PageSummarySession) -> Unit)? = null

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var task: Job? = null
    private var content: ReadableContent? by mutableStateOf(null)
    private var writesWithChatGPT = false

    val outcome: String get() = if (phase is Phase.Failed || phase is Phase.Interrupted) "failed" else writer?.outcome ?: "failed"

    val usesChatGPT: Boolean get() = provider == PageSummaryProvider.ChatGPT

    val canUseChatGPTOnPrivate: Boolean
        get() = isPrivate && cloudConnected && content != null && writer !is PageSummaryWriting.Writer.ChatGPT

    fun shareText(): String {
        val cleaned = ResearchAnswer.blocks(text)
            .mapNotNull { block ->
                val line = when (block) {
                    is ResearchAnswer.Block.Heading -> ResearchAnswer.withoutCitations(block.text)
                    is ResearchAnswer.Block.Bullet -> "• ${ResearchAnswer.withoutCitations(block.text)}"
                    is ResearchAnswer.Block.Paragraph -> ResearchAnswer.withoutCitations(block.text)
                }.trim()
                line.takeIf { it.isNotEmpty() }
            }
            .joinToString("\n")
        return listOfNotNull(
            title.takeIf { it.isNotBlank() },
            cleaned.takeIf { it.isNotBlank() },
            url.takeIf { it.isNotBlank() },
        ).joinToString("\n\n")
    }

    fun start() {
        if (task != null) return
        val initialProvider = if (isPrivate) PageSummaryProvider.OnDevice else provider
        scope.launch { writing.prepare(initialProvider) }
        task = scope.launch { run() }
    }

    fun retry() {
        task?.cancel()
        task = null
        content = null
        text = ""
        note = null
        writer = null
        chatGPTFellBack = false
        phase = Phase.Reading
        start()
    }

    fun useChatGPTOnPrivate() {
        val extracted = content ?: return
        if (!cloudConnected) return
        task?.cancel()
        text = ""
        note = null
        writer = null
        chatGPTFellBack = false
        task = scope.launch { write(extracted, PageSummaryProvider.ChatGPT, null) }
    }

    fun cloudConnectivityChanged(connected: Boolean) {
        cloudConnected = connected
        if (!connected) chatGPTDisconnected()
    }

    fun cancel() {
        onSettled = null
        task?.cancel()
        task = null
        scope.cancel()
    }

    fun chatGPTDisconnected() {
        val extracted = content ?: return
        if (!writesWithChatGPT) return
        task?.cancel()
        writesWithChatGPT = false
        text = ""
        task = scope.launch { write(extracted, PageSummaryProvider.OnDevice, "ChatGPT was disconnected.") }
    }

    private suspend fun run() {
        val extracted = try {
            read()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            return fail("Couldn’t read this page.")
        }
        if (!isCurrent()) return
        if (extracted.title.isNotEmpty()) title = extracted.title
        if (!PageSummaryDigest.isSummarizable(extracted)) return fail("There isn’t enough text on this page to summarize.")
        content = extracted
        val initialProvider = if (isPrivate) PageSummaryProvider.OnDevice else provider
        write(extracted, initialProvider, null)
    }

    private suspend fun write(extracted: ReadableContent, using: PageSummaryProvider, reason: String?) {
        phase = Phase.Writing
        geminiNanoMissing = null
        writesWithChatGPT = using == PageSummaryProvider.ChatGPT
        if (writesWithChatGPT) sentToCloud = true
        var lastPartial = ""
        val result = try {
            writing.write(extracted, using, {
                if (isCurrent()) {
                    if (it.isNotBlank()) lastPartial = it
                    text = it
                }
            }, reason)
        } finally {
            writesWithChatGPT = false
        }
        if (!isCurrent()) return
        val written = when (result) {
            is PageSummaryWriting.Unwritten -> {
                geminiNanoMissing = result.geminiNanoMissing
                if (lastPartial.isNotBlank()) {
                    text = lastPartial
                    phase = Phase.Interrupted("Stopped before finishing, so this summary is incomplete.")
                    onSettled?.invoke(this)
                    return
                }
                return fail(result.message)
            }
            is PageSummaryWriting.Written -> result
        }
        if (written.text.isBlank()) return fail("Couldn’t summarize this page.")
        text = written.text
        writer = written.writer
        note = if (isPrivate && using == PageSummaryProvider.OnDevice) {
            if (sentToCloud) {
                "ChatGPT couldn’t finish, so Gemini Nano wrote this on your phone."
            } else {
                "This summary was written on your phone by Gemini Nano."
            }
        } else {
            written.note
        }
        chatGPTFellBack = written.chatGPTFellBack
        phase = Phase.Done
        onSettled?.invoke(this)
    }

    private fun fail(message: String) {
        if (!isCurrent()) return
        text = ""
        phase = Phase.Failed(message)
        onSettled?.invoke(this)
    }
}
