package io.github.x68656c6c.huepick

import java.io.File

/** One picked colour: 0xRRGGBB, when (milliseconds), and whether it was the average of an area. */
data class Pick(val rgb: Int, val at: Long, val area: Boolean)

/**
 * The colours picked so far, in a file: a line each, `at rrggbb p|a`. A line
 * that does not read is passed over, so one bad write cannot lose the rest.
 */
class History(private val file: File) {
    private var picks: MutableList<Pick> = load()

    /** Newest first. */
    fun all(): List<Pick> = picks.toList()

    fun add(p: Pick) {
        picks = load()
        picks.add(0, p.copy(rgb = p.rgb and 0xffffff))
        if (picks.size > MAX) picks = picks.subList(0, MAX).toMutableList()
        save()
    }

    fun remove(p: Pick) {
        picks = load()
        if (picks.remove(p)) save()
    }

    fun clear() {
        picks.clear()
        save()
    }

    /** What the file holds now: read before every change, so that nothing another screen of the app wrote is lost. */
    private fun load(): MutableList<Pick> {
        val lines = try {
            file.readLines()
        } catch (_: Exception) {
            return mutableListOf()
        }
        return lines.mapNotNull(::parse).sortedByDescending { it.at }.toMutableList()
    }

    /** Written beside the file and moved over it, so a write cut short leaves the old list. */
    private fun save() {
        try {
            file.parentFile?.mkdirs()
            val next = File(file.path + ".new")
            val text = picks.joinToString("") { "${it.at} ${"%06x".format(it.rgb)} ${if (it.area) "a" else "p"}\n" }
            java.io.FileOutputStream(next).use {
                it.write(text.toByteArray())
                // on the disk before it takes the old file's place, or a power cut could leave neither
                it.fd.sync()
            }
            if (!next.renameTo(file)) {
                file.delete()
                next.renameTo(file)
            }
        } catch (_: Exception) {
            // a full disk loses this pick from the list, not the app
        }
    }

    companion object {
        const val MAX = 500

        fun parse(line: String): Pick? {
            val parts = line.trim().split(' ')
            if (parts.size != 3 || parts[1].length != 6) return null
            val at = parts[0].toLongOrNull() ?: return null
            val rgb = parts[1].toIntOrNull(16) ?: return null
            val area = when (parts[2]) {
                "a" -> true
                "p" -> false
                else -> return null
            }
            return Pick(rgb, at, area)
        }
    }
}
