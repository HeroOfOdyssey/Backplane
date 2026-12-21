package dev.backplane.mobile

import android.annotation.SuppressLint
import android.graphics.Color
import android.os.SystemClock
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.collectLatest
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.util.UUID

internal data class StreamTarget(val owner: String? = null, val session: String? = null, val link: String? = null) {
    companion object {
        fun browser(owner: String) = if ('~' in owner) {
            StreamTarget(owner = owner.substringAfter('~'), link = owner.substringBefore('~'))
        } else StreamTarget(owner = owner)
    }
}

/** Short video bursts keep interactive motion fluid, then snapshots restore stationary detail. */
internal class StreamMotion {
    var activityAt by mutableLongStateOf(0)
        private set
    var live by mutableStateOf(false)
        private set
    var requested by mutableStateOf(false)
        private set
    private var retryAt = 0L

    fun activity() { activityAt = SystemClock.elapsedRealtime() }
    fun stop() { requested = false; live = false }
    fun update(playing: Boolean) {
        if (!requested) return
        if (playing) live = true
        else {
            retryAt = SystemClock.elapsedRealtime() + 12_000
            stop()
        }
    }

    suspend fun run(available: Boolean) {
        if (!available) {
            stop()
            return
        }
        snapshotFlow { activityAt }.collectLatest { activity ->
            val now = SystemClock.elapsedRealtime()
            val remaining = 1800 - (now - activity)
            if (activity == 0L || remaining <= 0) {
                stop()
                return@collectLatest
            }
            if (!requested && now >= retryAt) requested = true
            delay(remaining)
            stop()
        }
    }
}

internal data class StreamTurn(val url: String = "", val username: String = "", val password: String = "") {
    fun servers() = JSONArray().apply {
        if (valid && url.isNotBlank()) put(JSONObject()
            .put("urls", url.trim()).put("username", username).put("credential", password))
    }
    val valid get() = url.isBlank() || Regex("turns?:[^\\s]+").matches(url.trim())
}

private const val PLAYBACK_ORIGIN = "https://playback.invalid/"
private const val SIGNAL = "editor.stream.video"

private class StreamBridge(
    val target: StreamTarget,
    val scope: CoroutineScope,
    val current: () -> Boolean,
    val onState: (Boolean) -> Unit,
    val onFrame: () -> Unit,
) {
    var view: WebView? = null
    var active = true
    var negotiated = false
    var playing = false
    val id = UUID.randomUUID().toString()
    var profile = BrowserStreamLimits()

    fun args(op: String) = JSONObject().put("op", op).put("video", id)
        .put("link", target.link).put("owner", target.owner).put("session", target.session)
        .put("profile", JSONObject()
            .put("width", profile.width).put("height", profile.height)
            .put("fps", profile.fps).put("kbps", profile.kbps))

    @JavascriptInterface fun offer(raw: String) {
        if (raw.length > 65536) return
        scope.launch {
            if (!active || !current()) return@launch
            val answer = runCatching {
                val offer = JSONObject(raw).also { require(it.optString("type") == "offer") }
                DataClient.call(SIGNAL, args("offer").put("offer", offer))
                    .getJSONObject("answer")
            }.getOrNull()
            if (!active || !current()) return@launch
            negotiated = answer != null
            val encoded = JSONObject.quote(answer?.toString() ?: "null")
            view?.evaluateJavascript("window.answer(JSON.parse($encoded))", null)
        }
    }

    @JavascriptInterface fun frame() {
        scope.launch { if (active && current()) onFrame() }
    }

    @JavascriptInterface fun playing(playing: Boolean) {
        scope.launch {
            if (active && current()) {
                this@StreamBridge.playing = playing
                onState(playing)
            }
        }
    }
}

@SuppressLint("SetJavaScriptEnabled")
@Composable
internal fun StreamPlayback(
    target: StreamTarget,
    limits: BrowserStreamLimits,
    turn: StreamTurn,
    onState: (Boolean) -> Unit,
    onFrame: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val scope = rememberCoroutineScope()
    val state by rememberUpdatedState(onState)
    val frame by rememberUpdatedState(onFrame)
    val generation = DataClient.browserGeneration
    val bridge = remember(target, turn, generation) {
        StreamBridge(target, scope, { DataClient.browserGeneration == generation }, { state(it) }, { frame() })
    }
    SideEffect { bridge.profile = limits }
    LaunchedEffect(bridge) {
        delay(3000)
        if (!bridge.playing) state(false)
    }
    LaunchedEffect(bridge, "lease") {
        while (true) {
            delay(800)
            if (bridge.negotiated) {
                val ok = runCatching { DataClient.call(SIGNAL, bridge.args("renew")) }.isSuccess
                if (!ok) {
                    bridge.negotiated = false
                    state(false)
                }
            }
        }
    }
    DisposableEffect(bridge) {
        onDispose {
            bridge.active = false
            bridge.view?.let { view ->
                view.removeJavascriptInterface("BackplaneNative")
                view.stopLoading()
            }
            if (DataClient.browserGeneration == generation) {
                DataClient.scope.launch { runCatching { DataClient.call(SIGNAL, bridge.args("stop")) } }
            }
        }
    }
    key(bridge) {
        AndroidView(
            modifier = modifier,
            onRelease = { view ->
                bridge.view = null
                view.removeJavascriptInterface("BackplaneNative")
                view.destroy()
            },
            factory = { context ->
                val script = runCatching { context.assets.open("stream-playback.js").use { it.readBytes() } }.getOrNull()
                WebView(context).apply {
                    bridge.view = this
                    setBackgroundColor(Color.TRANSPARENT)
                    settings.javaScriptEnabled = true
                    settings.allowFileAccess = false
                    settings.allowContentAccess = false
                    settings.mediaPlaybackRequiresUserGesture = false
                    settings.javaScriptCanOpenWindowsAutomatically = false
                    addJavascriptInterface(bridge, "BackplaneNative")
                    webViewClient = object : WebViewClient() {
                        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = true
                        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse {
                            return if (request.url.toString() == PLAYBACK_ORIGIN + "stream-playback.js" && !request.isForMainFrame && script != null) {
                                WebResourceResponse("text/javascript", "UTF-8", ByteArrayInputStream(script))
                            } else {
                                WebResourceResponse("text/plain", "UTF-8", 403, "Blocked", emptyMap(), ByteArrayInputStream(ByteArray(0)))
                            }
                        }
                    }
                    val nonce = UUID.randomUUID().toString()
                    val configuration = turn.servers().toString().replace("<", "\\u003c")
                    loadDataWithBaseURL(PLAYBACK_ORIGIN, """
                        <!doctype html>
                        <meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'self' 'nonce-$nonce'; style-src 'nonce-$nonce'; media-src blob:">
                        <style nonce="$nonce">body,video{margin:0;width:100vw;height:100vh;overflow:hidden}video{object-fit:contain}</style>
                        <video muted playsinline autoplay></video>
                        <script src="stream-playback.js"></script>
                        <script nonce="$nonce">
                        const video = document.querySelector('video');
                        let resolveAnswer;
                        window.answer = value => {
                            const resolve = resolveAnswer;
                            resolveAnswer = null;
                            if (resolve) resolve(value);
                        };
                        video.addEventListener('playing', () => BackplaneNative.playing(true));
                        video.addEventListener('stalled', () => BackplaneNative.playing(false));
                        if (video.requestVideoFrameCallback) {
                            let reported = 0;
                            function frame(now) {
                                if (now - reported > 250) {
                                    reported = now;
                                    BackplaneNative.frame();
                                }
                                video.requestVideoFrameCallback(frame);
                            }
                            video.requestVideoFrameCallback(frame);
                        }
                        BackplanePlayback.start(video, offer => new Promise(resolve => {
                            resolveAnswer = resolve;
                            BackplaneNative.offer(JSON.stringify(offer));
                        }), {
                            iceServers: $configuration,
                            onState: state => {
                                if (['failed','closed','disconnected'].includes(state)) BackplaneNative.playing(false);
                            }
                        }).catch(() => BackplaneNative.playing(false));
                        </script>
                    """.trimIndent(), "text/html", "UTF-8", null)
                }
            },
        )
    }
}
