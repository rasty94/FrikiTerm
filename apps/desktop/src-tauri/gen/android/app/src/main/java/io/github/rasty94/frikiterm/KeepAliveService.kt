package io.github.rasty94.frikiterm

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.Process
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat

// Servicio en primer plano mientras haya sesiones abiertas: sin él, Android 15 corta la red de la
// app a los pocos segundos de pasar a segundo plano y las sesiones SSH se caen.
class KeepAliveService : Service() {
  companion object {
    const val EXTRA_COUNT = "count"
    const val EXTRA_CHANNEL = "channel"
    const val EXTRA_TEXT = "text"
    private const val CHANNEL = "sessions"
    private const val ID = 1
  }

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val n = intent?.getIntExtra(EXTRA_COUNT, 1) ?: 1
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      getSystemService(NotificationManager::class.java).createNotificationChannel(
        NotificationChannel(
          CHANNEL,
          intent?.getStringExtra(EXTRA_CHANNEL)?.ifEmpty { null } ?: "FrikiTerm",
          NotificationManager.IMPORTANCE_LOW
        )
      )
    }
    val open = PendingIntent.getActivity(
      this, 0,
      Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
    )
    // El texto llega traducido desde Rust (idioma elegido en la app, no el del sistema).
    val text = intent?.getStringExtra(EXTRA_TEXT)?.ifEmpty { null } ?: "$n"
    val notif = NotificationCompat.Builder(this, CHANNEL)
      .setSmallIcon(R.drawable.ic_stat_session)
      .setContentTitle("FrikiTerm")
      .setContentText(text)
      .setContentIntent(open)
      .setOngoing(true)
      .setSilent(true)
      .build()
    val type = if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE else 0
    ServiceCompat.startForeground(this, ID, notif, type)
    // Si el sistema mata el proceso, las sesiones ya no existen: no tiene sentido recrearlo.
    return START_NOT_STICKY
  }

  // Quitar la app de Recientes cierra las sesiones, como sin servicio: si no, seguirían vivas
  // sin interfaz desde la que verlas ni cerrarlas.
  override fun onTaskRemoved(rootIntent: Intent?) {
    stopSelf()
    Process.killProcess(Process.myPid())
  }
}
