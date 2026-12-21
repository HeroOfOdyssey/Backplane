package dev.backplane.mobile

import org.junit.Assert.*
import org.junit.Test

class BrowserStreamTest {
    @Test fun idleBackgroundAndInputUseDifferentRates() {
        val policy = BrowserStreamPolicy()
        val prefs = BrowserStreamPrefs()
        assertNull(policy.plan(prefs, false, 1000))
        assertEquals(700L, policy.plan(prefs, true, 1000)!!.intervalMs)
        policy.change(1000)
        assertEquals(84L, policy.plan(prefs, true, 1000)!!.intervalMs)
        policy.input(1000)
        assertEquals(34L, policy.plan(prefs, true, 1000)!!.intervalMs)
        assertEquals(700L, policy.plan(prefs, true, 2000)!!.intervalMs)
    }

    @Test fun slowLinkReducesActiveQualityAndIdleRestoresDetail() {
        val policy = BrowserStreamPolicy()
        val prefs = BrowserStreamPrefs()
        policy.input(1000)
        policy.received(1200, 200, 16000, true)
        val active = policy.plan(prefs, true, 1200)!!
        assertTrue(active.width < prefs.limits.width)
        assertTrue(active.quality < prefs.limits.quality)
        assertTrue(active.intervalMs >= 200)
        val idle = policy.plan(prefs, true, 2000)!!
        assertEquals(prefs.limits.width, idle.width)
        assertEquals(prefs.limits.quality, idle.quality)
    }

    @Test fun customPollsWhenHiddenOnlyWhenConfigured() {
        val policy = BrowserStreamPolicy()
        val prefs = BrowserStreamPrefs(BrowserStreamPreset.Custom, BrowserStreamLimits(pauseHidden = false, idleMs = 1200))
        assertEquals(1200L, policy.plan(prefs, false, 1000)!!.intervalMs)
        assertNull(policy.plan(prefs.copy(custom = prefs.custom.copy(pauseHidden = true)), false, 1000))
    }
}
