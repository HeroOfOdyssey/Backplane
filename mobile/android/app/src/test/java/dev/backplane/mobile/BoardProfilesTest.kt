package dev.backplane.mobile

import org.junit.Assert.*
import org.junit.Test

class BoardProfilesTest {
    @Test fun schematicPresetsAndInk() {
        val sheet = BoardProfiles(schematic = true, preserveInk = true)
        for (i in 0 until BoardProfiles.builtins) assertEquals(25, sheet.colors(false, i).size)
        assertEquals(0x4ae8c4, sheet.colors(true)[14])
        assertEquals(AeTheme.background(true, "1|"), sheet.colors(true, 2)[24])
        assertNotEquals(0x143956, BoardProfiles.readable(0x143956, 0x091523))
        assertEquals(0xffffff, BoardProfiles.readable(0xffffff, 0x091523))
        val saved = sheet.save("My sheet", sheet.colors(false), emptyList())!!
        assertTrue(saved.schematic && saved.remove().schematic)
        assertTrue(BoardProfiles.decode(saved.encode()).preserveInk)
    }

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
        val names = listOf("Midnight", "Porcelain", "Classic", "Synthwave", "Toxic", "Solar Flare", "Risograph", "Blueprint")
        assertEquals(names.size, BoardProfiles.builtins)
        for (i in 3 until names.size) {
            val p = BoardProfiles(i)
            val restored = BoardProfiles.decode(p.encode())
            assertEquals(i, restored.selected)
            assertEquals(25, restored.colors(false).size)
            assertArrayEquals(p.colors(true), restored.colors(false))
        }
        val draft = BoardProfiles().colors(false).copyOf()
        assertNull(BoardProfiles().save("classic", draft, names))
        assertNull(BoardProfiles().save("Bad", intArrayOf(42), names))
        draft[24] = 0x123456
        val saved = BoardProfiles().save(" Mine ", draft, names)!!
        val reopened = BoardProfiles.decode(saved.encode())
        assertEquals(names.size, reopened.selected)
        val old = org.json.JSONObject(saved.encode()).apply { remove("presetCount"); put("selected", 3) }
        assertArrayEquals(draft, BoardProfiles.decode(old.toString()).colors(false))
        assertArrayEquals(draft, reopened.colors(true))
        draft[12] = 0xabcdef
        val updated = reopened.save("Mine", draft, names)!!
        assertEquals(1, updated.custom.size)
        assertArrayEquals(draft, updated.colors(false))
        assertNull(updated.copy(selected = 0).save("mine", draft, names))
        assertEquals(BoardProfiles(), updated.remove())
    }
}
