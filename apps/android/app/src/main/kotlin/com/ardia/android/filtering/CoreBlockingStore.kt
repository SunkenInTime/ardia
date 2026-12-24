package com.ardia.android.filtering

import android.content.SharedPreferences
import com.ardia.android.core.CoreStore
import com.ardia.blocking.BlockingStore
import com.ardia.mobile.SettingKey
import com.ardia.mobile.SettingValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

internal class CoreBlockingStore(
    private val store: CoreStore,
    private val local: SharedPreferences,
    private val saving: CoroutineScope,
    private val persistWaiting: () -> Unit = store.settings::persistWaiting,
) : BlockingStore {
    private val lock = Any()
    private var latestSave = 0

    init {
        for ((key, mirrored) in coreTexts) held(key)?.let { setText(key, mirrored, it) }
    }

    override fun boolean(key: String): Boolean? {
        val mirrored = coreFlags[key] ?: return if (local.contains(key)) local.getBoolean(key, false) else null
        return (current(mirrored) as? SettingValue.Bool)?.v1
    }

    override fun setBoolean(key: String, value: Boolean) {
        val mirrored = coreFlags[key]
        if (mirrored == null) {
            local.edit().putBoolean(key, value).apply()
            return
        }
        if ((current(mirrored) as? SettingValue.Bool)?.v1 == value) return
        store.setFlag(mirrored, value)
    }

    override fun string(key: String): String? {
        val mirrored = coreTexts[key] ?: return local.getString(key, null)
        return held(key) ?: currentText(mirrored)
    }

    override fun setString(key: String, value: String) {
        val mirrored = coreTexts[key]
        if (mirrored == null) {
            local.edit().putString(key, value).apply()
            return
        }
        if (string(key) == value) return
        setText(key, mirrored, value)
    }

    private fun setText(key: String, mirrored: SettingKey, value: String) {
        val save = synchronized(lock) {
            val replacing = held(key) != null
            if (replacing) local.edit().putString(heldLocally(key), value).commit()
            store.setText(mirrored, value)
            val accepted = currentText(mirrored) == value
            if (accepted && !replacing) return
            if (!replacing) local.edit().putString(heldLocally(key), value).apply()
            if (!accepted) return
            ++latestSave
        }
        saving.launch { if (runCatching { persistWaiting() }.isSuccess) releaseSaved(save) }
    }

    private fun releaseSaved(save: Int) {
        synchronized(lock) {
            if (save != latestSave) return
            val saved = coreTexts.mapNotNull { (key, mirrored) -> held(key)?.takeIf { it == currentText(mirrored) }?.let { heldLocally(key) to it } }
            if (saved.isEmpty()) return
            val removal = local.edit()
            for ((name) in saved) removal.remove(name)
            if (removal.commit()) return
            val restored = local.edit()
            for ((name, value) in saved) restored.putString(name, value)
            restored.apply()
        }
    }

    private fun current(key: SettingKey): SettingValue? = runCatching { store.settings.get(key) }.getOrNull()

    private fun currentText(key: SettingKey): String? = (current(key) as? SettingValue.Text)?.v1

    private fun held(key: String): String? = local.getString(heldLocally(key), null)

    private fun heldLocally(key: String) = "$key.heldLocally"

    private companion object {
        val coreFlags = mapOf(
            "blocking.ads" to SettingKey.BLOCKING_ADS,
            "blocking.trackers" to SettingKey.BLOCKING_TRACKERS,
            "blocking.cookieBanners" to SettingKey.BLOCKING_COOKIE_BANNERS,
        )
        val coreTexts = mapOf(
            "blocking.exemptHosts" to SettingKey.BLOCKING_EXEMPT_HOSTS,
            "filters.selection" to SettingKey.FILTER_SELECTION,
            "filters.myFilters" to SettingKey.MY_FILTERS,
        )
    }
}
