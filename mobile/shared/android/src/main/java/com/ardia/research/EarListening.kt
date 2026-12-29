package com.ardia.research

enum class ListeningOutput { Earpiece, Speaker }

class EarListening {
    sealed interface State {
        data object Waiting : State
        data class Playing(val output: ListeningOutput) : State
        data class Paused(val output: ListeningOutput) : State
        data object Finished : State
    }

    sealed interface Command {
        data class Start(val output: ListeningOutput) : Command
        data class Resume(val output: ListeningOutput) : Command
        data class Reroute(val output: ListeningOutput) : Command
        data object Pause : Command
        data object None : Command
    }

    var state: State = State.Waiting
        private set
    var isReady = false
        private set
    var isNear = false
        private set

    val isPlaying: Boolean get() = state is State.Playing

    val output: ListeningOutput?
        get() = when (val current = state) {
            is State.Playing -> current.output
            is State.Paused -> current.output
            State.Waiting, State.Finished -> null
        }

    fun answerReady(): Command {
        if (isReady) return Command.None
        isReady = true
        if (!isNear) return Command.None
        state = State.Playing(ListeningOutput.Earpiece)
        return Command.Start(ListeningOutput.Earpiece)
    }

    fun proximity(isNear: Boolean): Command {
        if (isNear == this.isNear) return Command.None
        this.isNear = isNear
        if (!isReady) return Command.None
        if (isNear) {
            return when (state) {
                State.Waiting, State.Finished -> {
                    state = State.Playing(ListeningOutput.Earpiece)
                    Command.Start(ListeningOutput.Earpiece)
                }
                is State.Paused -> {
                    state = State.Playing(ListeningOutput.Earpiece)
                    Command.Resume(ListeningOutput.Earpiece)
                }
                State.Playing(ListeningOutput.Speaker) -> {
                    state = State.Playing(ListeningOutput.Earpiece)
                    Command.Reroute(ListeningOutput.Earpiece)
                }
                else -> Command.None
            }
        }
        if (state != State.Playing(ListeningOutput.Earpiece)) return Command.None
        state = State.Paused(ListeningOutput.Earpiece)
        return Command.Pause
    }

    fun toggleSpeaker(): Command {
        if (!isReady) return Command.None
        return when (state) {
            State.Waiting, State.Finished -> {
                state = State.Playing(ListeningOutput.Speaker)
                Command.Start(ListeningOutput.Speaker)
            }
            is State.Paused -> {
                state = State.Playing(ListeningOutput.Speaker)
                Command.Resume(ListeningOutput.Speaker)
            }
            State.Playing(ListeningOutput.Earpiece) -> {
                state = State.Playing(ListeningOutput.Speaker)
                Command.Reroute(ListeningOutput.Speaker)
            }
            else -> {
                state = State.Paused(ListeningOutput.Speaker)
                Command.Pause
            }
        }
    }

    fun finished() {
        state = State.Finished
    }

    fun routeFailed() {
        val current = state
        if (current is State.Playing) state = State.Paused(current.output)
    }

    fun reset() {
        state = State.Waiting
        isReady = false
    }
}

data class ProximityScript(val steps: List<Step>) {
    data class Step(val after: Double, val isNear: Boolean)

    companion object {
        fun parse(text: String): ProximityScript? {
            val steps = text.split(',').map { it.trim() }.filter { it.isNotEmpty() }.mapNotNull(::step)
            if (steps.isEmpty()) return null
            return ProximityScript(steps.sortedBy { it.after })
        }

        internal fun step(text: String): Step? {
            val parts = text.split(':', limit = 2).map { it.trim().lowercase() }
            if (parts.size != 2) return null
            val after = parts[0].toDoubleOrNull() ?: return null
            if (!(after >= 0)) return null
            return when (parts[1]) {
                "near", "ear", "1", "true", "yes" -> Step(after, true)
                "far", "away", "0", "false", "no" -> Step(after, false)
                else -> null
            }
        }
    }
}
