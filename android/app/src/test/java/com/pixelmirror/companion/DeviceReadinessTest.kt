package com.pixelmirror.companion

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.net.InetAddress

class DeviceReadinessTest {

    @Test
    fun `returns NEEDS_WIFI when not on Wi-Fi even if debugging is enabled`() {
        val state = evaluateReadiness(
            isOnWifi = false,
            wifiIpAddress = "192.168.1.42",
            developerOptionsEnabled = true,
            wirelessDebuggingEnabled = true,
        )
        assertEquals(ReadinessState.NEEDS_WIFI, state)
    }

    @Test
    fun `returns NEEDS_WIFI when Wi-Fi IP is missing`() {
        val state = evaluateReadiness(
            isOnWifi = true,
            wifiIpAddress = null,
            developerOptionsEnabled = true,
            wirelessDebuggingEnabled = true,
        )
        assertEquals(ReadinessState.NEEDS_WIFI, state)
    }

    @Test
    fun `returns NEEDS_DEV_OPTIONS when on Wi-Fi but developer options are disabled`() {
        val state = evaluateReadiness(
            isOnWifi = true,
            wifiIpAddress = "192.168.1.42",
            developerOptionsEnabled = false,
            wirelessDebuggingEnabled = false,
        )
        assertEquals(ReadinessState.NEEDS_DEV_OPTIONS, state)
    }

    @Test
    fun `returns NEEDS_WIRELESS_DEBUGGING when developer options are on but wireless debug is off`() {
        val state = evaluateReadiness(
            isOnWifi = true,
            wifiIpAddress = "192.168.1.42",
            developerOptionsEnabled = true,
            wirelessDebuggingEnabled = false,
        )
        assertEquals(ReadinessState.NEEDS_WIRELESS_DEBUGGING, state)
    }

    @Test
    fun `returns READY_FOR_WINDOWS when all prerequisites are satisfied`() {
        val status = DeviceStatus(
            deviceModel = "Pixel 10",
            androidVersion = "16",
            sdkInt = 36,
            isOnWifi = true,
            wifiIpAddress = "192.168.1.42",
            developerOptionsEnabled = true,
            wirelessDebuggingEnabled = true,
        )
        assertEquals(ReadinessState.READY_FOR_WINDOWS, status.readiness)
    }

    @Test
    fun `selectLanIpv4Address skips loopback, link-local, and IPv6 addresses`() {
        val candidates = listOf(
            InetAddress.getByName("127.0.0.1"),
            InetAddress.getByName("169.254.10.20"),
            InetAddress.getByName("fe80::1"),
            InetAddress.getByName("2001:db8::1"),
            InetAddress.getByName("192.168.1.99"),
        )
        assertEquals("192.168.1.99", selectLanIpv4Address(candidates))
    }

    @Test
    fun `selectLanIpv4Address returns null when no LAN IPv4 is present`() {
        val candidates = listOf(
            InetAddress.getByName("127.0.0.1"),
            InetAddress.getByName("fe80::1"),
        )
        assertNull(selectLanIpv4Address(candidates))
    }
}
