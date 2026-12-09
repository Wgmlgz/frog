package com.wgmlgz.frog.tvpython

import android.app.Activity
import android.app.AlertDialog
import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.widget.RemoteViews
import org.json.JSONObject
import java.io.File
import kotlin.concurrent.thread

private object GateWidgetNative {
    init { System.loadLibrary("frog_lib") }
    external fun gateIds(configPath: String): String
    external fun openGates(configPath: String, confirmedIds: String): String
}

class AllGatesWidgetProvider : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, widgetIds: IntArray) {
        val intent = Intent(context, OpenAllGatesActivity::class.java)
        val tap = PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_IMMUTABLE)
        val views = RemoteViews(context.packageName, R.layout.all_gates_widget)
        views.setOnClickPendingIntent(R.id.all_gates_widget, tap)
        manager.updateAppWidget(widgetIds, views)
    }
}

class OpenAllGatesActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState != null || opening) {
            finish()
            return
        }

        val config = File(dataDir, "frog.toml")
        val response = try {
            JSONObject(GateWidgetNative.gateIds(config.absolutePath))
        } catch (_: Exception) {
            showMessage(getString(R.string.all_gates_widget_unavailable))
            return
        }
        val ids = response.optJSONArray("ids")
        if (ids == null || ids.length() == 0) {
            showMessage(response.optString("error", getString(R.string.all_gates_widget_unavailable)))
            return
        }

        AlertDialog.Builder(this)
            .setTitle(R.string.all_gates_widget_confirm_title)
            .setMessage(resources.getQuantityString(R.plurals.all_gates_widget_confirm_count, ids.length(), ids.length()))
            .setNegativeButton(android.R.string.cancel) { _, _ -> finish() }
            .setPositiveButton(R.string.all_gates_widget_title) { _, _ -> open(config, ids.toString()) }
            .setOnCancelListener { finish() }
            .show()
    }

    private fun open(config: File, ids: String) {
        if (opening) {
            finish()
            return
        }
        opening = true
        val progress = AlertDialog.Builder(this)
            .setMessage(R.string.all_gates_widget_sending)
            .setCancelable(false)
            .show()
        thread(name = "Frog open gates") {
            val result = try {
                val response = JSONObject(GateWidgetNative.openGates(config.absolutePath, ids))
                if (response.has("error")) response.getString("error")
                else getString(R.string.all_gates_widget_result, response.getInt("accepted"), response.getInt("total"))
            } catch (_: Exception) {
                getString(R.string.all_gates_widget_unavailable)
            }
            runOnUiThread {
                opening = false
                if (!isFinishing && !isDestroyed) {
                    progress.dismiss()
                    showMessage(result)
                }
            }
        }
    }

    private fun showMessage(message: String) {
        AlertDialog.Builder(this)
            .setTitle(R.string.all_gates_widget_title)
            .setMessage(message)
            .setPositiveButton(android.R.string.ok) { _, _ -> finish() }
            .setOnCancelListener { finish() }
            .show()
    }

    private companion object {
        var opening = false
    }
}
