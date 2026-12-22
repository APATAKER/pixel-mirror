package com.pixelmirror.companion

import android.app.PendingIntent
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService

/**
 * Quick Settings tile ("Pixel Mirror") providing instant status feedback and 1-tap access
 * to Wireless Debugging settings — especially handy after a Pixel reboot when Android resets
 * Wireless Debugging back to OFF.
 */
class WirelessDebugTileService : TileService() {

    override fun onStartListening() {
        super.onStartListening()
        refreshTile()
    }

    override fun onClick() {
        super.onClick()
        val monitor = DeviceStatusMonitor(applicationContext)
        val status = monitor.readStatus()
        val targetIntent = when (status.readiness) {
            ReadinessState.NEEDS_WIFI -> SettingsNavigator.buildWifiSettingsIntent()
            ReadinessState.NEEDS_DEV_OPTIONS -> SettingsNavigator.buildAboutPhoneIntent()
            ReadinessState.NEEDS_WIRELESS_DEBUGGING,
            ReadinessState.READY_FOR_WINDOWS,
            -> SettingsNavigator.buildWirelessDebuggingIntent()
        }

        // Android 14 (API 34+) requires PendingIntent overload for startActivityAndCollapse.
        val pendingIntent = PendingIntent.getActivity(
            this,
            REQUEST_CODE_TILE_SETTINGS,
            targetIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        startActivityAndCollapse(pendingIntent)
    }

    private fun refreshTile() {
        val tile = qsTile ?: return
        val status = DeviceStatusMonitor(applicationContext).readStatus()
        val isReady = status.readiness == ReadinessState.READY_FOR_WINDOWS

        tile.state = if (isReady) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
        tile.label = getString(R.string.tile_label)
        tile.subtitle = if (isReady) {
            status.wifiIpAddress ?: getString(R.string.tile_subtitle_ready)
        } else {
            getString(R.string.tile_subtitle_off)
        }
        tile.updateTile()
    }

    companion object {
        private const val REQUEST_CODE_TILE_SETTINGS = 1001
    }
}
