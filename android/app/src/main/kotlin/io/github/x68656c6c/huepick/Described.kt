package io.github.x68656c6c.huepick

/** A colour in words, as the core gives it: see `Picker::describe` in android/bridge. */
data class Described(
    val name: String,
    val description: String,
    /** A label and the value to paste, for each format the desktop copies. */
    val formats: List<Pair<String, String>>,
    val visions: List<Vision>,
) {
    /** How one kind of colour vision sees the colour. */
    data class Vision(val label: String, val hex: String, val name: String)

    companion object {
        const val FORMATS = 4
        const val VISIONS = 4

        /** Null when the list is not the shape the bridge writes. */
        fun parse(flat: Array<String>?): Described? {
            if (flat == null || flat.size != 2 + 2 * FORMATS + 3 * VISIONS) return null
            val formats = (0 until FORMATS).map { flat[2 + 2 * it] to flat[3 + 2 * it] }
            val at = 2 + 2 * FORMATS
            val visions = (0 until VISIONS).map { Vision(flat[at + 3 * it], flat[at + 3 * it + 1], flat[at + 3 * it + 2]) }
            return Described(flat[0], flat[1], formats, visions)
        }
    }
}
