package com.ardia.phone

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.ardia.design.ArdiaSymbols
import com.ardia.design.ArdiaType
import com.ardia.design.Palette
import com.ardia.design.Radius
import com.ardia.design.Spacing
import com.ardia.design.SystemPalette
import com.ardia.design.weight
import com.ardia.research.EarListening
import com.ardia.research.ListeningOutput
import com.ardia.talk.TalkToMe
import com.ardia.talk.TalkToMeVoice

@Composable
internal fun WatchesTalkToMe(session: ResearchSession, talk: TalkToMe) {
    val settings by talk.settings.collectAsState()
    val ready = settings.download is TalkToMeVoice.State.Ready
    LaunchedEffect(session.id, session.phase, session.answer, settings.on, ready) {
        talk.watch(session.id, session.phase is ResearchSession.Phase.Done, session.answer)
    }
}

@Composable
internal fun ListenBar(session: ResearchSession, talk: TalkToMe, modifier: Modifier = Modifier) {
    val bar by talk.bar.collectAsState()
    if (!bar.shown || bar.session != session.id) return
    val state = bar.state
    val output = (state as? EarListening.State.Playing)?.output ?: (state as? EarListening.State.Paused)?.output
    val aloud = state == EarListening.State.Playing(ListeningOutput.Speaker)
    val fraction by animateFloatAsState(bar.fraction.toFloat().coerceIn(0f, 1f), tween(250, easing = LinearEasing), label = "listened")
    val shape = RoundedCornerShape(Radius.field)
    Box(modifier.fillMaxWidth().widthIn(max = 680.dp).clip(shape).background(SystemPalette.secondaryBackground.current, shape)) {
        FillBehind(fraction)
        Row(
            Modifier.fillMaxWidth().padding(start = Spacing.page, end = Spacing.hairline).padding(vertical = Spacing.hairline),
            horizontalArrangement = Arrangement.spacedBy(Spacing.small),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(if (output == ListeningOutput.Earpiece) ArdiaSymbols.earFill else ArdiaSymbols.ear, null, Modifier.size(24.dp), tint = SystemPalette.label.current)
            Text(
                TalkToMe.line(state),
                style = ArdiaType.subheadline.weight(FontWeight.Medium),
                color = SystemPalette.label.current,
                maxLines = 2,
                modifier = Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite },
            )
            Box(
                Modifier
                    .size(44.dp)
                    .clip(CircleShape)
                    .clickable { talk.toggleSpeaker(session.id) }
                    .semantics {
                        role = Role.Button
                        contentDescription = if (aloud) "Pause" else "Play Out Loud"
                    },
                contentAlignment = Alignment.Center,
            ) {
                if (bar.preparing) {
                    CircularProgressIndicator(Modifier.size(20.dp), color = SystemPalette.secondaryLabel.current, strokeWidth = 2.dp)
                } else {
                    Icon(if (aloud) ArdiaSymbols.pauseFill else ArdiaSymbols.speakerWave2Fill, null, Modifier.size(22.dp), tint = Palette.formAccent.current)
                }
            }
        }
    }
}

@Composable
private fun BoxScope.FillBehind(fraction: Float) {
    Box(Modifier.matchParentSize()) {
        Box(Modifier.fillMaxHeight().fillMaxWidth(fraction).background(Palette.formAccent.current.copy(alpha = 0.18f)))
    }
}
