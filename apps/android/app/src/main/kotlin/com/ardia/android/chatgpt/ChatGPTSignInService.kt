package com.ardia.android.chatgpt

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import com.ardia.android.R
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.withTimeoutOrNull

class ChatGPTSignInService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        runCatching { ServiceCompat.startForeground(this, NOTIFICATION_ID, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_SHORT_SERVICE) }
        waiting?.awake?.complete(Unit)
        return START_NOT_STICKY
    }

    override fun onTimeout(startId: Int) = stopWaiting()

    override fun onTimeout(startId: Int, fgsType: Int) = stopWaiting()

    private fun stopWaiting() {
        waiting?.tooLong?.complete(Unit)
        stopSelf()
    }

    private fun notification(): Notification {
        getSystemService(NotificationManager::class.java)?.createNotificationChannel(NotificationChannel(CHANNEL, "ChatGPT sign-in", NotificationManager.IMPORTANCE_LOW))
        val open = packageManager.getLaunchIntentForPackage(packageName)?.let { PendingIntent.getActivity(this, NOTIFICATION_ID, it, PendingIntent.FLAG_IMMUTABLE) }
        return NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_shortcut_search)
            .setContentTitle("Connecting ChatGPT")
            .setContentText("Finish signing in to go back to Ardia.")
            .setContentIntent(open)
            .setOngoing(true)
            .build()
    }

    private class Waiting {
        val awake = CompletableDeferred<Unit>()
        val tooLong = CompletableDeferred<Unit>()
    }

    companion object {
        private const val CHANNEL = "chatgpt-sign-in"
        private const val NOTIFICATION_ID = 17_073
        private const val STARTS_WITHIN_MILLIS = 2_000L

        @Volatile private var waiting: Waiting? = null

        internal suspend fun <T> keepingAwake(context: Context, wait: suspend (tooLong: Deferred<Unit>) -> T): T {
            val service = Intent(context, ChatGPTSignInService::class.java)
            val mine = Waiting().also { waiting = it }
            try {
                if (runCatching { context.startService(service) }.getOrNull() != null) withTimeoutOrNull(STARTS_WITHIN_MILLIS) { mine.awake.await() }
                return wait(mine.tooLong)
            } finally {
                if (waiting === mine) waiting = null
                context.stopService(service)
            }
        }
    }
}
