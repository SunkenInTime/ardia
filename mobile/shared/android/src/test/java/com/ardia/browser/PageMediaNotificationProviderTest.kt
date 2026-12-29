package com.ardia.browser

import android.app.PendingIntent
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.os.Bundle
import android.os.Looper
import androidx.core.app.NotificationCompat
import androidx.core.graphics.drawable.IconCompat
import androidx.media3.common.util.BitmapLoader
import androidx.media3.session.CommandButton
import androidx.media3.session.MediaNotification
import androidx.media3.session.MediaSession
import com.google.common.collect.ImmutableList
import com.google.common.util.concurrent.SettableFuture
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31, 32])
class PageMediaNotificationProviderTest {
    private val sessions = ArrayList<MediaSession>()
    private val players = ArrayList<PageMediaPlayer>()
    private val context: android.app.Application get() = RuntimeEnvironment.getApplication()
    private val item = PageMediaSessionItem("page", false, true, true, "Track", "Artist", "https://img.example/art.png", 120_000, 4_000, 1f, 0.0, 1.0, false, false, playback = 1, frame = "frame123")

    @After
    fun reset() {
        sessions.forEach { it.release() }
        players.forEach { it.release() }
        PageMediaSessionHub.publish(null, 15)
        PageMediaSessionHub.foregroundAllowed = false
    }

    private fun session(image: SettableFuture<Bitmap>): MediaSession {
        PageMediaSessionHub.publish(item, 15)
        val player = PageMediaPlayer(Looper.getMainLooper()).also { players += it }
        val loader = object : BitmapLoader {
            override fun supportsMimeType(mimeType: String) = true
            override fun loadBitmap(uri: Uri) = image
            override fun decodeBitmap(data: ByteArray) = image
        }
        return MediaSession.Builder(context, player).setId("notification-test-${sessions.size}").setBitmapLoader(loader).build().also { sessions += it }
    }

    private val actions = object : MediaNotification.ActionFactory {
        private fun pending() = PendingIntent.getActivity(context, 0, Intent("com.ardia.test.MEDIA"), PendingIntent.FLAG_IMMUTABLE)
        override fun createMediaAction(session: MediaSession, icon: IconCompat, title: CharSequence, command: Int) = NotificationCompat.Action(icon, title, pending())
        override fun createCustomAction(session: MediaSession, icon: IconCompat, title: CharSequence, action: String, extras: Bundle) = NotificationCompat.Action(icon, title, pending())
        override fun createCustomActionFromCustomCommandButton(session: MediaSession, button: CommandButton) = NotificationCompat.Action(android.R.drawable.ic_media_play, "Play", pending())
        override fun createMediaActionPendingIntent(session: MediaSession, command: Long) = pending()
    }

    @Test
    fun delayedArtworkUsesTheGuardedRefreshAndStillAppearsForTheCurrentRegularPlayingItem() {
        val image = SettableFuture.create<Bitmap>()
        val session = session(image)
        var refreshes = 0
        var directUpdates = 0
        val provider = PageMediaNotificationProvider(context, { refreshes++ })
        provider.createNotification(session, ImmutableList.of(), actions) { directUpdates++ }
        image.set(Bitmap.createBitmap(8, 8, Bitmap.Config.ARGB_8888))
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(1, refreshes)
        assertEquals(0, directUpdates)
        val notification = provider.createNotification(session, ImmutableList.of(), actions) { directUpdates++ }
        assertNotNull(notification.notification.getLargeIcon())
    }

    @Test
    fun delayedArtworkAfterRollbackRetirementOrIncognitoCannotReenterTheOldNotification() {
        for (replacement in listOf(item.copy(playing = false, controlSuppressed = true), item.copy(playback = 2), item.copy(isPrivate = true))) {
            val image = SettableFuture.create<Bitmap>()
            val session = session(image)
            var refreshes = 0
            var directUpdates = 0
            val provider = PageMediaNotificationProvider(context, { refreshes++ })
            provider.createNotification(session, ImmutableList.of(), actions) { directUpdates++ }
            PageMediaSessionHub.publish(replacement, 15)
            image.set(Bitmap.createBitmap(8, 8, Bitmap.Config.ARGB_8888))
            shadowOf(Looper.getMainLooper()).idle()
            assertEquals(0, refreshes)
            assertEquals(0, directUpdates)
        }
    }

    @Test
    fun theActualServiceRejectsTheAndroid12PrePlayForegroundRequestForPausedAndPendingItems() {
        PageMediaSessionHub.publish(item.copy(playing = false, resumeUntil = 600_000, artworkUrl = null), 15)
        PageMediaSessionHub.foregroundAllowed = false
        val controller = Robolectric.buildService(PageMediaSessionService::class.java).create()
        val service = controller.get()
        try {
            val session = service.sessions.first()
            service.onUpdateNotification(session, true)
            shadowOf(Looper.getMainLooper()).idle()
            assertNull(shadowOf(service).lastForegroundNotification)
            PageMediaSessionHub.publish(item.copy(playing = false, controlPending = true, artworkUrl = null), 15)
            service.onUpdateNotification(session, true)
            shadowOf(Looper.getMainLooper()).idle()
            assertNull(shadowOf(service).lastForegroundNotification)
        } finally {
            controller.destroy()
        }
    }
}
