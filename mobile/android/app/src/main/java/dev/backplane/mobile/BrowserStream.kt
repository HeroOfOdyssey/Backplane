package dev.backplane.mobile

/** Per-device preferences for the remote browser. Keep the ranges in sync with the desktop policy. */
internal enum class BrowserStreamPreset { Automatic, DataSaver, Balanced, Responsive, HighQuality, Custom }

internal data class BrowserStreamLimits(
    val kbps: Int = 8000,
    val width: Int = 1920,
    val height: Int = 1080,
    val fps: Int = 30,
    val quality: Int = 80,
    val idleMs: Int = 700,
    val adaptiveFps: Boolean = true,
    val pauseHidden: Boolean = true,
    val sharpIdle: Boolean = true,
) {
    fun bounded() = copy(
        kbps = kbps.coerceIn(128, 100000),
        width = width.coerceIn(160, 3840),
        height = height.coerceIn(120, 2160),
        fps = fps.coerceIn(1, 60),
        quality = quality.coerceIn(15, 95),
        idleMs = idleMs.coerceIn(100, 10000),
    )
}

internal data class BrowserStreamPrefs(
    val preset: BrowserStreamPreset = BrowserStreamPreset.Automatic,
    val custom: BrowserStreamLimits = BrowserStreamLimits(),
) {
    val limits: BrowserStreamLimits
        get() = when (preset) {
            BrowserStreamPreset.Automatic -> BrowserStreamLimits()
            BrowserStreamPreset.DataSaver -> BrowserStreamLimits(1200, 960, 540, 15, 65)
            BrowserStreamPreset.Balanced -> BrowserStreamLimits(5000, 1600, 900, 30, 78)
            BrowserStreamPreset.Responsive -> BrowserStreamLimits(8000, 1600, 900, 60, 72)
            BrowserStreamPreset.HighQuality -> BrowserStreamLimits(16000, 2560, 1440, 60, 92)
            BrowserStreamPreset.Custom -> custom.bounded()
        }
}

internal data class BrowserFramePlan(val intervalMs: Long, val width: Int, val height: Int, val quality: Int, val kbps: Int)

/** Time values are monotonic milliseconds. Only frame responses can change the link estimate. */
internal class BrowserStreamPolicy {
    private var inputAt: Long? = null
    private var changeAt: Long? = null
    private var deliveryAt: Long? = null
    private var lastBytes = 0
    private var deliveryKbps = 0
    private var failures = 0

    fun input(now: Long) { inputAt = now }
    fun change(now: Long) { changeAt = now }
    fun failed() { failures = (failures + 1).coerceAtMost(5) }

    private fun freshDelivery(now: Long) = deliveryAt?.takeIf { now - it < 10000 }?.let { deliveryKbps }

    fun received(now: Long, elapsedMs: Long, bytes: Int, changed: Boolean) {
        failures = 0
        lastBytes = bytes
        if (changed) change(now)
        if (bytes < 4096) return
        val sample = (bytes * 8L / elapsedMs.coerceAtLeast(1)).coerceIn(64, 100000).toInt()
        deliveryKbps = freshDelivery(now)?.let { previous ->
            if (sample < previous) (previous + 3 * sample) / 4 else (7 * previous + sample) / 8
        } ?: sample
        deliveryAt = now
    }

    fun plan(prefs: BrowserStreamPrefs, visible: Boolean, now: Long): BrowserFramePlan? {
        val limits = prefs.limits
        if (!visible && limits.pauseHidden) return null
        val active = visible && inputAt?.let { now - it < 850 } == true
        val changing = visible && changeAt?.let { now - it < 550 } == true
        val bitrate = freshDelivery(now)?.let { (it * 4 / 5).coerceIn(128, limits.kbps) } ?: limits.kbps
        val (scale, linkFps, compression) = when {
            bitrate <= 500 -> Triple(40, 10, 24)
            bitrate <= 1200 -> Triple(55, 15, 18)
            bitrate <= 3000 -> Triple(75, 24, 10)
            else -> Triple(100, 60, 0)
        }
        val fps = minOf(limits.fps, linkFps)
        val activityGap = when {
            !visible || (limits.adaptiveFps && !active && !changing) -> limits.idleMs.toLong()
            limits.adaptiveFps && !active -> 84L
            else -> 0L
        }
        val minGap = (1000L + fps - 1) / fps
        val dataGap = (lastBytes * 8L + bitrate - 1) / bitrate
        val retryGap = if (failures == 0) 0L else 200L shl (failures - 1)
        val sharp = visible && !active && !changing && limits.sharpIdle
        val size = if (sharp) 100 else scale
        return BrowserFramePlan(
            maxOf(maxOf(minGap, activityGap), maxOf(dataGap, retryGap)),
            (limits.width * size / 100).coerceAtLeast(160),
            (limits.height * size / 100).coerceAtLeast(120),
            if (sharp) limits.quality else (limits.quality - compression).coerceAtLeast(15),
            bitrate,
        )
    }
}
