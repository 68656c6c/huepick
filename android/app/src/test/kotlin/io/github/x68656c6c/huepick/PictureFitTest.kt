package io.github.x68656c6c.huepick

import org.junit.Assert.assertEquals
import org.junit.Test

class PictureFitTest {
    @Test
    fun aPictureWithinTheCapKeepsItsSize() {
        assertEquals(4000 to 3000, Picture.fitted(4000, 3000))
        assertEquals(4096 to 4096, Picture.fitted(4096, 4096))
        assertEquals(1 to 1, Picture.fitted(1, 1))
    }

    @Test
    fun a200MegapixelPhotoComesDownToTheCapInItsShape() {
        assertEquals(4096 to 3072, Picture.fitted(16320, 12240))
        assertEquals(3072 to 4096, Picture.fitted(12240, 16320))
    }

    @Test
    fun aVeryLongStripKeepsAtLeastOnePixelAcross() {
        assertEquals(4096 to 1, Picture.fitted(100000, 3))
    }
}
