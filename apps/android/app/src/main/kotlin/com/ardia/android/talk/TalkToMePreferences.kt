package com.ardia.android.talk

import android.content.SharedPreferences
import com.ardia.android.core.CoreStore
import com.ardia.mobile.SettingKey
import com.ardia.mobile.SettingValue
import com.ardia.talk.TalkToMe
import com.ardia.talk.TalkVoiceFolder

internal class TalkToMePreferences(private val store: CoreStore, private val preferences: SharedPreferences) {
    init {
        val old = preferences.all
        fun carry(name: String, key: SettingKey, value: SettingValue?) {
            if (name !in old) return
            if (store.isExplicit(key)) {
                preferences.edit().remove(name).apply()
            } else if (value != null) {
                store.set(key, value)
            }
        }
        carry(TalkToMe.ON_KEY, SettingKey.TALK_TO_ME, (old[TalkToMe.ON_KEY] as? Boolean)?.let { SettingValue.Bool(it) })
        carry(TalkToMe.VOICE_KEY, SettingKey.TALK_TO_ME_VOICE, TalkVoiceFolder.voiceName(old[TalkToMe.VOICE_KEY] as? String)?.let { SettingValue.Text(it) })
        carry(
            TalkToMe.SPEED_KEY,
            SettingKey.TALK_TO_ME_SPEED,
            (old[TalkToMe.SPEED_KEY] as? String)?.toDoubleOrNull()?.takeIf { it in TalkToMe.SPEEDS }?.let { SettingValue.Number(it) },
        )
    }

    fun flag(key: String): Boolean = key == TalkToMe.ON_KEY && store.flag(SettingKey.TALK_TO_ME)

    fun text(key: String): String? = when (key) {
        TalkToMe.VOICE_KEY -> store.text(SettingKey.TALK_TO_ME_VOICE)
        TalkToMe.SPEED_KEY -> store.number(SettingKey.TALK_TO_ME_SPEED)?.toString()
        else -> null
    }

    fun save(key: String, value: Any) {
        if (key == TalkToMe.ON_KEY && value == false) preferences.edit().remove(key).apply()
        when (key) {
            TalkToMe.ON_KEY -> store.setFlag(SettingKey.TALK_TO_ME, value == true)
            TalkToMe.VOICE_KEY -> store.setText(SettingKey.TALK_TO_ME_VOICE, value.toString())
            TalkToMe.SPEED_KEY -> value.toString().toDoubleOrNull()?.let { store.setNumber(SettingKey.TALK_TO_ME_SPEED, it) }
        }
    }
}
