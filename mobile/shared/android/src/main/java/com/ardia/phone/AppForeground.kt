package com.ardia.phone

import android.app.Activity
import android.app.Application
import android.os.Bundle
import com.ardia.talk.TalkForeground

object AppForeground {
    val activities = TalkForeground()
    private var installed = false

    fun install(app: Application) {
        synchronized(this) {
            if (installed) return
            installed = true
        }
        app.registerActivityLifecycleCallbacks(object : Application.ActivityLifecycleCallbacks {
            override fun onActivityStarted(activity: Activity) = activities.started()
            override fun onActivityStopped(activity: Activity) = activities.stopped()
            override fun onActivityCreated(activity: Activity, state: Bundle?) {}
            override fun onActivityResumed(activity: Activity) {}
            override fun onActivityPaused(activity: Activity) {}
            override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) {}
            override fun onActivityDestroyed(activity: Activity) {}
        })
    }
}
