package app.omnimea

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.OpenableColumns
import android.provider.Settings
import android.util.Base64
import android.webkit.MimeTypeMap
import android.webkit.WebView
import androidx.activity.result.ActivityResult
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import java.io.File
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.ByteArrayOutputStream
import java.io.FileNotFoundException
import java.io.InputStream
import kotlin.concurrent.thread

@InvokeArg
class UriArgs {
  lateinit var uri: String
}

@InvokeArg
class WriteArgs {
  lateinit var uri: String
  lateinit var data: String
}

@InvokeArg
class OpenFileArgs {
  lateinit var path: String
  var choose: Boolean = false
}

@InvokeArg
class OpenUrlArgs {
  var url: String = ""
}

/**
 * A vault file another app keeps: picked once through the system's file picker with lasting
 * read and write access (the Nextcloud app, a Syncthing folder), then read and written whole by
 * the Rust side (app/src-tauri/src/document.rs); the other app syncs it. Also a file handed over
 * with "Open with" or "Share" (`received`). Reads and writes run off the main thread: a document
 * provider may download first.
 */
@TauriPlugin
class DocumentPlugin(private val activity: Activity) : Plugin(activity) {
  /** Same limit as the vault reader. */
  private val maxFile = 256 shl 20

  /** The file handed over by the intent that started or reached the app. */
  @Volatile
  private var handed: Uri? = null

  override fun load(webView: WebView) {
    handed = uriOf(activity.intent)
  }

  override fun onNewIntent(intent: Intent) {
    uriOf(intent)?.let {
      handed = it
      // Through Rust to the window: the window may not listen to plugins itself (its permissions).
      BackgroundPlugin.send("received")
    }
  }

  private fun uriOf(intent: Intent?): Uri? = when (intent?.action) {
    Intent.ACTION_VIEW -> intent.data
    Intent.ACTION_SEND ->
      if (Build.VERSION.SDK_INT >= 33) intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
      else @Suppress("DEPRECATION") intent.getParcelableExtra(Intent.EXTRA_STREAM)
    else -> null
  }

  /** Access to the phone's shared storage, for the Files tab ("This phone"). */
  private fun storageGranted(): Boolean =
    if (Build.VERSION.SDK_INT >= 30) Environment.isExternalStorageManager()
    else ContextCompat.checkSelfPermission(activity, Manifest.permission.WRITE_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED

  @Command
  fun storage(invoke: Invoke) {
    invoke.resolve(JSObject().put("granted", storageGranted()))
  }

  /** Android 11+: the system's "All files access" switch for this app; older ones: the usual prompt. */
  @Command
  fun askStorage(invoke: Invoke) {
    if (storageGranted()) return invoke.resolve(JSObject().put("granted", true))
    if (Build.VERSION.SDK_INT < 30) {
      ActivityCompat.requestPermissions(activity, arrayOf(Manifest.permission.WRITE_EXTERNAL_STORAGE, Manifest.permission.READ_EXTERNAL_STORAGE), 0)
      return invoke.resolve(JSObject().put("granted", false)) // the window asks again after the prompt
    }
    val forApp = Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:${activity.packageName}"))
    try {
      startActivityForResult(invoke, forApp, "storageAsked")
    } catch (e: Exception) {
      // Some phones have only the list of all apps.
      startActivityForResult(invoke, Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION), "storageAsked")
    }
  }

  @ActivityCallback
  fun storageAsked(invoke: Invoke, result: ActivityResult) {
    invoke.resolve(JSObject().put("granted", storageGranted()))
  }

  @Command
  fun pick(invoke: Invoke) {
    val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
    startActivityForResult(invoke, intent, "picked")
  }

  @ActivityCallback
  fun picked(invoke: Invoke, result: ActivityResult) {
    val uri = result.data?.data ?: return invoke.resolve(JSObject())
    try {
      val access = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
      activity.contentResolver.takePersistableUriPermission(uri, access)
    } catch (e: SecurityException) {
      return invoke.reject("that app does not let Omnimea keep writing the file: pick it in Files, or use WebDAV")
    }
    invoke.resolve(JSObject().put("uri", uri.toString()).put("name", name(uri)))
  }

  @Command
  fun read(invoke: Invoke) {
    val uri = Uri.parse(invoke.parseArgs(UriArgs::class.java).uri)
    thread {
      try {
        val bytes = activity.contentResolver.openInputStream(uri)!!.use { limited(it) }
        invoke.resolve(JSObject().put("data", Base64.encodeToString(bytes, Base64.NO_WRAP)))
      } catch (e: FileNotFoundException) {
        invoke.reject("the file is not there any more", "missing")
      } catch (e: Exception) {
        invoke.reject(e.message ?: e.toString())
      }
    }
  }

  @Command
  fun write(invoke: Invoke) {
    val args = invoke.parseArgs(WriteArgs::class.java)
    thread {
      try {
        // "wt": replace the whole content (plain "w" may leave a longer old tail).
        activity.contentResolver.openOutputStream(Uri.parse(args.uri), "wt")!!.use {
          it.write(Base64.decode(args.data, Base64.NO_WRAP))
        }
        invoke.resolve()
      } catch (e: Exception) {
        invoke.reject(e.message ?: e.toString())
      }
    }
  }

  /** The file handed over, read once (then forgotten), with its name; nothing if there is none. */
  @Command
  fun received(invoke: Invoke) {
    val uri = handed ?: return invoke.resolve(JSObject())
    handed = null
    thread {
      try {
        val bytes = activity.contentResolver.openInputStream(uri)!!.use { limited(it) }
        invoke.resolve(JSObject().put("data", Base64.encodeToString(bytes, Base64.NO_WRAP)).put("name", name(uri)))
      } catch (e: Exception) {
        invoke.reject(e.message ?: e.toString())
      }
    }
  }

  private fun limited(input: InputStream): ByteArray {
    val out = ByteArrayOutputStream()
    val buf = ByteArray(64 shl 10)
    while (true) {
      val n = input.read(buf)
      if (n < 0) return out.toByteArray()
      out.write(buf, 0, n)
      if (out.size() > maxFile) throw IllegalArgumentException("the file is bigger than a vault can be")
    }
  }

  /** Open a local downloaded/cached file in the device's system viewer via FileProvider. */
  @Command
  fun openFile(invoke: Invoke) {
    val args = invoke.parseArgs(OpenFileArgs::class.java)
    try {
      val file = File(args.path)
      if (!file.isFile) return invoke.reject("file not found: ${args.path}")
      val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", file)
      val ext = file.extension.lowercase()
      val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: "*/*"
      val view = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, mime)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
      }
      val launch = if (args.choose) Intent.createChooser(view, file.name) else view
      activity.runOnUiThread {
        try {
          activity.startActivity(launch)
          invoke.resolve()
        } catch (e: Exception) {
          // Fallback to generic chooser when no app handles the exact MIME type.
          try {
            val generic = Intent(Intent.ACTION_VIEW).apply {
              setDataAndType(uri, "*/*")
              addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            activity.startActivity(Intent.createChooser(generic, file.name))
            invoke.resolve()
          } catch (e2: Exception) {
            invoke.reject(e2.message ?: e2.toString())
          }
        }
      }
    } catch (e: Exception) {
      invoke.reject(e.message ?: e.toString())
    }
  }

  /** Share a local file (e.g. encrypted vault backup) via Android's native Share sheet. */
  @Command
  fun shareFile(invoke: Invoke) {
    val args = invoke.parseArgs(OpenFileArgs::class.java)
    try {
      val file = File(args.path)
      if (!file.isFile) return invoke.reject("file not found: ${args.path}")
      val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", file)
      val share = Intent(Intent.ACTION_SEND).apply {
        type = "application/octet-stream"
        putExtra(Intent.EXTRA_STREAM, uri)
        putExtra(Intent.EXTRA_TITLE, file.name)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
      }
      activity.runOnUiThread {
        try {
          activity.startActivity(Intent.createChooser(share, file.name))
          invoke.resolve()
        } catch (e: Exception) {
          invoke.reject(e.message ?: e.toString())
        }
      }
    } catch (e: Exception) {
      invoke.reject(e.message ?: e.toString())
    }
  }

  /** Open an external http/https URL in Android's system browser (never inside the app WebView). */
  @Command
  fun openUrl(invoke: Invoke) {
    val args = invoke.parseArgs(OpenUrlArgs::class.java)
    val url = args.url.trim()
    if (!url.startsWith("http://") && !url.startsWith("https://")) {
      return invoke.reject("unsupported url scheme")
    }
    activity.runOnUiThread {
      try {
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
          addCategory(Intent.CATEGORY_BROWSABLE)
          addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        activity.startActivity(intent)
        invoke.resolve()
      } catch (e: Exception) {
        invoke.reject(e.message ?: e.toString())
      }
    }
  }

  private fun name(uri: Uri): String =
    activity.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
      if (it.moveToFirst()) it.getString(0) else null
    } ?: uri.lastPathSegment ?: "vault"
}
