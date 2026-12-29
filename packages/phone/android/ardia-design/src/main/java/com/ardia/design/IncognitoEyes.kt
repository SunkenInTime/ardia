package com.ardia.design

data class EyeGaze(val x: Float, val y: Float)

object IncognitoEyes {
    const val MILLIS = 1200

    fun gaze(progress: Float): EyeGaze {
        val time = progress * MILLIS / 1000f
        fun eased(start: Float, end: Float): Float {
            val left = 1f - ((time - start) / (end - start)).coerceIn(0f, 1f)
            return 1f - left * left * left
        }
        val right = eased(0.35f, 0.49f) - eased(1f, 1.14f)
        return EyeGaze(x = -1f + 2f * right, y = right)
    }

    const val OPEN =
        "M1.575 7.425C1.575 6.45 2.25 5.775 3.225 5.775H9.525C10.5 5.775 11.175 6.45 11.175 7.425V13.5A4.8 4.8 0 0 1 1.575 13.5ZM3 10.05a2.025 2.25 0 1 0 4.05 0a2.025 2.25 0 1 0-4.05 0Z" +
            "M12.825 7.425C12.825 6.45 13.5 5.775 14.475 5.775H20.775C21.75 5.775 22.425 6.45 22.425 7.425V13.5A4.8 4.8 0 0 1 12.825 13.5ZM14.25 10.05a2.025 2.25 0 1 0 4.05 0a2.025 2.25 0 1 0-4.05 0Z"
}
