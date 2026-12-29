package app.omnimea

import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.view.View
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import org.json.JSONObject

class MainActivity : TauriActivity() {
  private var appWebView: WebView? = null
  private var pendingAgentTarget: Pair<String, String>? = null

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    appWebView = webView
    // No pinch zoom: it left the page narrower than the screen. The size is a setting instead
    // (index.html says so too, this covers WebViews that ignore user-scalable=no).
    webView.settings.setSupportZoom(false)
    webView.settings.builtInZoomControls = false
    webView.settings.displayZoomControls = false
    // The system's password service (Google and others) offered to save the master password.
    if (Build.VERSION.SDK_INT >= 26) webView.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
    pendingAgentTarget?.let { (h, p) ->
      pendingAgentTarget = null
      dispatchOpenAgent(h, p)
    }
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    handleAgentIntent(intent)
  }

  private fun handleAgentIntent(intent: Intent?) {
    val hostId = intent?.getStringExtra(BackgroundPlugin.EXTRA_HOST_ID) ?: return
    val paneId = intent.getStringExtra(BackgroundPlugin.EXTRA_PANE_ID) ?: ""
    if (hostId.isBlank()) return
    if (appWebView != null) {
      dispatchOpenAgent(hostId, paneId)
    } else {
      pendingAgentTarget = Pair(hostId, paneId)
    }
  }

  private fun dispatchOpenAgent(hostId: String, paneId: String) {
    val wv = appWebView ?: return
    val jsHost = JSONObject.quote(hostId)
    val jsPane = JSONObject.quote(paneId)
    wv.post {
      wv.evaluateJavascript("window.__omnimeaOpenAgent && window.__omnimeaOpenAgent($jsHost, $jsPane)", null)
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    handleAgentIntent(intent)
    val root = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(root) { v, insets ->
      val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.ime())
      v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      WindowInsetsCompat.CONSUMED
    }

    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        val wv = appWebView
        if (wv == null) {
          finish()
          return
        }
        wv.evaluateJavascript("(window.__omnimeaBack ? window.__omnimeaBack() : 'exit')") { raw ->
          if (raw == null || raw.contains("exit")) {
            // Away, not ended: the window would go while its connections stayed, seen by nobody.
            runOnUiThread { moveTaskToBack(true) }
          }
        }
      }
    })
  }
}
