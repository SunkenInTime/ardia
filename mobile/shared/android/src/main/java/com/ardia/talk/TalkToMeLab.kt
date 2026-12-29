package com.ardia.talk

import com.ardia.research.ProximityScript
import java.net.URI

object TalkToMeLab {
    const val VOICE_URL = "ArdiaTalkToMeVoiceUrl"
    const val PROXIMITY = "ArdiaProximity"
    const val TURN_ON = "ArdiaTalkToMeOn"
    private const val MAX_URL = 2048

    var voiceUrl: String? = null
        private set
    var proximity: ProximityScript? = null
        private set
    var recordName: String? = null
        private set
    var turnOn = false
        private set

    fun note(arguments: Map<String, Any>) {
        (arguments[VOICE_URL] as? String)?.let { voiceUrl = labAddress(it) }
        (arguments[PROXIMITY] as? String)?.let { proximity = ProximityScript.parse(it) }
        (arguments[TalkLab.RECORD] as? String)?.takeIf { arguments[TalkLab.MODELS] == null }?.let { recordName = it }
        turnOn = turnOn || arguments[TURN_ON] == true || arguments[TURN_ON] == "true"
    }

    fun labAddress(text: String): String? {
        if (text.length > MAX_URL || text.any { it.code < 0x20 || it.code == 0x7f }) return null
        val uri = runCatching { URI(text) }.getOrNull() ?: return null
        if (uri.scheme != "http" && uri.scheme != "https") return null
        if (uri.host.isNullOrEmpty() || uri.rawUserInfo != null) return null
        return uri.toASCIIString()
    }
}
