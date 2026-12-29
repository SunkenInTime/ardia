package com.ardia.talk

import java.io.File
import java.nio.file.Files
import java.nio.file.LinkOption
import java.util.Locale

internal class TalkLabSessions(private val now: () -> Long, private val report: (String) -> Unit) {
    interface Speaker {
        fun record(file: File): Result<Unit>
        fun finishRecording(): Result<Unit>
        fun close()
    }

    class Outputs(val recording: File, val blockLog: File)

    inner class Session internal constructor(val id: Int, private val outputs: Outputs?) {
        private var speaker: Speaker? = null
        private var recording = false
        private var ended = false
        private var began = 0L
        private val blocks = StringBuilder()

        val isLive: Boolean get() = !ended && current === this

        fun attach(loaded: Speaker): Boolean {
            if (!isLive) {
                loaded.close()
                return false
            }
            speaker = loaded
            began = now()
            outputs?.let { out ->
                loaded.record(out.recording)
                    .onSuccess { recording = true }
                    .onFailure { report("recording failed: ${it.message}") }
            }
            return true
        }

        fun noteBlock(index: Int, text: String) {
            if (!ended) blocks.append("%.3f\t%d\t%s\n".format(Locale.ROOT, (now() - began) / 1000.0, index, text))
        }

        fun elapsed(): Long = now() - began

        fun end() {
            if (ended) return
            ended = true
            if (current === this) current = null
            val closing = speaker
            speaker = null
            val written = outputs
            if (recording && written != null) {
                closing?.finishRecording()?.onFailure { report("recording failed: ${it.message}") }
                runCatching { written.blockLog.writeText(blocks.toString()) }.onFailure { report("block log failed: ${it.message}") }
            }
            closing?.close()
        }
    }

    private var count = 0
    var current: Session? = null
        private set

    fun begin(outputs: Outputs?): Session {
        current?.let {
            report("lab: a newer launch replaces session ${it.id}")
            it.end()
        }
        return Session(++count, outputs).also { current = it }
    }

    companion object {
        const val FOLDER = "talk-lab"
        private val NAME = Regex("[A-Za-z0-9_-][A-Za-z0-9._-]{0,99}\\.wav")

        fun outputs(name: String, folder: File): Outputs? {
            if (!NAME.matches(name) || !ownFolder(folder)) return null
            val recording = File(folder, name)
            val blockLog = File(folder, "$name.txt")
            if (!absentOrPlainFile(recording) || !absentOrPlainFile(blockLog)) return null
            return Outputs(recording, blockLog).takeIf { !sameFile(recording, blockLog) }
        }

        private fun ownFolder(folder: File): Boolean =
            runCatching {
                val path = folder.toPath()
                if (!Files.exists(path, LinkOption.NOFOLLOW_LINKS)) Files.createDirectories(path)
                Files.isDirectory(path, LinkOption.NOFOLLOW_LINKS)
            }.getOrDefault(false)

        private fun absentOrPlainFile(file: File): Boolean {
            val path = file.toPath()
            return !Files.exists(path, LinkOption.NOFOLLOW_LINKS) || Files.isRegularFile(path, LinkOption.NOFOLLOW_LINKS)
        }

        private fun sameFile(one: File, other: File): Boolean =
            one.exists() && other.exists() && runCatching { Files.isSameFile(one.toPath(), other.toPath()) }.getOrDefault(true)
    }
}
