package com.pixelmirror.companion

import java.net.Inet4Address
import java.net.InetAddress

/**
 * High-level readiness states for connecting the Pixel to the Windows Pixel Mirror app
 * over Android's built-in Wireless Debugging (TLS + mDNS).
 */
enum class ReadinessState {
    NEEDS_WIFI,
    NEEDS_DEV_OPTIONS,
    NEEDS_WIRELESS_DEBUGGING,
    READY_FOR_WINDOWS,
}

/**
 * Snapshot of the local device state shown in the companion UI and Quick Settings tile.
 */
data class DeviceStatus(
    val deviceModel: String,
    val androidVersion: String,
    val sdkInt: Int,
    val isOnWifi: Boolean,
    val wifiIpAddress: String?,
    val developerOptionsEnabled: Boolean,
    val wirelessDebuggingEnabled: Boolean,
) {
    val readiness: ReadinessState
        get() = evaluateReadiness(
            isOnWifi = isOnWifi,
            wifiIpAddress = wifiIpAddress,
            developerOptionsEnabled = developerOptionsEnabled,
            wirelessDebuggingEnabled = wirelessDebuggingEnabled,
        )
}

/**
 * Evaluates readiness in strict prerequisite order so the UI guides the user
 * one concrete step at a time.
 */
fun evaluateReadiness(
    isOnWifi: Boolean,
    wifiIpAddress: String?,
    developerOptionsEnabled: Boolean,
    wirelessDebuggingEnabled: Boolean,
): ReadinessState {
    if (!isOnWifi || wifiIpAddress.isNullOrBlank()) {
        return ReadinessState.NEEDS_WIFI
    }
    if (!developerOptionsEnabled) {
        return ReadinessState.NEEDS_DEV_OPTIONS
    }
    if (!wirelessDebuggingEnabled) {
        return ReadinessState.NEEDS_WIRELESS_DEBUGGING
    }
    return ReadinessState.READY_FOR_WINDOWS
}

/**
 * Selects the best local LAN IPv4 address from a network interface's address list,
 * filtering out loopback, link-local (169.254.x.x), and IPv6 addresses.
 */
fun selectLanIpv4Address(addresses: Iterable<InetAddress>): String? {
    return addresses
        .filterIsInstance<Inet4Address>()
        .firstOrNull { addr ->
            !addr.isLoopbackAddress && !addr.isLinkLocalAddress && !addr.isAnyLocalAddress
        }
        ?.hostAddress
}
