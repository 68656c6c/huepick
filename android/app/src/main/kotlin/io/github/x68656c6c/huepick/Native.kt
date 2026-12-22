package io.github.x68656c6c.huepick

import android.graphics.Bitmap
import java.nio.ByteBuffer

/** huepick's core, through android/bridge. Each call is described at its Rust side in `jni.rs`. */
object Native {
    init {
        System.loadLibrary("huepick_android")
    }

    /** `Described.parse` reads this. */
    external fun describe(rgb: Int): Array<String>?

    /**
     * Samples `picture` at (cx, cy), or over the rectangle from (ax, ay) when
     * `area`, and draws the card for it at the top left of `out`. Both must
     * be `ARGB_8888`. Returns: colour, the sampled x, y, width and height,
     * the card's width and height in `out`, the number of area rows, then a
     * colour and its share in thousandths for each. Empty when it could not.
     * The card marks the format `copy`, an index into the core's four, and is
     * drawn for `view`, as `filtered` counts them; the colour is
     * the picture's own whichever it is.
     */
    external fun card(picture: Bitmap, out: Bitmap, cx: Float, cy: Float, ax: Float, ay: Float, area: Boolean, u: Float, copy: Int, view: Int, dark: Boolean): IntArray?

    /**
     * Writes `picture` into `out`, which must be its size and `ARGB_8888`, as
     * a kind of colour vision sees it: 0 as it is, then protan, deutan,
     * tritan and greyscale. False when it could not.
     */
    external fun filtered(picture: Bitmap, out: Bitmap, view: Int): Boolean

    /** Width and height `out` needs at `u`, and the shadow margin inside it. */
    external fun cardExtent(u: Float): IntArray?

    /** background, surface, on_surface, on_surface_variant, primary, on_primary, outline. */
    external fun theme(dark: Boolean): IntArray?

    /** Puts seven colours in `theme`'s order in place of the built-in ones. */
    external fun setTheme(dark: Boolean, colours: IntArray)

    /** The file of the font the card is set in. Read only. */
    external fun font(): ByteBuffer?
}
