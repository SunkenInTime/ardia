package com.ardia.browser

import android.content.Context
import android.os.Bundle
import androidx.media3.session.CommandButton
import androidx.media3.session.DefaultMediaNotificationProvider
import androidx.media3.session.MediaNotification
import androidx.media3.session.MediaSession
import com.google.common.collect.ImmutableList

internal class PageMediaNotificationProvider(
    context: Context,
    private val refresh: () -> Unit,
    private val current: () -> PageMediaSessionItem? = { PageMediaSessionHub.item },
) : MediaNotification.Provider {
    private val provider = DefaultMediaNotificationProvider(context)

    override fun createNotification(session: MediaSession, buttons: ImmutableList<CommandButton>, actionFactory: MediaNotification.ActionFactory, callback: MediaNotification.Provider.Callback): MediaNotification {
        val shown = current()
        val identity = shown?.let { PageMediaShown(it.pageId, it.frame, it.playback) }
        val artwork = shown?.artworkUrl
        return provider.createNotification(session, buttons, actionFactory) {
            val latest = current()
            if (identity != null && latest != null && !latest.controlSuppressed && !latest.controlPending && !latest.isPrivate && latest.artworkUrl == artwork && PageMediaShown(latest.pageId, latest.frame, latest.playback) == identity) refresh()
        }
    }

    override fun handleCustomCommand(session: MediaSession, action: String, extras: Bundle): Boolean = provider.handleCustomCommand(session, action, extras)
}
