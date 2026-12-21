package dev.backplane.mobile

import org.json.JSONArray
import org.json.JSONObject

/** RGB colors in PCB layer order. Index 24 fills both the background and drill holes. */
internal data class BoardProfiles(val selected: Int = 0, val custom: List<Profile> = emptyList()) {
    data class Profile(val name: String, val colors: IntArray)

    fun colors(light: Boolean, index: Int = selected): IntArray = when (index) {
        0 -> midnight
        1 -> porcelain
        2 -> AeTheme.look(light, "0|")
        else -> custom[index - 3].colors
    }

    fun save(name: String, colors: IntArray, presets: List<String>): BoardProfiles? {
        val label = name.trim()
        if (label.length !in 1..40 || !valid(colors) || presets.any { it.equals(label, true) }) return null
        val profile = Profile(label, colors.copyOf())
        if (selected >= 3 && custom[selected - 3].name == label) {
            return copy(custom = custom.toMutableList().apply { set(selected - 3, profile) })
        }
        if (custom.any { it.name.equals(label, true) }) return null
        return BoardProfiles(3 + custom.size, custom + profile)
    }

    fun remove() = if (selected < 3) this else BoardProfiles(0, custom.filterIndexed { i, _ -> i != selected - 3 })

    fun encode(): String {
        val items = JSONArray()
        custom.forEach { p ->
            items.put(JSONObject().put("name", p.name).put("colors", JSONArray(p.colors.toList())))
        }
        return JSONObject().put("selected", selected).put("custom", items).toString()
    }

    companion object {
        private val midnight = "8FAFC6 69AAC8 98C9D8 8ED7F0 219AAA 168CB8 9975FF F57FB0 79DA9D DCB35F B993FF 44E1B9 FF8952 FFDA85 1CAC90 FBC7A2 F4F7E9 C8A8F4 BFDBF3 95ADC9 89C7ED FD7298 EEEE9B FFC461 091523".split(" ").map { it.toInt(16) }.toIntArray()
        private val porcelain = "475963 566E88 728092 295578 145954 086AAF 7949C3 B83D7F 297447 99670E 854EBD 0D756C C54323 965011 198372 C48141 252841 7F4E8A 5B627B 4A6389 4B6C91 C82C72 473754 926012 F7F4EB".split(" ").map { it.toInt(16) }.toIntArray()
        val layers = "B.Fab B.CrtYd B.Paste B.SilkS B.Mask B.Cu In6.Cu In5.Cu In4.Cu In3.Cu In2.Cu In1.Cu F.Cu *.Cu F.Mask F.Paste F.SilkS F.CrtYd F.Fab Dwgs.User Cmts.User Margin Edge.Cuts Vias".split(" ")

        private fun valid(colors: IntArray) = colors.size == 25 && colors.all { it in 0..0xffffff }

        fun decode(text: String?): BoardProfiles = runCatching {
            val library = JSONObject(text ?: return BoardProfiles())
            val items = library.getJSONArray("custom")
            val custom = List(items.length()) { i ->
                val p = items.getJSONObject(i)
                val name = p.getString("name")
                val values = p.getJSONArray("colors")
                require(name.isNotBlank() && values.length() == 25)
                val colors = IntArray(25) { values.getInt(it) }
                require(valid(colors))
                Profile(name, colors)
            }
            val selected = library.getInt("selected")
            require(selected in 0 until 3 + custom.size)
            BoardProfiles(selected, custom)
        }.getOrElse { BoardProfiles() }
    }
}
