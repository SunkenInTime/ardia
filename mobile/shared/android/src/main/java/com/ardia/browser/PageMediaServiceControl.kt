package com.ardia.browser

import android.content.Context
import android.content.Intent
import android.util.Log

internal object PageMediaServiceControl {
    private const val TAG = "ArdiaMedia"

    fun order(context: Context, order: PageMediaServiceOrder) {
        if (order == PageMediaServiceOrder.Promote || order == PageMediaServiceOrder.Demote) {
            PageMediaSessionHub.promoteService()
            return
        }
        val intent = Intent(context, PageMediaSessionService::class.java)
        runCatching { if (order == PageMediaServiceOrder.Start) context.startService(intent) else context.stopService(intent) }
            .exceptionOrNull()?.let { Log.w(TAG, "media service $order refused: ${it.javaClass.simpleName}") }
    }
}
