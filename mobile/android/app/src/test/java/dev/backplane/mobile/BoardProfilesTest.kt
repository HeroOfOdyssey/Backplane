package dev.backplane.mobile

import org.junit.Assert.*
import org.junit.Test

class BoardProfilesTest {
    @Test fun presetsAndRecovery() {
        val p = BoardProfiles.decode(null)
        assertEquals(0x091523, p.colors(true)[24])
        assertEquals(0x086aaf, p.colors(false, 1)[5])
        assertArrayEquals(AeTheme.look(true, "0|"), p.colors(true, 2))
        assertArrayEquals(AeTheme.look(false, "0|"), p.colors(false, 2))
        assertEquals(p, BoardProfiles.decode("""{"selected":5,"custom":[]}"""))
        assertEquals(p, BoardProfiles.decode("broken"))
    }

    @Test fun saveAndSwitch() {
        val names = listOf("Midnight", "Porcelain", "Classic")
        val draft = BoardProfiles().colors(false).copyOf()
        assertNull(BoardProfiles().save("classic", draft, names))
        assertNull(BoardProfiles().save("Bad", intArrayOf(42), names))
        draft[24] = 0x123456
        val saved = BoardProfiles().save(" Mine ", draft, names)!!
        val reopened = BoardProfiles.decode(saved.encode())
        assertEquals(3, reopened.selected)
        assertArrayEquals(draft, reopened.colors(true))
        draft[12] = 0xabcdef
        val updated = reopened.save("Mine", draft, names)!!
        assertEquals(1, updated.custom.size)
        assertArrayEquals(draft, updated.colors(false))
        assertNull(updated.copy(selected = 0).save("mine", draft, names))
        assertEquals(BoardProfiles(), updated.remove())
    }
}
