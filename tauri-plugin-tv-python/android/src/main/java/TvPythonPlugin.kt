package com.wgmlgz.frog.tvpython

import android.app.Activity
import android.content.pm.PackageManager
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.os.BatteryManager
import android.provider.Settings
import android.webkit.WebView
import androidx.core.content.FileProvider
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import com.chaquo.python.Python
import com.chaquo.python.android.AndroidPlatform
import java.io.File
import java.util.concurrent.Executors

@InvokeArg
class RequestArgs {
    lateinit var json: String
}

object TvPythonBridge {
    @Synchronized
    fun request(context: Context, json: String): String {
        if (!Python.isStarted()) Python.start(AndroidPlatform(context.applicationContext))
        val bridge = Python.getInstance().getModule("remote_bridge").get("mobile_bridge")
            ?: throw IllegalStateException("Python remote bridge is unavailable")
        return bridge.callAttr("request_json", json).toString()
    }
}

// API 37 permission name kept as a string so we can compile against the stable API 36 SDK.
private const val LOCAL_NETWORK_PERMISSION = "android.permission.ACCESS_LOCAL_NETWORK"

class FrogUpdateFileProvider : FileProvider()

@TauriPlugin
class TvPythonPlugin(private val activity: Activity) : Plugin(activity) {
    @Command
    fun openPixelHostSettings(invoke: Invoke) {
        activity.runOnUiThread {
            try {
                activity.startActivity(Intent(activity, PixelHostSettingsActivity::class.java))
                invoke.resolve()
            } catch (error: Exception) {
                invoke.reject(error.message ?: "Could not open Pixel Call Server settings")
            }
        }
    }

    private val worker = Executors.newSingleThreadExecutor()
    private val multicastLock by lazy {
        val wifi = activity.applicationContext.getSystemService(WifiManager::class.java)
        wifi.createMulticastLock("frog-discovery")
    }

    @Command
    @Synchronized
    fun acquireMulticast(invoke: Invoke) {
        try {
            multicastLock.acquire()
            invoke.resolve()
        } catch (error: Exception) {
            invoke.reject(error.message ?: "Could not enable Wi-Fi discovery")
        }
    }

    @Command
    @Synchronized
    fun releaseMulticast(invoke: Invoke) {
        if (multicastLock.isHeld) multicastLock.release()
        invoke.resolve()
    }

    override fun load(webView: WebView) {
        if (Build.VERSION.SDK_INT >= 37 && activity.applicationInfo.targetSdkVersion >= 37 &&
            activity.checkSelfPermission(LOCAL_NETWORK_PERMISSION) != PackageManager.PERMISSION_GRANTED) {
            activity.requestPermissions(arrayOf(LOCAL_NETWORK_PERMISSION), 3701)
        }
    }

    @Command
    fun installUpdate(invoke: Invoke) {
        activity.runOnUiThread {
            try {
                val allowed = Build.VERSION.SDK_INT < 26 || activity.packageManager.canRequestPackageInstalls()
                if (allowed) {
                    val apk = File(activity.cacheDir, "updates/frog-android-arm64.apk")
                    val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.updates", apk)
                    activity.startActivity(
                        Intent(Intent.ACTION_VIEW)
                            .setDataAndType(uri, "application/vnd.android.package-archive")
                            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    )
                } else {
                    activity.startActivity(
                        Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${activity.packageName}"))
                    )
                }
                invoke.resolve(JSObject().apply { put("opened", allowed) })
            } catch (error: Exception) {
                invoke.reject(error.message ?: "Could not open the Frog installer")
            }
        }
    }

    @Command
    fun batteryStatus(invoke: Invoke) {
        val manager = activity.getSystemService(BatteryManager::class.java)
        val percent = manager?.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY)
        val response = JSObject()
        if (manager != null && percent != null && percent in 0..100) {
            response.put("battery", JSObject().apply {
                put("percent", percent)
                put("charging", manager.isCharging)
            })
        }
        invoke.resolve(response)
    }

    @Command
    fun refreshWidgets(invoke: Invoke) {
        AllLightsWidgetProvider.enqueue(activity.applicationContext, false)
        WidgetUi.refreshAll(activity.applicationContext)
        invoke.resolve()
    }

    @Command
    fun readClipboardText(invoke: Invoke) {
        try {
            val manager = activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            val clip = manager.primaryClip
            if (clip == null || clip.itemCount == 0) {
                invoke.reject("Clipboard is empty")
                return
            }
            val content = clip.getItemAt(0).coerceToText(activity).toString()
            val result = JSObject()
            result.put("text", content)
            invoke.resolve(result)
        } catch (error: Exception) {
            invoke.reject(error.message ?: "Clipboard read failed")
        }
    }

    @Command
    fun request(invoke: Invoke) {
        val args = invoke.parseArgs(RequestArgs::class.java)
        worker.execute {
            try {
                val response = TvPythonBridge.request(activity.applicationContext, args.json)
                val result = JSObject()
                result.put("json", response)
                invoke.resolve(result)
            } catch (error: Exception) {
                invoke.reject(error.message ?: "TV Python bridge failed")
            }
        }
    }
}
