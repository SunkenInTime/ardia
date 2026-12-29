package com.ardia.phone

import android.app.Activity
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import java.lang.ref.WeakReference

internal class HostVisibility(
    private val shown: () -> Unit,
    private val hidden: (leaving: Boolean) -> Unit,
    private val staying: (LifecycleOwner) -> Boolean = { HostTrips.awaitingResult || (it as? Activity)?.isChangingConfigurations == true },
) : DefaultLifecycleObserver {
    private var watched: WeakReference<LifecycleOwner>? = null

    val hostIsOffScreen: Boolean
        get() = watched?.get()?.let { !it.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED) } ?: false

    fun watch(owner: LifecycleOwner?) {
        val before = watched?.get()
        if (before === owner) return
        before?.lifecycle?.removeObserver(this)
        watched = owner?.let(::WeakReference)
        owner?.lifecycle?.addObserver(this)
        if (hostIsOffScreen) hidden(owner?.let { !staying(it) } ?: true)
    }

    override fun onStart(owner: LifecycleOwner) {
        if (watched?.get() === owner) shown()
    }

    override fun onStop(owner: LifecycleOwner) {
        if (watched?.get() === owner) hidden(!staying(owner))
    }
}
