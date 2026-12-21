package dev.backplane.mobile

import android.content.Context
import android.content.SharedPreferences
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt

private fun profileKey(schematic: Boolean) = if (schematic) "viewer.schematic.colors.v1" else "viewer.board.colors.v1"

@Composable
internal fun rememberBoardProfiles(schematic: Boolean = false): BoardProfiles {
    val storeKey = profileKey(schematic)
    val context = LocalContext.current
    val prefs = remember(context) { context.getSharedPreferences("data.ui", Context.MODE_PRIVATE) }
    fun load() = BoardProfiles.decode(prefs.getString(storeKey, null)).copy(schematic = schematic)
    var profiles by remember(prefs, storeKey) { mutableStateOf(load()) }
    DisposableEffect(prefs, storeKey) {
        val listener = SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
            if (key == storeKey || key == null) profiles = load()
        }
        prefs.registerOnSharedPreferenceChangeListener(listener)
        onDispose { prefs.unregisterOnSharedPreferenceChangeListener(listener) }
    }
    return profiles
}

internal fun boardRgb(value: Int) = Color(0xff000000.toInt() or value)

@Composable
private fun Swatches(colors: IntArray, schematic: Boolean) {
    Row(Modifier.background(boardRgb(colors[24])).border(1.dp, dcs.outlineVariant).padding(9.dp, 7.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        for (i in if (schematic) listOf(14, 6, 17) else listOf(12, 5, 16)) Box(Modifier.size(10.dp).background(boardRgb(colors[i])))
    }
}

@Composable
internal fun BoardColorMenu(profiles: BoardProfiles, light: Boolean) {
    var open by remember(profiles.schematic) { mutableStateOf(false) }
    val context = LocalContext.current
    Row(Modifier.clickable { open = true }.testTag("layer.colors").heightIn(min = 44.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Swatches(profiles.colors(light), profiles.schematic)
        DText(if (profiles.schematic) Msg.schematic_colors_title else Msg.board_colors_title, dcs.primary, 13, bold = true)
    }
    if (open) BoardColorDialog(profiles, light, { open = false }) { library ->
        context.getSharedPreferences("data.ui", Context.MODE_PRIVATE).edit().putString(profileKey(profiles.schematic), library.encode()).apply()
    }
}

private fun hex(rgb: Int) = rgb.toString(16).uppercase().padStart(6, '0')

@Composable
private fun BoardColorDialog(profiles: BoardProfiles, light: Boolean, close: () -> Unit, commit: (BoardProfiles) -> Unit) {
    val presets = listOf(
        Msg.board_colors_midnight, Msg.board_colors_porcelain, Msg.board_colors_classic,
        Msg.board_colors_synthwave, Msg.board_colors_toxic, Msg.board_colors_flare,
        Msg.board_colors_riso, Msg.board_colors_blueprint
    )
    val names = presets + profiles.custom.map { it.name }
    val current = profiles.selected
    var draft by remember(profiles) { mutableStateOf<IntArray?>(null) }
    var name by remember { mutableStateOf("") }
    var invalid by remember { mutableStateOf(false) }
    var invalidHex by remember { mutableStateOf(false) }
    var deleting by remember(profiles) { mutableStateOf(false) }
    val values = draft
    val cancel = { if (values != null) draft = null else if (deleting) deleting = false else close() }
    AlertDialog(onDismissRequest = cancel, shape = dShapeCard,
        title = { Text(if (deleting) Msg.board_colors_remove else if (profiles.schematic) Msg.schematic_colors_title else Msg.board_colors_title) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                if (deleting) {
                    Text(names[current])
                } else if (values == null) {
                    if (profiles.schematic) {
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Text(Msg.schematic_colors_contrast, Modifier.weight(1f))
                            androidx.compose.material3.Switch(checked = !profiles.preserveInk,
                                onCheckedChange = { commit(profiles.copy(preserveInk = !it)) })
                        }
                    }
                    names.forEachIndexed { i, label ->
                        Row(Modifier.fillMaxWidth().semantics { selected = i == current }
                            .clickable { commit(profiles.copy(selected = i)) }.heightIn(min = 44.dp),
                            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            Swatches(profiles.colors(light, i), profiles.schematic)
                            Text(label, Modifier.weight(1f), color = if (current == i) dcs.primary else dcs.onSurface)
                            if (current == i) Text("✓", color = dcs.primary)
                        }
                    }
                    TextButton(onClick = {
                        name = if (current >= BoardProfiles.builtins) names[current] else ""
                        invalid = false
                        invalidHex = false
                        draft = profiles.colors(light).copyOf()
                    }) { Text(Msg.board_colors_edit) }
                    if (current >= BoardProfiles.builtins) TextButton(onClick = { deleting = true }) { Text(Msg.common_delete, color = dcs.error) }
                } else {
                    OutlinedTextField(name, { name = it; invalid = false }, singleLine = true,
                        label = { Text(Msg.board_colors_name) }, isError = invalid)
                    if (invalid) Text(Msg.board_colors_name_error, color = dcs.error)
                    LayerColors(values, profiles.schematic, { invalidHex = it }) { draft = it }
                }
            }
        },
        confirmButton = {
            TextButton(enabled = values == null || !invalidHex, onClick = {
                when {
                    deleting -> { commit(profiles.remove()); deleting = false }
                    values == null -> close()
                    else -> {
                        val next = profiles.save(name, values, presets)
                        if (next == null) invalid = true else { commit(next); draft = null }
                    }
                }
            }) { Text(when {
                deleting -> Msg.common_delete
                values == null -> Msg.common_close
                current >= BoardProfiles.builtins && name.trim() == names[current] -> Msg.board_colors_update
                else -> Msg.common_save
            }) }
        },
        dismissButton = { if (values != null || deleting) TextButton(onClick = cancel) { Text(Msg.common_cancel) } })
}

@Composable
private fun LayerColors(colors: IntArray, schematic: Boolean, invalid: (Boolean) -> Unit, update: (IntArray) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    var editing by remember { mutableIntStateOf(-1) }
    val first = if (schematic) listOf(24, 14, 17, 6, 2, 7, 5, 12) else listOf(24, 12, 5, 13, 16, 3, 22, 23)
    val labels = if (schematic) Msg.schematic_colors_layers.split('|') else BoardProfiles.layers
    val rows = if (expanded) first + ((0..23).toList() - first) else first
    for (i in rows) {
        val label = when (i) {
            24 -> Msg.board_colors_canvas
            23 -> if (schematic) labels[i] else Msg.board_colors_via
            else -> labels[i]
        }
        Row(Modifier.fillMaxWidth().clickable { invalid(false); editing = if (editing == i) -1 else i }.heightIn(min = 44.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Box(Modifier.size(24.dp).background(boardRgb(colors[i])).border(1.dp, dcs.outlineVariant))
            Text(label, Modifier.weight(1f))
            DMono("#" + hex(colors[i]), dcs.onSurfaceVariant, 12)
        }
        if (editing == i) {
            var value by remember(i) { mutableStateOf(hex(colors[i])) }
            fun change(rgb: Int) { invalid(false); update(colors.copyOf().apply { set(i, rgb) }) }
            OutlinedTextField(value, { input ->
                value = input.trim().removePrefix("#")
                if (value.matches(Regex("[0-9a-fA-F]{6}"))) change(value.toInt(16)) else invalid(true)
            }, label = { Text(label) }, isError = value.uppercase() != hex(colors[i]), singleLine = true)
            if (value.uppercase() != hex(colors[i])) Text(Msg.board_colors_invalid, color = dcs.error)
            for (shift in listOf(16, 8, 0)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    DMono(when (shift) { 16 -> "R"; 8 -> "G"; else -> "B" }, dcs.onSurface, 12)
                    Slider(value = ((colors[i] shr shift) and 255).toFloat(), valueRange = 0f..255f, onValueChange = {
                        val rgb = (colors[i] and (255 shl shift).inv()) or (it.roundToInt() shl shift)
                        value = hex(rgb)
                        change(rgb)
                    })
                }
            }
        }
    }
    TextButton(onClick = {
        if (editing !in first) { editing = -1; invalid(false) }
        expanded = !expanded
    }) { Text(Msg.board_colors_other + if (expanded) " −" else " +") }
}
