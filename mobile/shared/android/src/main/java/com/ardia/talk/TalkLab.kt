package com.ardia.talk

import android.app.Activity
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import com.ardia.phone.LaunchExtras
import java.io.File
import java.util.Locale

object TalkLab {
    const val MODELS = "ArdiaTalkToMeModels"
    const val SAY = "ArdiaTalkToMeSay"
    const val RECORD = "ArdiaTalkToMeRecord"
    const val VOICE = "ArdiaTalkToMeVoice"
    const val SPEED = "ArdiaTalkToMeSpeed"
    const val WARM_UP = "ArdiaTalkToMeWarmUp"
    const val STOP_AFTER = "ArdiaTalkToMeStopAfter"
    const val SWITCH_VOICE = "ArdiaTalkToMeSwitchVoice"
    const val SWITCH_AFTER = "ArdiaTalkToMeSwitchAfter"
    const val PAUSE_AFTER = "ArdiaTalkToMePauseAfter"
    const val PAUSE_FOR = "ArdiaTalkToMePauseFor"
    const val BLOCK_SEPARATOR = " | "
    const val STORE = "talk-to-me"
    private const val TAG = "TALKTOME"
    private const val SAMPLE = "Hello from Ardia. This is Talk to Me, reading on this phone."

    private class Launch(
        val models: File,
        val roots: List<File>,
        val store: File,
        val texts: List<String>,
        val outputs: TalkLabSessions.Outputs?,
        val voice: String?,
        val warmUp: Boolean,
        val speed: Float?,
        val stopAfter: Double?,
        val switchTo: Pair<String, Double>?,
        val pause: Pair<Double, Double>?,
    )

    private val main = Handler(Looper.getMainLooper())
    private val sessions = TalkLabSessions(now = { SystemClock.elapsedRealtime() }, report = { Log.i(TAG, "TALKTOME $it") })

    fun startIfAsked(activity: Activity) {
        TalkToMeLab.note(LaunchExtras.arguments(LaunchExtras.of(activity.intent)))
        val launch = launchOf(activity) ?: return
        Log.i(TAG, "TALKTOME lab: engine ${Phonon.problem ?: "present"}")
        val session = sessions.begin(launch.outputs)
        Thread({
            val started = SystemClock.elapsedRealtime()
            val folder = runCatching { TalkVoiceFolder.installFrom(launch.models, launch.roots, launch.store) }
            main.post {
                folder.onFailure {
                    if (session.isLive) Log.i(TAG, "TALKTOME failed: ${it.message}")
                    session.end()
                }
                folder.onSuccess { lease ->
                    if (!session.isLive) {
                        lease.close()
                        return@post
                    }
                    Log.i(TAG, "TALKTOME voice ${if (lease.copied) "copied and checked" else "already staged"} after ${SystemClock.elapsedRealtime() - started} ms")
                    runCatching { load(session, launch, lease) }.onFailure {
                        lease.close()
                        Log.i(TAG, "TALKTOME failed: ${it.message}")
                        session.end()
                    }
                }
            }
        }, "talk-lab-${session.id}").start()
    }

    private fun launchOf(activity: Activity): Launch? {
        val arguments = LaunchExtras.arguments(LaunchExtras.of(activity.intent))
        val models = (arguments[MODELS] as? String)?.takeIf { it.isNotBlank() } ?: return null
        val roots = listOfNotNull(activity.filesDir, activity.getExternalFilesDir(null))
        val texts = ((arguments[SAY] as? String) ?: SAMPLE).split(BLOCK_SEPARATOR).filter { it.isNotBlank() }
        if (texts.isEmpty()) {
            Log.i(TAG, "TALKTOME failed: nothing to say")
            return null
        }
        val recordName = (arguments[RECORD] as? String)?.takeIf { it.isNotBlank() }
        val labFolder = activity.getExternalFilesDir(null)?.let { File(it, TalkLabSessions.FOLDER) }
        val outputs = if (recordName == null || labFolder == null) null else TalkLabSessions.outputs(recordName, labFolder)
        when {
            recordName == null -> Unit
            labFolder == null -> Log.i(TAG, "TALKTOME recording refused: this phone has no external files folder to write it to")
            outputs == null -> Log.i(TAG, "TALKTOME recording refused: give a plain file name ending in .wav; it is written to ${labFolder.path}")
        }
        val switchAfter = number(arguments[SWITCH_AFTER])
        return Launch(
            models = File(models),
            roots = roots,
            store = File(activity.filesDir, STORE),
            texts = texts,
            outputs = outputs,
            voice = arguments[VOICE] as? String,
            warmUp = arguments[WARM_UP] != false && arguments[WARM_UP] != "false",
            speed = number(arguments[SPEED])?.toFloat(),
            stopAfter = number(arguments[STOP_AFTER]),
            switchTo = (arguments[SWITCH_VOICE] as? String)?.let { name -> name to (switchAfter ?: 0.0) },
            pause = number(arguments[PAUSE_AFTER])?.let { after -> after to (number(arguments[PAUSE_FOR]) ?: 1.0) },
        )
    }

    private fun load(session: TalkLabSessions.Session, launch: Launch, lease: TalkVoiceFolder.Lease) {
        val started = SystemClock.elapsedRealtime()
        TalkSpeaker.load(lease.folder, launch.voice, launch.warmUp) { result ->
            lease.close()
            result.onFailure {
                if (session.isLive) Log.i(TAG, "TALKTOME failed: ${it.message}")
                session.end()
            }
            result.onSuccess { loaded ->
                val attached = session.attach(object : TalkLabSessions.Speaker {
                    override fun record(file: File) = loaded.record(file)
                    override fun finishRecording() = loaded.finishRecording()
                    override fun close() = loaded.close()
                })
                if (!attached) {
                    Log.i(TAG, "TALKTOME lab: session ${session.id} loaded after a newer launch, dropped")
                    return@onSuccess
                }
                Log.i(TAG, "TALKTOME loaded after ${SystemClock.elapsedRealtime() - started} ms (warm-up ${if (launch.warmUp) "on" else "off"}, voice ${loaded.voice}, voices ${loaded.voices.joinToString(",")})")
                speak(session, launch, loaded)
            }
        }
    }

    private fun speak(session: TalkLabSessions.Session, launch: Launch, loaded: TalkSpeaker) {
        launch.speed?.let { loaded.rate = it }
        loaded.onRecordingFailed = { Log.i(TAG, "TALKTOME recording failed: ${it.message}") }
        loaded.onFirstAudio = { waited -> Log.i(TAG, "TALKTOME first audio after $waited ms (speaker, rate ${loaded.rate})") }
        loaded.onUtterance = { index, text ->
            Log.i(TAG, "TALKTOME utterance: $index")
            session.noteBlock(index, text)
        }
        loaded.onProgress = { fraction -> Log.i(TAG, "TALKTOME progress %.2f".format(Locale.ROOT, fraction)) }
        loaded.onFailure = { message ->
            Log.i(TAG, "TALKTOME failed: $message")
            session.end()
        }
        loaded.onStopped = { waited -> Log.i(TAG, "TALKTOME stopped, generation returned after $waited ms") }
        loaded.onFinished = {
            Log.i(TAG, "TALKTOME finished after ${session.elapsed()} ms")
            session.end()
        }
        loaded.play(launch.texts)
        launch.switchTo?.let { (name, seconds) ->
            main.postDelayed({
                if (!session.isLive) return@postDelayed
                val askedSwitch = SystemClock.elapsedRealtime()
                Log.i(TAG, "TALKTOME voice change to $name asked at block ${loaded.currentBlock}")
                loaded.setVoice(name) { result ->
                    Log.i(TAG, "TALKTOME voice change to $name ${if (result.isSuccess) "applied" else "failed: ${result.exceptionOrNull()?.message}"} after ${SystemClock.elapsedRealtime() - askedSwitch} ms")
                }
            }, (seconds * 1000).toLong())
        }
        launch.pause?.let { (after, length) ->
            main.postDelayed({
                if (!session.isLive || !loaded.isSpeaking) return@postDelayed
                Log.i(TAG, "TALKTOME pausing for $length s at block ${loaded.currentBlock}")
                loaded.pause()
                main.postDelayed({
                    if (!session.isLive) return@postDelayed
                    Log.i(TAG, "TALKTOME resuming at block ${loaded.currentBlock}")
                    loaded.resume()
                }, (length * 1000).toLong())
            }, (after * 1000).toLong())
        }
        launch.stopAfter?.let { seconds ->
            main.postDelayed({
                if (!session.isLive || !loaded.isSpeaking) return@postDelayed
                Log.i(TAG, "TALKTOME stopping after $seconds s")
                loaded.stop()
                session.end()
            }, (seconds * 1000).toLong())
        }
    }

    private fun number(value: Any?): Double? = (value as? Number)?.toDouble() ?: (value as? String)?.toDoubleOrNull()
}
