package com.wgmlgz.frog.tvpython

import android.Manifest
import android.app.Activity
import android.app.role.RoleManager
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import dev.pixelcall.screening.CallService
import dev.pixelcall.screening.DialActivity
import dev.pixelcall.screening.SmsProvider
import dev.pixelcall.screening.StopReceiver

class PixelHostSettingsActivity : Activity() {
    private lateinit var form: LinearLayout

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        title = "Pixel Call Server"
        form = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val padding = (24 * resources.displayMetrics.density).toInt()
            setPadding(padding, padding, padding, padding)
        }
        setContentView(form)
    }

    override fun onResume() {
        super.onResume()
        showSettings()
    }

    override fun onRequestPermissionsResult(code: Int, permissions: Array<String>, results: IntArray) {
        super.onRequestPermissionsResult(code, permissions, results)
        showSettings()
    }

    private fun showSettings() {
        form.removeAllViews()
        label("Pixel Call Server")
        if (Build.VERSION.SDK_INT < 35 || !packageManager.hasSystemFeature(PackageManager.FEATURE_TELEPHONY)) {
            label("Hosting requires a compatible phone running Android 15 or later.")
            return
        }
        val roles = getSystemService(RoleManager::class.java)
        if (!roles.isRoleAvailable(RoleManager.ROLE_DIALER)) {
            label("The Phone role is unavailable on this device.")
            return
        }
        if (!roles.isRoleHeld(RoleManager.ROLE_DIALER)) {
            label("Enable hosting only on the Pixel that receives the carrier calls and SMS. Frog handles incoming call notifications silently while it is the default Phone app.")
            button("Enable Pixel Call Server") {
                for (component in listOf(DialActivity::class.java, CallService::class.java,
                    SmsProvider::class.java, StopReceiver::class.java)) {
                    packageManager.setComponentEnabledSetting(ComponentName(this, component),
                        PackageManager.COMPONENT_ENABLED_STATE_ENABLED, PackageManager.DONT_KILL_APP)
                }
                startActivityForResult(roles.createRequestRoleIntent(RoleManager.ROLE_DIALER), 2)
            }
            return
        }
        label("Frog is the default Phone app. Use authorized ADB and pixel-calls/provision.py on your computer to start the call audio service. Rerun provisioning after restarting the Pixel.")
        val missing = arrayOf(Manifest.permission.READ_SMS, Manifest.permission.SEND_SMS,
            Manifest.permission.POST_NOTIFICATIONS)
            .filter { checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }
        if (missing.isNotEmpty()) button("Grant SMS and notification permissions") {
            requestPermissions(missing.toTypedArray(), 1)
        }
        button("Change default Phone app") {
            startActivity(Intent(Settings.ACTION_MANAGE_DEFAULT_APPS_SETTINGS))
        }
    }

    private fun label(text: String) {
        form.addView(TextView(this).apply { this.text = text })
    }

    private fun button(text: String, onClick: () -> Unit) {
        form.addView(Button(this).apply {
            this.text = text
            setOnClickListener { onClick() }
        })
    }
}
