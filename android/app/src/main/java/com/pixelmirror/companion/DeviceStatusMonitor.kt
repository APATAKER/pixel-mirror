package com.pixelmirror.companion

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Build
import android.provider.Settings

/**
 * Reads local Wi-Fi IPv4 and Android Wireless Debugging readiness state using only
 * standard, non-privileged APIs (no root, no ADB permissions required).
 */
class DeviceStatusMonitor(private val context: Context) {

    fun readStatus(): DeviceStatus {
        val (isOnWifi, wifiIp) = readWifiInfo()
        // Android stores Wireless Debugging state in Settings.Global under "adb_wifi_enabled" (API 30+).
        val wirelessDebugEnabled = readGlobalFlag(SETTING_ADB_WIFI_ENABLED)
        val devOptionsEnabled = wirelessDebugEnabled ||
            readGlobalFlag(Settings.Global.DEVELOPMENT_SETTINGS_ENABLED) ||
            readSecureFlag(Settings.Global.DEVELOPMENT_SETTINGS_ENABLED)

        return DeviceStatus(
            deviceModel = Build.MODEL.ifBlank { "Google Pixel" },
            androidVersion = Build.VERSION.RELEASE.ifBlank { Build.VERSION.SDK_INT.toString() },
            sdkInt = Build.VERSION.SDK_INT,
            isOnWifi = isOnWifi,
            wifiIpAddress = wifiIp,
            developerOptionsEnabled = devOptionsEnabled,
            wirelessDebuggingEnabled = wirelessDebugEnabled,
        )
    }

    private fun readWifiInfo(): Pair<Boolean, String?> {
        val cm = context.getSystemService(ConnectivityManager::class.java)
            ?: return Pair(false, null)

        val activeNetwork = cm.activeNetwork ?: return Pair(false, null)
        val caps = cm.getNetworkCapabilities(activeNetwork) ?: return Pair(false, null)
        if (!caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) {
            return Pair(false, null)
        }

        val linkProps = cm.getLinkProperties(activeNetwork)
        val ipv4 = linkProps?.linkAddresses
            ?.map { it.address }
            ?.let { selectLanIpv4Address(it) }

        return Pair(true, ipv4)
    }

    private fun readGlobalFlag(key: String): Boolean {
        return try {
            Settings.Global.getInt(context.contentResolver, key, 0) == 1
        } catch (_: SecurityException) {
            false
        }
    }

    private fun readSecureFlag(key: String): Boolean {
        return try {
            Settings.Secure.getInt(context.contentResolver, key, 0) == 1
        } catch (_: SecurityException) {
            false
        }
    }

    companion object {
        const val SETTING_ADB_WIFI_ENABLED = "adb_wifi_enabled"
    }
}
