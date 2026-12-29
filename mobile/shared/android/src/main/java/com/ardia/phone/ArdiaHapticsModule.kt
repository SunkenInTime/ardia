package com.ardia.phone

import android.os.Build
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.HapticFeedbackConstants
import android.view.View
import expo.modules.kotlin.AppContext
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import expo.modules.kotlin.sharedobjects.SharedObject

class ArdiaHapticsModule : Module() {
    private val voice by lazy { HapticVoice(appContext) }

    override fun definition() = ModuleDefinition {
        Name("ArdiaPhoneHaptics")

        Function("fire") { name: String, sentAt: Double?, via: String? ->
            strike(name, sentAt, via ?: "rn")
        }

        Function("prepare") { _: String -> }

        Function("voice") { voice }

        Class(HapticVoice::class) {
            Constructor { HapticVoice(appContext) }

            Function("fire") { _: HapticVoice, name: String, sentAt: Double?, via: String? ->
                strike(name, sentAt, via ?: "ui")
            }

            Function("prepare") { _: HapticVoice, _: String -> }
        }
    }

    private fun strike(name: String, sentAt: Double?, via: String) {
        val constant = HapticChoices.constantFor(name, Build.VERSION.SDK_INT) ?: return
        val view = appContext.currentActivity?.window?.decorView ?: return
        val calledOnMain = Looper.myLooper() == Looper.getMainLooper()
        if (calledOnMain) perform(view, name, constant, true, sentAt, via) else view.post { perform(view, name, constant, false, sentAt, via) }
    }

    private fun perform(view: View, name: String, constant: Int, calledOnMain: Boolean, sentAt: Double?, via: String) {
        view.performHapticFeedback(constant)
        if (!PhoneLab.isOn) return
        val lag = sentAt?.let { System.currentTimeMillis() - it } ?: -1.0
        Log.i("PAGELAB", "PAGELAB haptic $name via=$via main=${if (calledOnMain) 1 else 0} lag=${"%.1f".format(lag)}ms uptime=${SystemClock.uptimeMillis()}")
    }
}

class HapticVoice(appContext: AppContext) : SharedObject(appContext)

object HapticChoices {
    private const val SEGMENT_FREQUENT_TICK_LEVEL = 34
    private const val GESTURE_THRESHOLD_LEVEL = 34
    private const val CONFIRM_LEVEL = 30

    fun constantFor(event: String, sdk: Int): Int? = when (event) {
        "detent" -> if (sdk >= SEGMENT_FREQUENT_TICK_LEVEL) HapticFeedbackConstants.SEGMENT_FREQUENT_TICK else HapticFeedbackConstants.CLOCK_TICK
        "thresholdArm" -> when {
            sdk >= GESTURE_THRESHOLD_LEVEL -> HapticFeedbackConstants.GESTURE_THRESHOLD_ACTIVATE
            sdk >= CONFIRM_LEVEL -> HapticFeedbackConstants.CONTEXT_CLICK
            else -> HapticFeedbackConstants.VIRTUAL_KEY
        }
        "thresholdDisarm" -> if (sdk >= GESTURE_THRESHOLD_LEVEL) HapticFeedbackConstants.GESTURE_THRESHOLD_DEACTIVATE else HapticFeedbackConstants.CLOCK_TICK
        "land" -> if (sdk >= CONFIRM_LEVEL) HapticFeedbackConstants.GESTURE_END else HapticFeedbackConstants.VIRTUAL_KEY
        "lift" -> HapticFeedbackConstants.LONG_PRESS
        "success" -> if (sdk >= CONFIRM_LEVEL) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.VIRTUAL_KEY
        "warning", "error" -> if (sdk >= CONFIRM_LEVEL) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS
        else -> null
    }
}
