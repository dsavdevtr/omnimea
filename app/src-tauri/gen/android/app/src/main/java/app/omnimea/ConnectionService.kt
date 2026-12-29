package app.omnimea

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import java.util.Locale

/**
 * Keeps the app's process running while SSH sessions, file panels or tunnels are open, so they
 * survive switching to another app. Started and stopped by BackgroundPlugin with the counts;
 * the notification shows them and has "Disconnect all".
 */
class ConnectionService : Service() {
  companion object {
    const val DISCONNECT = "app.omnimea.DISCONNECT"
    const val CHANNEL = "connections"
  }

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    if (intent?.action == DISCONNECT) {
      BackgroundPlugin.send("disconnect")
      return START_NOT_STICKY
    }
    val type = if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE else 0
    ServiceCompat.startForeground(this, 1, notification(intent), type)
    return START_NOT_STICKY
  }

  private fun notification(counts: Intent?): Notification {
    val ru = Locale.getDefault().language == "ru"
    if (Build.VERSION.SDK_INT >= 26) {
      val name = if (ru) "Подключения" else "Connections"
      getSystemService(NotificationManager::class.java)
        .createNotificationChannel(NotificationChannel(CHANNEL, name, NotificationManager.IMPORTANCE_LOW))
    }
    val app = packageManager.getLaunchIntentForPackage(packageName) ?: Intent(this, MainActivity::class.java)
    val open = PendingIntent.getActivity(this, 0, app, PendingIntent.FLAG_IMMUTABLE)
    val stop = Intent(this, ConnectionService::class.java).setAction(DISCONNECT)
    val disconnect = PendingIntent.getService(this, 1, stop, PendingIntent.FLAG_IMMUTABLE)
    val text = listOf(
      Triple("chats", "Чатов", "Chats"),
      Triple("terminals", "Терминалов", "Terminals"),
      Triple("files", "Панелей файлов", "File panels"),
      Triple("tunnels", "Туннелей", "Tunnels"),
    ).map { (key, inRu, inEn) -> (if (ru) inRu else inEn) to (counts?.getIntExtra(key, 0) ?: 0) }
      .filter { it.second > 0 }
      .joinToString(" · ") { "${it.first}: ${it.second}" }
      .ifEmpty { if (ru) "Подключение к серверу" else "Connected to a server" }
    return NotificationCompat.Builder(this, CHANNEL)
      .setSmallIcon(R.drawable.ic_notification)
      .setContentTitle("Omnimea")
      .setContentText(text)
      .setOngoing(true)
      .setSilent(true)
      .setContentIntent(open)
      .addAction(0, if (ru) "Отключить всё" else "Disconnect all", disconnect)
      .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
      .build()
  }
}
