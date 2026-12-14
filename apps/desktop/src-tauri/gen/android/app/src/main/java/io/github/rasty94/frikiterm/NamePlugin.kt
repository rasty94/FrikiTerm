package io.github.rasty94.frikiterm

import android.app.Activity
import android.net.Uri
import android.provider.OpenableColumns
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

// Nombre real de un `content://` (el plugin dialog no lo devuelve). Basado en
// `getNameFromUri` de tauri-plugin-dialog (MIT/Apache-2.0).
@TauriPlugin
class NamePlugin(private val activity: Activity) : Plugin(activity) {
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
