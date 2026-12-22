package com.pixelmirror.companion

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.pixelmirror.companion.ui.CompanionScreen
import com.pixelmirror.companion.ui.theme.PixelMirrorTheme

/**
 * Minimal entry activity for Pixel Mirror Companion.
 * Refreshes Wi-Fi & Wireless Debugging readiness every time the user returns from Android Settings.
 */
class MainActivity : ComponentActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()

        val monitor = DeviceStatusMonitor(applicationContext)

        setContent {
            PixelMirrorTheme {
                var status by remember { mutableStateOf(monitor.readStatus()) }
                val lifecycleOwner = LocalLifecycleOwner.current

                DisposableEffect(lifecycleOwner) {
                    val observer = LifecycleEventObserver { _, event ->
                        if (event == Lifecycle.Event.ON_RESUME) {
                            status = monitor.readStatus()
                        }
                    }
                    lifecycleOwner.lifecycle.addObserver(observer)
                    onDispose {
                        lifecycleOwner.lifecycle.removeObserver(observer)
                    }
                }

                CompanionScreen(
                    status = status,
                    onRefresh = { status = monitor.readStatus() },
                    onOpenWirelessDebugging = {
                        SettingsNavigator.openWirelessDebugging(this@MainActivity)
                    },
                    onOpenWifiSettings = {
                        SettingsNavigator.openWifiSettings(this@MainActivity)
                    },
                    onOpenAboutPhone = {
                        SettingsNavigator.openAboutPhone(this@MainActivity)
                    },
                )
            }
        }
    }
}
