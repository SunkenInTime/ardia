package com.ardia.design

data class EyePose(val gazeX: Float, val gazeY: Float, val squint: Float, val brow: Float)

object IncognitoEyes {
    fun rest(rocks: Boolean): Float = if (rocks) 2f else 1.2f

    fun pose(time: Float): EyePose {
        fun eased(start: Float, end: Float): Float {
            val left = 1f - ((time - start) / (end - start)).coerceIn(0f, 1f)
            return 1f - left * left * left
        }
        val right = eased(0.35f, 0.49f) - eased(1f, 1.14f)
        return EyePose(
            gazeX = -1f + 2f * right + 1.1f * eased(1.5f, 1.66f),
            gazeY = right,
            squint = eased(1.55f, 1.75f),
            brow = eased(1.7f, 2f),
        )
    }

    const val OPEN =
        "M1.575 7.425C1.575 6.45 2.25 5.775 3.225 5.775H9.525C10.5 5.775 11.175 6.45 11.175 7.425V13.5A4.8 4.8 0 0 1 1.575 13.5ZM3 10.05a2.025 2.25 0 1 0 4.05 0a2.025 2.25 0 1 0-4.05 0Z" +
            "M12.825 7.425C12.825 6.45 13.5 5.775 14.475 5.775H20.775C21.75 5.775 22.425 6.45 22.425 7.425V13.5A4.8 4.8 0 0 1 12.825 13.5ZM14.25 10.05a2.025 2.25 0 1 0 4.05 0a2.025 2.25 0 1 0-4.05 0Z"
}
