package app.omnimea

import android.Manifest
import android.app.Activity
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.view.WindowManager
import androidx.core.app.ActivityCompat
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.util.Locale

@InvokeArg
class WatchArgs {
  lateinit var events: Channel
}

@InvokeArg
class CountsArgs {
  /** All there are: none, and the service stops. */
  var connections: Int = 0
  var tunnels: Int = 0
  /** What is open as the user counts it. */
  var chats: Int = 0
  var terminals: Int = 0
  var files: Int = 0
}

@InvokeArg
class NotifyAgentArgs {
  var hostId: String = ""
  var paneId: String = ""
  var title: String = "Omnimea"
  var body: String = ""
  var level: String = "blocked"
}

@InvokeArg
class SecureArgs {
  var on: Boolean = false
}

/**
 * Connections in the background + local high-priority agent notifications (blocked/done).
 * Tapping an agent alert deep-links straight into that host & tmux pane via MainActivity.
 */
@TauriPlugin
class BackgroundPlugin(private val activity: Activity) : Plugin(activity) {
  companion object {
    const val AGENT_CHANNEL = "agent_alerts"
    /** «Finished» on its own channel: the system settings turn it off or quiet it apart from
     *  «waits for an answer» and errors. */
    const val DONE_CHANNEL = "agent_done"
    const val EXTRA_HOST_ID = "omnimea_host_id"
    const val EXTRA_PANE_ID = "omnimea_pane_id"

    @Volatile
    var events: Channel? = null

    fun send(event: String) {
      events?.send(JSObject().put("event", event))
    }
  }

  @Command
  fun watch(invoke: Invoke) {
    events = invoke.parseArgs(WatchArgs::class.java).events
    invoke.resolve()
  }

  @Command
  fun connections(invoke: Invoke) {
    val c = invoke.parseArgs(CountsArgs::class.java)
    val intent = Intent(activity, ConnectionService::class.java)
      .putExtra("chats", c.chats)
      .putExtra("terminals", c.terminals)
      .putExtra("files", c.files)
      .putExtra("tunnels", c.tunnels)
    try {
      if (c.connections == 0) {
        activity.stopService(intent)
      } else {
        val notify = Manifest.permission.POST_NOTIFICATIONS
        if (Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(activity, notify) != PackageManager.PERMISSION_GRANTED) {
          ActivityCompat.requestPermissions(activity, arrayOf(notify), 0)
        }
        ContextCompat.startForegroundService(activity, intent)
      }
      invoke.resolve()
    } catch (e: Exception) {
      invoke.reject(e.toString())
    }
  }

  @Command
  fun notifyAgent(invoke: Invoke) {
    val args = invoke.parseArgs(NotifyAgentArgs::class.java)
    try {
      val notifyPerm = Manifest.permission.POST_NOTIFICATIONS
      if (Build.VERSION.SDK_INT >= 33 &&
        ContextCompat.checkSelfPermission(activity, notifyPerm) != PackageManager.PERMISSION_GRANTED
      ) {
        invoke.resolve()
        return
      }
      val nm = activity.getSystemService(NotificationManager::class.java)
      val done = args.level != "blocked" && args.level != "error"
      val channel = if (done) DONE_CHANNEL else AGENT_CHANNEL
      if (Build.VERSION.SDK_INT >= 26) {
        val ru = Locale.getDefault().language == "ru"
        val chName = when {
          done && ru -> "Агент закончил"
          done -> "Agent finished"
          ru -> "Агент ждёт ответа или ошибка"
          else -> "Agent needs you or failed"
        }
        nm.createNotificationChannel(NotificationChannel(channel, chName, NotificationManager.IMPORTANCE_HIGH))
      }
      val openIntent = Intent(activity, MainActivity::class.java).apply {
        flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        putExtra(EXTRA_HOST_ID, args.hostId)
        putExtra(EXTRA_PANE_ID, args.paneId)
      }
      val reqCode = (args.hostId + ":" + args.paneId).hashCode() and 0x7fffffff
      val pi = PendingIntent.getActivity(
        activity,
        reqCode,
        openIntent,
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
      )
      val notifId = 1000 + (reqCode % 50000)
      val builder = NotificationCompat.Builder(activity, channel)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(args.title.ifBlank { "Omnimea" })
        .setContentText(args.body)
        .setStyle(NotificationCompat.BigTextStyle().bigText(args.body))
        .setAutoCancel(true)
        .setPriority(if (args.level == "blocked" || args.level == "error") NotificationCompat.PRIORITY_HIGH else NotificationCompat.PRIORITY_DEFAULT)
        .setContentIntent(pi)
      nm.notify(notifId, builder.build())
      invoke.resolve()
    } catch (e: Exception) {
      invoke.reject(e.toString())
    }
  }

  /** The recovery words on screen: no screenshots, recordings or app-switcher preview. */
  @Command
  fun secureScreen(invoke: Invoke) {
    val on = invoke.parseArgs(SecureArgs::class.java).on
    activity.runOnUiThread {
      if (on) {
        activity.window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
      } else {
        activity.window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
      }
    }
    invoke.resolve()
  }

  override fun onStop() = send("background")

  override fun onResume() = send("foreground")
}
