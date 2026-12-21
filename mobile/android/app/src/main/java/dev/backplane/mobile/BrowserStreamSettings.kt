package dev.backplane.mobile

import android.content.Context
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp

internal object BrowserStreamSettings {
    private const val TURN_KEY = "dev.backplane.mobile.stream.turn.v1"
    const val BROWSER = "browser"
    private fun setting(context: Context, app: String) = context.getSharedPreferences("stream_quality_$app", Context.MODE_PRIVATE)
    private fun store(context: Context) = context.getSharedPreferences("browser_stream", Context.MODE_PRIVATE)

    fun turn(context: Context): StreamTurn {
        val prefs = store(context)
        return StreamTurn(
            prefs.getString("turn.url", null).orEmpty(),
            prefs.getString("turn.username", null).orEmpty(),
            prefs.getString("turn.secret", null)?.let { EnterpriseStore.decrypt(it, TURN_KEY) }.orEmpty(),
        )
    }

    fun storeTurn(context: Context, turn: StreamTurn) {
        val secret = turn.password.takeIf { it.isNotEmpty() }?.let { EnterpriseStore.encrypt(it, TURN_KEY) }
        store(context).edit().putString("turn.url", turn.url.trim())
            .putString("turn.username", turn.username).putString("turn.secret", secret).apply()
    }

    fun override(context: Context, app: String) = setting(context, app).getBoolean("separate", false)

    fun setOverride(context: Context, app: String, enabled: Boolean) {
        val separate = setting(context, app)
        if (enabled && !separate.contains("preset")) write(separate, load(context, app))
        separate.edit().putBoolean("separate", enabled).apply()
    }

    fun load(context: Context, app: String): BrowserStreamPrefs {
        val prefs = if (override(context, app)) setting(context, app) else store(context)
        val preset = BrowserStreamPreset.entries.firstOrNull { it.name == prefs.getString("preset", null) }
        val defaults = BrowserStreamLimits()
        return BrowserStreamPrefs(
            preset ?: BrowserStreamPreset.Automatic,
            BrowserStreamLimits(
                kbps = prefs.getInt("kbps", defaults.kbps),
                width = prefs.getInt("width", defaults.width),
                height = prefs.getInt("height", defaults.height),
                fps = prefs.getInt("fps", defaults.fps),
                quality = prefs.getInt("quality", defaults.quality),
                idleMs = prefs.getInt("idleMs", defaults.idleMs),
                adaptiveFps = prefs.getBoolean("adaptiveFps", defaults.adaptiveFps),
                pauseHidden = prefs.getBoolean("pauseHidden", defaults.pauseHidden),
                sharpIdle = prefs.getBoolean("sharpIdle", defaults.sharpIdle),
            ).bounded(),
        )
    }

    fun save(context: Context, app: String, prefs: BrowserStreamPrefs) {
        write(if (override(context, app)) setting(context, app) else store(context), prefs)
    }

    private fun write(store: android.content.SharedPreferences, prefs: BrowserStreamPrefs) {
        val limits = prefs.custom.bounded()
        store.edit().putString("preset", prefs.preset.name)
            .putInt("kbps", limits.kbps).putInt("width", limits.width).putInt("height", limits.height)
            .putInt("fps", limits.fps).putInt("quality", limits.quality).putInt("idleMs", limits.idleMs)
            .putBoolean("adaptiveFps", limits.adaptiveFps).putBoolean("pauseHidden", limits.pauseHidden)
            .putBoolean("sharpIdle", limits.sharpIdle).apply()
    }
}

@Composable
internal fun BrowserStreamMenu(
    prefs: BrowserStreamPrefs,
    turn: StreamTurn,
    separate: Boolean,
    toggleSeparate: () -> Unit,
    saveTurn: (StreamTurn) -> Unit,
    save: (BrowserStreamPrefs) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    var custom by remember { mutableStateOf(false) }
    var showTurn by remember { mutableStateOf(false) }
    Box {
        IconButton({ open = true }, Modifier.testTag("browser.stream")) {
            Icon(Icons.Default.MoreVert, Msg.native_stream_quality)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            for (preset in BrowserStreamPreset.entries) {
                val label = when (preset) {
                    BrowserStreamPreset.Automatic -> Msg.native_stream_automatic
                    BrowserStreamPreset.DataSaver -> Msg.native_stream_datasaver
                    BrowserStreamPreset.Balanced -> Msg.native_stream_balanced
                    BrowserStreamPreset.Responsive -> Msg.native_stream_responsive
                    BrowserStreamPreset.HighQuality -> Msg.native_stream_highquality
                    BrowserStreamPreset.Custom -> Msg.native_stream_custom
                }
                val selected = preset == prefs.preset
                DropdownMenuItem(text = { Text(if (selected) "✓ $label" else label) }, onClick = {
                    open = false
                    if (preset == BrowserStreamPreset.Custom) custom = true else save(prefs.copy(preset = preset))
                })
            }
            DropdownMenuItem(text = {
                val label = Msg.native_stream_override
                Text(if (separate) "✓ $label" else label)
            }, onClick = {
                open = false
                toggleSeparate()
            })
            DropdownMenuItem(text = { Text(Msg.native_stream_turnserver) }, onClick = {
                open = false
                showTurn = true
            })
        }
    }
    if (showTurn) StreamTurnDialog(turn, { showTurn = false }) {
        showTurn = false
        saveTurn(it)
    }
    if (custom) BrowserStreamDialog(
        prefs.custom,
        dismiss = { custom = false },
        save = {
            custom = false
            save(BrowserStreamPrefs(BrowserStreamPreset.Custom, it))
        },
    )
}

@Composable
private fun BrowserStreamDialog(limits: BrowserStreamLimits, dismiss: () -> Unit, save: (BrowserStreamLimits) -> Unit) {
    var kbps by remember { mutableStateOf(limits.kbps.toString()) }
    var width by remember { mutableStateOf(limits.width.toString()) }
    var height by remember { mutableStateOf(limits.height.toString()) }
    var fps by remember { mutableStateOf(limits.fps.toString()) }
    var quality by remember { mutableStateOf(limits.quality.toString()) }
    var idleMs by remember { mutableStateOf(limits.idleMs.toString()) }
    var adaptiveFps by remember { mutableStateOf(limits.adaptiveFps) }
    var pauseHidden by remember { mutableStateOf(limits.pauseHidden) }
    var sharpIdle by remember { mutableStateOf(limits.sharpIdle) }
    val updated = BrowserStreamLimits(
        kbps.toIntOrNull() ?: 0, width.toIntOrNull() ?: 0, height.toIntOrNull() ?: 0,
        fps.toIntOrNull() ?: 0, quality.toIntOrNull() ?: 0, idleMs.toIntOrNull() ?: 0,
        adaptiveFps, pauseHidden, sharpIdle,
    )
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text(Msg.native_stream_quality) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                StreamNumber(Msg.native_stream_maxbitrate, kbps) { kbps = it }
                StreamNumber(Msg.native_stream_maxwidth, width) { width = it }
                StreamNumber(Msg.native_stream_maxheight, height) { height = it }
                StreamNumber(Msg.native_stream_maxfps, fps) { fps = it }
                StreamNumber(Msg.native_stream_imagequality, quality) { quality = it }
                StreamNumber(Msg.native_stream_idlecheck, idleMs) { idleMs = it }
                StreamToggle(Msg.native_stream_adaptivefps, adaptiveFps) { adaptiveFps = it }
                StreamToggle(Msg.native_stream_pausehidden, pauseHidden) { pauseHidden = it }
                StreamToggle(Msg.native_stream_sharpenidle, sharpIdle) { sharpIdle = it }
            }
        },
        confirmButton = { TextButton({ save(updated.bounded()) }) { Text(Msg.common_save) } },
        dismissButton = { TextButton(dismiss) { Text(Msg.common_cancel) } },
    )
}

@Composable
private fun StreamNumber(label: String, value: String, set: (String) -> Unit) {
    OutlinedTextField(
        value, { if (it.length <= 6 && it.all(Char::isDigit)) set(it) }, Modifier.fillMaxWidth(),
        label = { Text(label) }, singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
    )
}

@Composable
private fun StreamToggle(label: String, checked: Boolean, set: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(label, Modifier.weight(1f))
        Switch(checked, set)
    }
}

@Composable
private fun StreamTurnDialog(turn: StreamTurn, dismiss: () -> Unit, save: (StreamTurn) -> Unit) {
    var url by remember { mutableStateOf(turn.url) }
    var username by remember { mutableStateOf(turn.username) }
    var password by remember { mutableStateOf(turn.password) }
    val updated = StreamTurn(url, username, password)
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text(Msg.native_stream_turnserver) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                OutlinedTextField(url, { url = it }, label = { Text(Msg.native_stream_turnserver) },
                    singleLine = true, isError = !updated.valid)
                OutlinedTextField(username, { username = it }, label = { Text(Msg.native_stream_turnusername) },
                    singleLine = true)
                OutlinedTextField(password, { password = it }, label = { Text(Msg.native_stream_turnpassword) },
                    singleLine = true, visualTransformation = PasswordVisualTransformation())
            }
        },
        confirmButton = { TextButton({ save(updated) }, enabled = updated.valid) { Text(Msg.common_save) } },
        dismissButton = { TextButton(dismiss) { Text(Msg.common_cancel) } },
    )
}
