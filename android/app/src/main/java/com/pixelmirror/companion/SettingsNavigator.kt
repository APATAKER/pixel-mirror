package com.pixelmirror.companion

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.provider.Settings

/**
 * Builds Android Settings deep-link intents so the user can jump directly to
 * Wireless Debugging, Developer Options, About Phone, or Wi-Fi settings in one tap.
 */
object SettingsNavigator {

    private const val EXTRA_FRAGMENT_ARG_KEY = ":settings:fragment_args_key"
    private const val EXTRA_SHOW_FRAGMENT_ARGUMENTS = ":settings:show_fragment_args"
    private const val WIRELESS_DEBUGGING_PREF_KEY = "toggle_adb_wireless"

    /**
     * Builds an Intent that opens Developer Options and highlights the "Wireless debugging" row
     * on Pixel / AOSP Settings.
     */
    fun buildWirelessDebuggingIntent(): Intent {
        val highlightArgs = Bundle().apply {
            putString(EXTRA_FRAGMENT_ARG_KEY, WIRELESS_DEBUGGING_PREF_KEY)
        }
        return Intent(Settings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS).apply {
            putExtra(EXTRA_FRAGMENT_ARG_KEY, WIRELESS_DEBUGGING_PREF_KEY)
            putExtra(EXTRA_SHOW_FRAGMENT_ARGUMENTS, highlightArgs)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
    }

    fun buildWifiSettingsIntent(): Intent {
        return Intent(Settings.ACTION_WIFI_SETTINGS).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
    }

    fun buildAboutPhoneIntent(): Intent {
        return Intent(Settings.ACTION_DEVICE_INFO_SETTINGS).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
    }

    fun openForReadiness(context: Context, readiness: ReadinessState) {
        val intent = when (readiness) {
            ReadinessState.NEEDS_WIFI -> buildWifiSettingsIntent()
            ReadinessState.NEEDS_DEV_OPTIONS -> buildAboutPhoneIntent()
            ReadinessState.NEEDS_WIRELESS_DEBUGGING,
            ReadinessState.READY_FOR_WINDOWS,
            -> buildWirelessDebuggingIntent()
        }
        startSafely(context, intent)
    }

    fun openWirelessDebugging(context: Context) {
        startSafely(context, buildWirelessDebuggingIntent())
    }

    fun openAboutPhone(context: Context) {
        startSafely(context, buildAboutPhoneIntent())
    }

    fun openWifiSettings(context: Context) {
        startSafely(context, buildWifiSettingsIntent())
    }

    private fun startSafely(context: Context, primaryIntent: Intent) {
        try {
            context.startActivity(primaryIntent)
        } catch (_: ActivityNotFoundException) {
            val fallback = Intent(Settings.ACTION_SETTINGS).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            context.startActivity(fallback)
        }
    }
}
