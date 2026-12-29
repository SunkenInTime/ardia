package com.ardia.android.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.unit.dp
import com.ardia.android.browse.Browser
import com.ardia.design.ArdiaSymbols
import com.ardia.mobile.SettingKey

internal object IncognitoWords {
    const val title = "Incognito"
    const val subtitle = "Pages you open in Incognito aren’t saved in your history."
    const val rockMode = "Rock Mode"
    const val rockModeDetail = "The eyes raise an eyebrow when you go Incognito"
}

@Composable
internal fun IncognitoPane(browser: Browser) {
    SettingsHero(IncognitoWords.title, IncognitoWords.subtitle) {
        IncognitoMark(88.dp, MaterialTheme.colorScheme.onSurface, glances = true)
    }
    SettingsGroup {
        item {
            SettingsToggleRow(
                IncognitoWords.rockMode,
                LocalIncognitoRockMode.current,
                detail = IncognitoWords.rockModeDetail,
                leading = { SettingsIconBadge(ArdiaSymbols.eyes, SettingsBadgeTints.purple) },
            ) { browser.store.setFlag(SettingKey.INCOGNITO_ROCK_MODE, it) }
        }
    }
}
