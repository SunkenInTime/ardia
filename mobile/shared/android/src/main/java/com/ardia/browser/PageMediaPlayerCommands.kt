package com.ardia.browser

import androidx.media3.common.Player

object PageMediaPlayerCommands {
    fun of(view: PageMediaSessionView?): Set<Int> {
        val commands = linkedSetOf(Player.COMMAND_RELEASE)
        if (view == null) return commands
        commands += listOf(Player.COMMAND_GET_CURRENT_MEDIA_ITEM, Player.COMMAND_GET_METADATA, Player.COMMAND_STOP)
        if (view.canResume) commands += Player.COMMAND_PLAY_PAUSE
        if (!view.playing) return commands
        commands += Player.COMMAND_PLAY_PAUSE
        if (view.bare) return commands
        commands += listOf(Player.COMMAND_SEEK_BACK, Player.COMMAND_SEEK_FORWARD)
        if (view.canNext) commands += Player.COMMAND_SEEK_TO_NEXT
        if (view.canPrevious) commands += Player.COMMAND_SEEK_TO_PREVIOUS
        return commands
    }
}
