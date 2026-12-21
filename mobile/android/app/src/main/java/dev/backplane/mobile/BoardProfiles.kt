package dev.backplane.mobile

import org.json.JSONArray
import org.json.JSONObject

/** RGB colors in PCB layer order. Index 24 fills both the background and drill holes. */
internal data class BoardProfiles(val selected: Int = CLASSIC, val custom: List<Profile> = emptyList()) {
    data class Profile(val name: String, val colors: IntArray)

    fun colors(light: Boolean, index: Int = selected): IntArray = when (index) {
        0 -> midnight
        1 -> porcelain
        CLASSIC -> AeTheme.look(light, "0|")
        in 3 until builtins -> vivid[index - 3]
        else -> custom[index - builtins].colors
    }

    fun save(name: String, colors: IntArray, presets: List<String>): BoardProfiles? {
        val label = name.trim()
        if (label.length !in 1..40 || !valid(colors) || presets.any { it.equals(label, true) }) return null
        val profile = Profile(label, colors.copyOf())
        if (selected >= builtins && custom[selected - builtins].name == label) {
            return copy(custom = custom.toMutableList().apply { set(selected - builtins, profile) })
        }
        if (custom.any { it.name.equals(label, true) }) return null
        return BoardProfiles(builtins + custom.size, custom + profile)
    }

    fun remove() = if (selected < builtins) this else BoardProfiles(custom = custom.filterIndexed { i, _ -> i != selected - builtins })

    fun encode(): String {
        val items = JSONArray()
        custom.forEach { p ->
            items.put(JSONObject().put("name", p.name).put("colors", JSONArray(p.colors.toList())))
        }
        return JSONObject().put("presetCount", builtins).put("selected", selected).put("custom", items).toString()
    }

    companion object {
        const val CLASSIC = 2
        private val vivid = listOf(
            "9983FB 9258FF 97B9FF 3EE4FF 4772F9 6636DF BCFF39 FFCC4D 18CEFF FF7054 4044DD 552096 FF319C 47FFF3 00DCA9 F5A7E0 FFF6FD F9ADFF DFD5FF 82B3FF 98DDFC FF6262 FFDF54 FFA7D9 100827",
            "4CBA90 36DB8D 72D3BA 80FAFF 2BDA54 008D68 9254EE FF9066 A8CEFF FF34B3 00666F 004F3B C5FF00 FF58BB 82ED5B BEEAB4 F4FFF1 85FCCC F3FA95 A2CFCE 74C4FF FF544E E3FF88 FFB43D 030F10",
            "F08789 E24F71 FF877B FFC49E 9D3056 E73432 FF71E7 D087FF 2DFFC0 FFB062 DE3063 B92217 FFE11C 62F2FF F55379 F8CCA1 FFF8E2 FFB489 FDD4C6 FFCB77 62D9FF FF247F FFE564 FFC170 21091E",
            "505489 7356BF B85D6E 632080 198D6D FF5272 2B9C4F 9A5317 6727BB E74600 F4624C FFA89C 1430DE 00705F 00A875 6344DD 201440 564251 2A2766 806393 00658F EB2828 271C85 00E1C6 FFF1CF",
            "86AAFF 86B3EF A8E7FF 6BE4FF 00DFB5 00A6FA 00FFCF DE90FF FF4567 FF963A 1885FB 0439A0 FFFFFF FFF347 08FFD5 FFA5CC 7FFFF2 80CCFF A3E2FF DDDCFF 89FADC FF645B B4FFEA FFC366 071A55",
        ).map { row -> row.split(" ").map { it.toInt(16) }.toIntArray() }
        val builtins = 3 + vivid.size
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
            val count = library.optInt("presetCount", 3)
            require(count in 3..builtins && selected in 0 until count + custom.size)
            BoardProfiles(if (selected < count) selected else selected + (builtins - count), custom)
        }.getOrElse { BoardProfiles() }
    }
}
