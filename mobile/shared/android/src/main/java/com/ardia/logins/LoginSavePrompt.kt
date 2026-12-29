package com.ardia.logins

import android.app.Activity
import android.content.res.Configuration
import androidx.activity.ComponentDialog
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.unit.dp
import com.ardia.browser.R

class LoginSavePrompt {
    private var shown: Pair<PageLoginSaves.Ask, ComponentDialog>? = null

    fun update(activity: Activity?, logins: PageLogins?, ask: PageLoginSaves.Ask?) {
        val current = shown
        if (current != null && current.first === ask) return
        shown = null
        current?.second?.let { dialog ->
            dialog.setOnDismissListener(null)
            runCatching { dialog.dismiss() }
        }
        if (ask == null || logins == null || activity == null) return
        val dialog = LoginSaveDialog.show(activity, ask) { answer -> logins.answerSave(ask, answer) } ?: return
        shown = ask to dialog
        logins.saveShown(ask)
    }
}

object LoginSaveDialog {
    fun show(activity: Activity, ask: PageLoginSaves.Ask, answered: (SaveAnswer) -> Unit): ComponentDialog? {
        if (activity.isFinishing || activity.isDestroyed) return null
        val dark = (activity.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES
        val dialog = ComponentDialog(activity)
        var done = false
        val answer = { choice: SaveAnswer ->
            if (!done) {
                done = true
                dialog.setOnDismissListener(null)
                runCatching { dialog.dismiss() }
                answered(choice)
            }
        }
        val update = ask.kind == SaveKind.UPDATE
        val title = activity.getString(if (update) R.string.ardia_logins_update_title else R.string.ardia_logins_save_title)
        val name = LoginOrigin.shown(ask.username).ifEmpty { activity.getString(R.string.ardia_logins_no_username) }
        val confirm = activity.getString(if (update) R.string.ardia_logins_update else R.string.ardia_logins_save)
        val notNow = activity.getString(R.string.ardia_logins_not_now)
        val never = activity.getString(R.string.ardia_logins_never)
        val view = ComposeView(activity).apply {
            setContent {
                MaterialTheme(colorScheme = if (dark) darkColorScheme() else lightColorScheme()) {
                    Surface(shape = RoundedCornerShape(28.dp), tonalElevation = 6.dp) {
                        Column(Modifier.padding(start = 24.dp, end = 24.dp, top = 24.dp, bottom = 12.dp)) {
                            Text(title, style = MaterialTheme.typography.headlineSmall)
                            Text(ask.origin, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 16.dp))
                            Text(name, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.padding(top = 4.dp))
                            Column(Modifier.fillMaxWidth().padding(top = 16.dp), horizontalAlignment = Alignment.End) {
                                TextButton(onClick = { answer(SaveAnswer.SAVE) }) { Text(confirm) }
                                TextButton(onClick = { answer(SaveAnswer.NOT_NOW) }) { Text(notNow) }
                                if (!update) TextButton(onClick = { answer(SaveAnswer.NEVER) }) { Text(never) }
                            }
                        }
                    }
                }
            }
        }
        dialog.setContentView(view)
        dialog.window?.setBackgroundDrawable(android.graphics.drawable.ColorDrawable(android.graphics.Color.TRANSPARENT))
        dialog.setOnDismissListener {
            if (!done) {
                done = true
                answered(SaveAnswer.NOT_NOW)
            }
        }
        return runCatching { dialog.show() }.map { dialog }.getOrNull()
    }
}
