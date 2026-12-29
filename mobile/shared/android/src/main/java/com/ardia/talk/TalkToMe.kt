package com.ardia.talk

import com.ardia.research.EarListening
import com.ardia.research.ListeningOutput
import com.ardia.research.SpokenAnswer
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

class TalkToMe(private val seams: Seams, private val download: TalkToMeVoice) {
    interface Speaker {
        var rate: Float
        val voice: String
        val isSpeaking: Boolean
        var onFinished: (() -> Unit)?
        var onProgress: ((Double) -> Unit)?
        var onFirstAudio: ((Long) -> Unit)?
        var onFailure: ((String) -> Unit)?
        fun play(blocks: List<String>)
        fun pause()
        fun resume()
        fun stop()
        fun close()
        fun route(output: ListeningOutput)
        fun setVoice(name: String, done: (Result<Unit>) -> Unit)
    }

    interface Seams {
        fun flag(key: String): Boolean
        fun text(key: String): String?
        fun save(key: String, value: Any)
        fun loadSpeaker(voice: String, done: (Result<Speaker>) -> Unit)
        fun route(output: ListeningOutput): Boolean
        fun releaseAudio()
        fun proximity(on: Boolean)
        fun dominantLanguage(text: String, done: (String?) -> Unit)
        fun count(name: String)
        fun log(line: String)
    }

    data class Settings(val on: Boolean, val voice: String, val speed: Double, val download: TalkToMeVoice.State, val sampling: String?)

    data class Bar(val session: String?, val shown: Boolean, val state: EarListening.State, val preparing: Boolean, val fraction: Double, val near: Boolean)

    private val _settings = MutableStateFlow(Settings(seams.flag(ON_KEY), savedVoice(), savedSpeed(), download.state, null))
    val settings: StateFlow<Settings> = _settings.asStateFlow()
    private val _bar = MutableStateFlow(Bar(null, false, EarListening.State.Waiting, false, 0.0, false))
    val bar: StateFlow<Bar> = _bar.asStateFlow()

    private var speaker: Speaker? = null
    private var loading: MutableList<(Result<Speaker>) -> Unit>? = null
    private var listening = EarListening()
    private var session: String? = null
    private var answer = ""
    private var blocks: List<String> = emptyList()
    private var readable = false
    private var request = 0
    private var reading = 0
    private var startedAtEar = false
    private var countedRead = false
    private var preparing = false
    private var fraction = 0.0
    private var sampling: String? = null
    private var declined: Pair<String, String>? = null
    private var sampleRequest = 0
    private var startWhenMissing = seams.flag(ON_KEY)

    init {
        download.listen { state ->
            when (state) {
                is TalkToMeVoice.State.Absent -> if (startWhenMissing && isOn) {
                    startWhenMissing = false
                    download.start()
                }
                is TalkToMeVoice.State.Ready, is TalkToMeVoice.State.Downloading -> startWhenMissing = false
                else -> Unit
            }
            publishSettings()
            publishBar()
        }
    }

    val isOn: Boolean get() = _settings.value.on
    val isReady: Boolean get() = download.isReady

    fun setOn(on: Boolean) {
        if (on == isOn) return
        seams.save(ON_KEY, on)
        _settings.value = _settings.value.copy(on = on)
        if (on) {
            startDownloadIfNeeded()
        } else {
            startWhenMissing = false
            close()
        }
    }

    fun setSpeed(speed: Double) {
        val chosen = SPEEDS.firstOrNull { it == speed } ?: return
        seams.save(SPEED_KEY, chosen.toString())
        speaker?.rate = chosen.toFloat()
        publishSettings(speed = chosen)
    }

    fun refresh() = download.refresh()

    fun startDownloadIfNeeded() {
        when (download.state) {
            is TalkToMeVoice.State.Absent, is TalkToMeVoice.State.Failed -> download.start()
            TalkToMeVoice.State.Checking -> startWhenMissing = true
            else -> Unit
        }
    }

    fun startDownload() = download.start()

    fun cancelDownload() {
        startWhenMissing = false
        download.cancel()
        setOn(false)
    }

    fun removeDownload() {
        startWhenMissing = false
        close()
        speaker?.close()
        speaker = null
        loading = null
        download.remove()
        setOn(false)
    }

    fun sample(name: String) {
        val chosen = TalkVoiceFolder.voiceName(name) ?: return
        if (!isReady) return
        stop()
        seams.save(VOICE_KEY, chosen)
        val asked = ++sampleRequest
        sampling = chosen
        publishSettings(voice = chosen)
        withSpeaker { result ->
            if (asked != sampleRequest) return@withSpeaker
            val made = result.getOrNull()
            if (made == null) {
                failedToLoad()
                return@withSpeaker endSample()
            }
            made.setVoice(chosen) { set ->
                if (asked != sampleRequest) return@setVoice
                if (set.isFailure || !seams.route(ListeningOutput.Speaker)) return@setVoice endSample()
                made.route(ListeningOutput.Speaker)
                made.play(listOf("Hi, I’m $chosen. I’ll read your Browse for Me answers aloud."))
            }
        }
    }

    fun watch(id: String, done: Boolean, text: String) {
        if (!isOn || !isReady || declined == id to text) return
        if (session != id) {
            close()
            session = id
            listening = EarListening()
            startedAtEar = false
            countedRead = false
            fraction = 0.0
            seams.proximity(true)
        }
        if (text != answer && answer.isNotEmpty()) {
            request += 1
            speaker?.stop()
            seams.releaseAudio()
            listening.reset()
            startedAtEar = false
            countedRead = false
            fraction = 0.0
            blocks = emptyList()
            answer = ""
            readable = false
        }
        if (!done || text == answer || text.isEmpty()) return publishBar()
        answer = text
        readable = false
        val asked = request
        val spoken = SpokenAnswer.text(text)
        seams.dominantLanguage(spoken) { language ->
            if (session != id || answer != text || request != asked) return@dominantLanguage
            if (!SpokenAnswer.isReadable(text) { language }) {
                declined = id to text
                return@dominantLanguage close()
            }
            readable = true
            blocks = SpokenAnswer.blocks(text)
            withSpeaker { }
            perform(listening.answerReady())
        }
        publishBar()
    }

    fun toggleSpeaker(id: String) {
        if (session != id) return
        perform(listening.toggleSpeaker())
    }

    fun proximityChanged(near: Boolean) {
        if (session == null) return
        perform(listening.proximity(near))
    }

    fun close(id: String) {
        if (session == id) close()
    }

    fun close() {
        request += 1
        if (session != null) seams.proximity(false)
        session = null
        listening = EarListening()
        blocks = emptyList()
        answer = ""
        readable = false
        fraction = 0.0
        preparing = false
        stop()
    }

    fun interrupted() {
        if (sampling != null) return stop()
        if (!listening.isPlaying) return
        speaker?.pause()
        listening.routeFailed()
        seams.releaseAudio()
        publishBar()
    }

    fun wentToBackground() {
        interrupted()
        if (session == null) return
        seams.proximity(false)
        perform(listening.proximity(false))
    }

    fun cameToForeground() {
        if (session != null && isOn && isReady) seams.proximity(true)
    }

    private fun stop() {
        sampleRequest += 1
        sampling = null
        speaker?.stop()
        if (listening.isPlaying) listening.routeFailed()
        seams.releaseAudio()
        publishSettings()
        publishBar()
    }

    private fun endSample() {
        sampling = null
        seams.releaseAudio()
        publishSettings()
    }

    private fun perform(command: EarListening.Command) {
        when (command) {
            EarListening.Command.None -> Unit
            is EarListening.Command.Start -> {
                startedAtEar = command.output == ListeningOutput.Earpiece
                speak()
            }
            is EarListening.Command.Resume -> {
                val made = speaker
                if (made == null || !made.isSpeaking) {
                    speak()
                } else if (seams.route(command.output)) {
                    made.route(command.output)
                    made.resume()
                } else {
                    listening.routeFailed()
                    seams.releaseAudio()
                }
            }
            is EarListening.Command.Reroute -> {
                if (seams.route(command.output)) {
                    speaker?.route(command.output)
                } else {
                    speaker?.pause()
                    listening.routeFailed()
                    seams.releaseAudio()
                }
            }
            EarListening.Command.Pause -> {
                speaker?.pause()
                seams.releaseAudio()
            }
        }
        publishBar()
    }

    private fun speak() {
        val id = session
        val asked = request
        val mine = ++reading
        val texts = blocks
        preparing = speaker == null
        publishBar()
        withSpeaker { result ->
            if (reading != mine) return@withSpeaker
            val made = result.getOrNull()
            preparing = false
            if (made == null) {
                if (session == id && request == asked) {
                    failedToLoad()
                    listening.routeFailed()
                    seams.releaseAudio()
                }
                return@withSpeaker publishBar()
            }
            val chosen = _settings.value.voice
            val play = play@{
                val output = listening.output
                if (reading != mine || request != asked || session != id || !listening.isPlaying || output == null) return@play publishBar()
                if (!seams.route(output)) {
                    listening.routeFailed()
                    seams.releaseAudio()
                    return@play publishBar()
                }
                made.route(output)
                made.play(texts)
                publishBar()
            }
            if (made.voice == chosen) play() else made.setVoice(chosen) { play() }
        }
    }

    private fun withSpeaker(done: (Result<Speaker>) -> Unit) {
        speaker?.let { return done(Result.success(it)) }
        loading?.let {
            it += done
            return
        }
        val waiting = mutableListOf(done)
        loading = waiting
        seams.loadSpeaker(_settings.value.voice) { result ->
            if (loading !== waiting) {
                result.getOrNull()?.close()
                return@loadSpeaker
            }
            loading = null
            result.getOrNull()?.let { configure(it) }
            speaker = result.getOrNull()
            waiting.forEach { it(result) }
        }
    }

    private fun configure(made: Speaker) {
        made.rate = _settings.value.speed.toFloat()
        made.onFinished = ::finishedSpeaking
        made.onProgress = { value ->
            if (sampling == null && session != null) {
                fraction = value
                publishBar()
            }
        }
        made.onFirstAudio = ::firstAudio
        made.onFailure = { message ->
            seams.log("TALKTOME failed: $message")
            seams.count("failed")
            stop()
        }
    }

    private fun firstAudio(waited: Long) {
        val output = if (sampling != null) "sample" else if (listening.output == ListeningOutput.Earpiece) "earpiece" else "speaker"
        seams.log("TALKTOME first audio after $waited ms ($output)")
        if (session == null || sampling != null || countedRead) return
        countedRead = true
        seams.count("answers_read")
        if (startedAtEar) seams.count("ear_listens")
    }

    private fun finishedSpeaking() {
        if (sampling != null) return endSample()
        if (session == null) return
        listening.finished()
        fraction = 1.0
        seams.releaseAudio()
        publishBar()
    }

    private fun failedToLoad() {
        seams.log("TALKTOME failed: the voice didn't load")
        seams.count("failed")
    }

    private fun publishSettings(voice: String = _settings.value.voice, speed: Double = _settings.value.speed) {
        _settings.value = Settings(isOn, voice, speed, download.state, sampling)
    }

    private fun publishBar() {
        val shown = session != null && isOn && isReady && readable
        _bar.value = Bar(session, shown, listening.state, preparing && listening.isPlaying, fraction, listening.isNear)
    }

    private fun savedVoice(): String = TalkVoiceFolder.voiceName(seams.text(VOICE_KEY)) ?: TalkSpeaker.DEFAULT_VOICE

    private fun savedSpeed(): Double = seams.text(SPEED_KEY)?.toDoubleOrNull()?.takeIf { it in SPEEDS } ?: 1.0

    companion object {
        const val ON_KEY = "ArdiaTalkToMeOn"
        const val VOICE_KEY = "ArdiaTalkToMeVoice"
        const val SPEED_KEY = "ArdiaTalkToMeSpeed"
        val SPEEDS = listOf(0.8, 0.9, 1.0, 1.1, 1.25, 1.5)
        fun line(state: EarListening.State): String = when (state) {
            EarListening.State.Waiting -> "Hold your phone to your ear to listen"
            is EarListening.State.Playing -> if (state.output == ListeningOutput.Earpiece) "Reading at your ear" else "Reading out loud"
            is EarListening.State.Paused -> if (state.output == ListeningOutput.Earpiece) "Paused. Hold it to your ear to keep listening" else "Paused"
            EarListening.State.Finished -> "Hold it to your ear to hear it again"
        }

        val ACCENTS = mapOf("Harper" to "American", "Juniper" to "American", "Miles" to "American", "Preston" to "American", "Maeve" to "British", "Hugh" to "British")
    }
}
