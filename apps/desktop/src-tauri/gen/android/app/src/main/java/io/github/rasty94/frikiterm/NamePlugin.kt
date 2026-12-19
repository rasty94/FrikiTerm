package io.github.rasty94.frikiterm

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class NameArgs {
  lateinit var uri: String
}

@InvokeArg
class KeepAliveArgs {
  var count: Int = 0
  var channel: String = ""
  var text: String = ""
}

// Nombre real de un `content://` (el plugin dialog no lo devuelve). Basado en
// `getNameFromUri` de tauri-plugin-dialog (MIT/Apache-2.0).
@TauriPlugin
class NamePlugin(private val activity: Activity) : Plugin(activity) {
  private var askedNotifications = false

  // Con sesiones abiertas, servicio en primer plano (con su notificación); sin ninguna, se para.
  @Command
  fun keepAlive(invoke: Invoke) {
    val args = invoke.parseArgs(KeepAliveArgs::class.java)
    val n = args.count
    val intent = Intent(activity, KeepAliveService::class.java)
    try {
      if (n > 0) {
        // Sin el permiso (Android 13+) el servicio funciona igual, pero la notificación no se ve.
        if (Build.VERSION.SDK_INT >= 33 && !askedNotifications &&
          ContextCompat.checkSelfPermission(activity, Manifest.permission.POST_NOTIFICATIONS) !=
          PackageManager.PERMISSION_GRANTED
        ) {
          askedNotifications = true
          ActivityCompat.requestPermissions(activity, arrayOf(Manifest.permission.POST_NOTIFICATIONS), 0)
        }
        ContextCompat.startForegroundService(
          activity,
          intent.putExtra(KeepAliveService.EXTRA_COUNT, n)
            .putExtra(KeepAliveService.EXTRA_CHANNEL, args.channel)
            .putExtra(KeepAliveService.EXTRA_TEXT, args.text)
        )
      } else {
        activity.stopService(intent)
      }
      invoke.resolve()
    } catch (e: Exception) {
      // p. ej. ForegroundServiceStartNotAllowedException si la app ya no está en primer plano.
      invoke.reject(e.toString())
    }
  }

  @Command
  fun moveTaskToBack(invoke: Invoke) {
    activity.runOnUiThread { activity.moveTaskToBack(true) }
    invoke.resolve()
  }

  @Command
  fun getDisplayName(invoke: Invoke) {
    val args = invoke.parseArgs(NameArgs::class.java)
    val name = try {
      activity.contentResolver
        .query(Uri.parse(args.uri), arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
        ?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
    } catch (e: Exception) {
      null
    }
    val res = JSObject()
    res.put("name", name)
    invoke.resolve(res)
  }
}
