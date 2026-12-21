package dev.backplane.mobile

import kotlin.math.abs
import kotlin.math.roundToInt
import org.json.JSONArray
import org.json.JSONObject

/** RGB colors in PCB layer order. Index 24 fills both the background and drill holes. */
internal data class BoardProfiles(val selected: Int = 0, val custom: List<Profile> = emptyList(),
                                  val schematic: Boolean = false, val preserveInk: Boolean = false) {
    data class Profile(val name: String, val colors: IntArray)

    fun colors(light: Boolean, index: Int = selected): IntArray {
        if (schematic && index < builtins) {
            if (index == 2) return AeTheme.look(light, "1|") + AeTheme.background(light, "1|")
            return sheets[if (index < 2) index else index - 1]
        }
        return when (index) {
            0 -> midnight
            1 -> porcelain
            2 -> AeTheme.look(light, "0|")
            in 3 until builtins -> vivid[index - 3]
            else -> custom[index - builtins].colors
        }
    }

    fun save(name: String, colors: IntArray, presets: List<String>): BoardProfiles? {
        val label = name.trim()
        if (label.length !in 1..40 || !valid(colors) || presets.any { it.equals(label, true) }) return null
        val profile = Profile(label, colors.copyOf())
        if (selected >= builtins && custom[selected - builtins].name == label) {
            return copy(custom = custom.toMutableList().apply { set(selected - builtins, profile) })
        }
        if (custom.any { it.name.equals(label, true) }) return null
        return copy(selected = builtins + custom.size, custom = custom + profile)
    }

    fun remove() = if (selected < builtins) this else copy(selected = 0, custom = custom.filterIndexed { i, _ -> i != selected - builtins })

    fun encode(): String {
        val items = JSONArray()
        custom.forEach { p ->
            items.put(JSONObject().put("name", p.name).put("colors", JSONArray(p.colors.toList())))
        }
        return JSONObject().put("preserveInk", preserveInk).put("presetCount", builtins).put("selected", selected).put("custom", items).toString()
    }

    companion object {
        private val sheets = listOf(
            "6587A7 11283C 162F43 83BFF7 799BBF BDD4EA FFAD75 FF9863 96D5FF FFD895 F0F6FF ADC1D5 B69CFF B69CFF 4AE8C4 9CAABF 4AE8C4 F0F6FF 7EC8FF FFDA85 94C6FF BDD4EA FFDA85 FF607D 091523",
            "697A8A E8EBE8 FFF0D5 386999 596E86 445875 B44B2F 98341C 235788 805218 20334C 51616E 733DA7 733DA7 007565 546674 007565 172E44 005BA3 905107 214A82 425873 905107 BE143A F7F4EB",
            "9074E1 221642 32174B BC99FF B69BFC F7C6FF FF55B6 FF91CC 69EEFA F9E197 FFF1FC C7C3FD C49BFF BAACFF 42F6FC C3A1FF 42F6FC EEFBFF E1FF72 FFCA65 59F4FF D3BEFF FFCA65 FF565C 100827",
            "598F85 0F2524 142A23 6CEEC4 75B69F A2D8C1 C5FF00 D2F83F 94F2FF FFE493 F3FFF8 B8DCC4 FF70BE FF70BE 40F8B8 A0B4B0 40F8B8 ECFFF6 7DDFFF FFF447 C5FF00 71DFD9 FFF447 FF5C69 030F10",
            "C1769A 371327 431D30 FF9769 CE83A5 FFC2AD FFE11C FF9B44 FED9C7 FFAC5D FFF9DB F2BBCA A69AFF A69AFF 69F1FF BF92BB 69F1FF FFF5E4 FF88E2 FFE16A FF9268 FFB4A3 FFE16A FF405C 21091E",
            "85578A F5E2BD FFE6B1 793781 8D3661 673974 CF2348 B51C43 203095 8A4222 201440 514570 803AA4 803AA4 1430DE 945044 1430DE 251846 006A55 A73310 1F3D9C 623D60 A73310 BD133B FFF1CF",
            "7498ED 102C6C 153470 6CCCFF 92BBF9 BCE1FF FFFFFF C4F2FF 8CD9FF FFF77B F2FCFF BBD5FF D7AAFF D7AAFF 51FFDE A1C2F5 51FFDE FFFFFF FFF347 B1DFFF 8FF7FF D0DEFF B1DFFF FF7898 071A55",
        ).map { row -> row.split(" ").map { it.toInt(16) }.toIntArray() }

        fun readable(rgb: Int, bg: Int): Int {
            fun brightness(c: Int) = ((c shr 16) * 299 + ((c shr 8) and 255) * 587 + (c and 255) * 114) / 1000.0
            val ink = brightness(rgb)
            val paper = brightness(bg)
            if (abs(ink - paper) >= 110) return rgb
            val end = if (paper < 128) 255.0 else 0.0
            val blend = (paper + (if (paper < 128) 110 else -110) - ink) / (end - ink)
            fun channel(v: Int) = (v + (end - v) * blend).roundToInt()
            return (channel(rgb shr 16) shl 16) or (channel((rgb shr 8) and 255) shl 8) or channel(rgb and 255)
        }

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
            BoardProfiles(if (selected < count) selected else selected + (builtins - count), custom,
                preserveInk = library.optBoolean("preserveInk", false))
        }.getOrElse { BoardProfiles() }
    }
}
