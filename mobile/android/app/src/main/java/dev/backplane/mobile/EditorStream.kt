package dev.backplane.mobile

import android.graphics.BitmapFactory
import android.os.SystemClock
import android.util.Base64
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Keyboard
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import org.json.JSONObject

private data class EditorStreamTarget(val project: String, val file: String, val editor: String, val kind: String) {
    val link = project.substringBefore('~', "").ifEmpty { null }
    fun args() = JSONObject().put("link", link)
}

@Composable
internal fun EditorStreamButton(project: String, file: String, editor: String, kind: String = "") {
    if (!DataClient.has("editorStream") || project.isBlank() || file.isBlank()) return
    val target = remember(project, file, editor, kind) { EditorStreamTarget(project, file, editor, kind) }
    val online = DataClient.conn == DataClient.Conn.ONLINE
    var available by remember(target, online) { mutableStateOf(false) }
    var open by remember(target) { mutableStateOf(false) }
    LaunchedEffect(target, online) {
        if (online) available = runCatching { DataClient.call("editor.stream.caps", target.args()).optBoolean("available") }.getOrDefault(false)
    }
    if (available) TextButton({ open = true }, Modifier.testTag("editor.stream.open")) { Text(Msg.native_stream_modestream) }
    if (open) EditorStreamDialog(target) { open = false }
}

private class EditorStreamSession(private val target: EditorStreamTarget) {
    var session by mutableStateOf<String?>(null)
        private set
    var image by mutableStateOf<ImageBitmap?>(null)
        private set
    var error by mutableStateOf("")
        private set
    val motion = StreamMotion()
    private val policy = BrowserStreamPolicy()
    private val wake = Channel<Unit>(Channel.CONFLATED)
    private val commands = ArrayDeque<JSONObject>()
    private val commandWake = Channel<Unit>(Channel.CONFLATED)
    private val generation = DataClient.browserGeneration
    fun wake() { wake.trySend(Unit) }

    fun input(kind: String, fields: JSONObject.() -> Unit = {}) {
        val id = session ?: return
        if (error.isNotEmpty() || generation != DataClient.browserGeneration) return
        val body = target.args().put("kind", kind).put("session", id).apply(fields)
        if (commands.lastOrNull()?.optString("kind") == "move" && kind == "move") commands.removeLast()
        commands.addLast(body)
        commandWake.trySend(Unit)
        policy.input(SystemClock.elapsedRealtime())
        motion.activity()
        wake()
    }

    fun press(key: String) {
        input("keyDown") { put("key", key) }
        input("keyUp") { put("key", key) }
    }

    fun escape() = press("Escape")

    fun save() {
        input("keyDown") { put("key", "Control_L") }
        press("s")
        input("keyUp") { put("key", "Control_L") }
    }

    suspend fun run(prefs: () -> BrowserStreamPrefs) {
        try {
            // Keep the handle long enough to release the editor if the dialog closes mid-launch.
            withContext(NonCancellable) {
                session = DataClient.call("editor.stream.start", target.args().put("project", target.project).put("file", target.file)
                    .put("editor", target.editor).put("kind", target.kind)).getString("session")
            }
            val id = session ?: return
            coroutineScope {
                launch {
                    while (isActive) {
                        commandWake.receive()
                        while (commands.isNotEmpty()) DataClient.call("editor.stream.input", commands.removeFirst())
                    }
                }
                var revision: String? = null
                var content: String? = null
                var lastFetch: Long? = null
                while (isActive) {
                    if (motion.live) {
                        revision = null
                        content = null
                        withTimeoutOrNull(700) { wake.receive() }
                        continue
                    }
                    val now = SystemClock.elapsedRealtime()
                    val plan = policy.plan(prefs(), DataClient.foreground, now)
                    if (plan == null) {
                        wake.receive()
                        continue
                    }
                    val wait = lastFetch?.let { plan.intervalMs - (now - it) } ?: 0
                    if (wait > 0) {
                        withTimeoutOrNull(wait) { wake.receive() }
                        continue
                    }
                    lastFetch = now
                    val maxBytes = (plan.kbps * plan.intervalMs / 8).coerceIn(4096, 180000)
                    val reply = DataClient.call("editor.stream.frame", target.args().put("session", id).put("revision", revision)
                        .put("quality", plan.quality).put("maxWidth", plan.width).put("maxHeight", plan.height).put("maxBytes", maxBytes))
                    val done = SystemClock.elapsedRealtime()
                    val pixels = reply.optString("contentRevision").ifEmpty { null }
                    val changed = pixels != null && content != null && pixels != content
                    if (pixels != null) content = pixels
                    val raw = reply.optString("jpeg").takeIf { it.isNotEmpty() && it.length <= 256000 }
                    val bytes = raw?.let { Base64.decode(it, Base64.DEFAULT) }
                    policy.received(done, done - now, bytes?.size ?: 0, changed)
                    if (changed) motion.activity()
                    if (bytes != null) {
                        val decoded = withContext(Dispatchers.Default) { BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap() }
                        if (decoded != null) {
                            revision = reply.optString("revision")
                            image = decoded
                        }
                    }
                }
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            error = e.message.orEmpty().ifBlank { Msg.tools_retry }
        } finally {
            motion.stop()
            val id = session
            session = null
            if (id != null && generation == DataClient.browserGeneration) {
                DataClient.scope.launch { runCatching { DataClient.call("editor.stream.stop", target.args().put("session", id)) } }
            }
        }
    }
}

@Composable
private fun EditorStreamDialog(target: EditorStreamTarget, dismiss: () -> Unit) {
    val context = LocalContext.current
    val app = target.editor
    var prefs by remember { mutableStateOf(BrowserStreamSettings.load(context, app)) }
    var separate by remember { mutableStateOf(BrowserStreamSettings.override(context, app)) }
    var turn by remember { mutableStateOf(BrowserStreamSettings.turn(context)) }
    var keyboard by remember { mutableStateOf(false) }
    var attempt by remember { mutableIntStateOf(0) }
    val page = remember(target, attempt, DataClient.browserGeneration) { EditorStreamSession(target) }
    val latestPrefs by rememberUpdatedState(prefs)
    val visible = DataClient.foreground
    val videoAvailable = visible && page.session != null && page.image != null && page.error.isEmpty()
    LaunchedEffect(page) { page.run { latestPrefs } }
    LaunchedEffect(page, videoAvailable) { page.motion.run(videoAvailable) }
    LaunchedEffect(page, visible, prefs, page.motion.live) { page.wake() }

    Dialog(onDismissRequest = dismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize().imePadding()) {
            Column {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    IconButton(dismiss) { Icon(Icons.Default.Close, Msg.common_close) }
                    Text(target.file.substringAfterLast('/'), Modifier.weight(1f), maxLines = 1)
                    BrowserStreamMenu(prefs, turn, separate, {
                        separate = !separate
                        BrowserStreamSettings.setOverride(context, app, separate)
                        prefs = BrowserStreamSettings.load(context, app)
                    }, {
                        turn = it
                        page.motion.stop()
                        BrowserStreamSettings.storeTurn(context, it)
                    }) {
                        prefs = it
                        BrowserStreamSettings.save(context, app, it)
                    }
                }
                Box(Modifier.fillMaxWidth().weight(1f).background(dcs.background), contentAlignment = Alignment.Center) {
                    val image = page.image
                    val session = page.session
                    when {
                        page.error.isNotEmpty() -> Column(horizontalAlignment = Alignment.CenterHorizontally) {
                            Text(Tr.t(page.error), Modifier.padding(12.dp))
                            TextButton({ attempt++ }) { Text(Msg.tools_retry) }
                        }
                        image == null || session == null -> CircularProgressIndicator()
                        else -> {
                            if (videoAvailable && page.motion.requested) {
                                StreamPlayback(StreamTarget(session = session, link = target.link), prefs.limits, turn,
                                    page.motion::update, page.motion::activity, Modifier.fillMaxSize())
                            }
                            if (!page.motion.live) Image(image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
                            EditorStreamTouch(page, image.width.toFloat() / image.height)
                        }
                    }
                }
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    TextButton({ page.save() }, enabled = page.session != null) { Text(Msg.common_save) }
                    TextButton(page::escape, enabled = page.session != null) { Text(Msg.native_key_esc) }
                    Spacer(Modifier.weight(1f))
                    IconButton({ keyboard = !keyboard }, enabled = page.session != null) {
                        Icon(Icons.Default.Keyboard, Msg.native_key_keyboard)
                    }
                }
                if (keyboard) EditorStreamKeyboard(page)
            }
        }
    }
}

@Composable
private fun EditorStreamTouch(page: EditorStreamSession, aspect: Float) {
    Box(Modifier.fillMaxSize().testTag("editor.stream.frame").pointerInput(page, aspect) {
        fun point(p: Offset, clamp: Boolean): Pair<Double, Double>? {
            val width = minOf(size.width.toFloat(), size.height * aspect)
            val height = width / aspect
            if (width <= 0 || height <= 0) return null
            val x = (p.x - (size.width - width) / 2) / width
            val y = (p.y - (size.height - height) / 2) / height
            if (!clamp && (x !in 0f..1f || y !in 0f..1f)) return null
            return x.coerceIn(0f, 1f).toDouble() to y.coerceIn(0f, 1f).toDouble()
        }
        fun pointer(kind: String, p: Pair<Double, Double>, button: Int = 1) {
            page.input(kind) { put("x", p.first); put("y", p.second); put("button", button) }
        }
        awaitEachGesture {
            val down = awaitFirstDown()
            var last = point(down.position, false) ?: return@awaitEachGesture
            var button = 0
            var zooming = false
            var pinchSpan: Float? = null
            try {
                while (true) {
                    val event = awaitPointerEvent()
                    val pressed = event.changes.filter { it.pressed }
                    if (pressed.size >= 2) {
                        if (button != 0) pointer("up", last, button)
                        button = 0
                        zooming = true
                        val a = pressed[0].position
                        val b = pressed[1].position
                        val span = (a - b).getDistance()
                        val previous = pinchSpan ?: span.also { pinchSpan = it }
                        val target = point((a + b) / 2f, false)
                        if (target != null && previous > 0 && (span / previous !in 0.9f..1.1f)) {
                            page.input("scroll") { put("x", target.first); put("y", target.second); put("delta", if (span > previous) -1 else 1) }
                            pinchSpan = span
                        }
                        event.changes.forEach { it.consume() }
                        continue
                    }
                    if (zooming) break
                    val change = event.changes.firstOrNull { it.id == down.id } ?: break
                    last = point(change.position, true) ?: last
                    val held = change.uptimeMillis - down.uptimeMillis
                    if (!change.pressed) {
                        if (button == 0) {
                            button = if (held > 450) 3 else 1
                            pointer("down", last, button)
                        }
                        change.consume()
                        break
                    }
                    if (button == 0 && (change.position - down.position).getDistance() > viewConfiguration.touchSlop) {
                        button = if (held > 450) 2 else 1
                        pointer("down", point(down.position, true) ?: last, button)
                    }
                    if (button != 0) pointer("move", last)
                    change.consume()
                }
            } finally {
                if (button != 0) pointer("up", last, button)
            }
        }
    })
}

private val punctuation = mapOf(
    ' ' to "space", '.' to "period", '-' to "minus", ',' to "comma", '/' to "slash",
    ';' to "semicolon", '\'' to "apostrophe", '=' to "equal", '[' to "bracketleft",
    ']' to "bracketright", '\\' to "backslash", '`' to "grave",
)
private val shiftedPunctuation = mapOf(
    '!' to "1", '@' to "2", '#' to "3", '$' to "4", '%' to "5", '^' to "6", '&' to "7",
    '*' to "8", '(' to "9", ')' to "0", '_' to "minus", '+' to "equal", '{' to "bracketleft",
    '}' to "bracketright", '|' to "backslash", ':' to "semicolon", '"' to "apostrophe",
    '<' to "comma", '>' to "period", '?' to "slash", '~' to "grave",
)

private fun EditorStreamSession.typeAscii(text: String) {
    for (c in text) {
        val shifted = c in 'A'..'Z' || c in shiftedPunctuation
        val key = when (c) {
            in 'a'..'z', in 'A'..'Z', in '0'..'9' -> c.lowercaseChar().toString()
            else -> punctuation[c] ?: shiftedPunctuation[c] ?: continue
        }
        if (shifted) input("keyDown") { put("key", "Shift_L") }
        press(key)
        if (shifted) input("keyUp") { put("key", "Shift_L") }
    }
}

@Composable
private fun EditorStreamKeyboard(page: EditorStreamSession) {
    val initial = TextFieldValue(BrowserInput.SENTINEL, TextRange(1))
    var field by remember { mutableStateOf(initial) }
    var committed by remember { mutableStateOf(initial.text) }
    val focus = remember { FocusRequester() }
    OutlinedTextField(
        value = field,
        onValueChange = { next ->
            field = next
            if (next.composition == null) {
                BrowserInput.keys(committed, next.text).forEach { (op, value) ->
                    if (op == "type") page.typeAscii(value)
                    else page.press(when (value) { "Enter" -> "Return"; "Backspace" -> "BackSpace"; else -> value })
                }
                committed = BrowserInput.next(next.text)
                if (committed != next.text) field = initial
            }
        },
        modifier = Modifier.fillMaxWidth().focusRequester(focus),
        singleLine = true,
        label = { Text(Msg.native_stream_input) },
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Ascii, imeAction = ImeAction.Send),
        keyboardActions = KeyboardActions(onSend = { page.press("Return") }),
    )
    LaunchedEffect(Unit) { focus.requestFocus() }
}
