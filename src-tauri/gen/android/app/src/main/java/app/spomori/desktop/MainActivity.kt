package app.spomori.desktop

import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  private var bridgeAttached = false

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    startPlaybackService()
  }

  override fun onResume() {
    super.onResume()
    attachJsBridgeIfNeeded()
  }

  private fun attachJsBridgeIfNeeded(retriesLeft: Int = 12) {
    if (bridgeAttached) return
    val root = window.decorView as? ViewGroup ?: return
    val wv = findWebView(root)
    if (wv != null) {
      bridgeAttached = true
      wv.addJavascriptInterface(SpomoriJsBridge(this, wv), "SpomoriAndroid")
      return
    }
    if (retriesLeft > 0) {
      root.postDelayed({ attachJsBridgeIfNeeded(retriesLeft - 1) }, 150L)
    }
  }

  private fun findWebView(view: View): WebView? {
    if (view is WebView) return view
    if (view is ViewGroup) {
      for (i in 0 until view.childCount) {
        val found = findWebView(view.getChildAt(i))
        if (found != null) return found
      }
    }
    return null
  }

  private fun startPlaybackService() {
    try {
      val svc = Intent(this, MediaPlaybackService::class.java)
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        startForegroundService(svc)
      } else {
        startService(svc)
      }
    } catch (_: Exception) {
      // Android 14+ may defer foreground start until user gesture
    }
  }
}

class SpomoriJsBridge(
  private val activity: MainActivity,
  private val hostWebView: WebView
) {
  @JavascriptInterface
  fun openSpotifyLogin() {
    activity.runOnUiThread {
      SpotifyLoginDialog.show(activity) { spDc ->
        val safe = spDc.replace("\\", "\\\\").replace("'", "\\'")
        hostWebView.post {
          hostWebView.evaluateJavascript(
            "window.__onAndroidSpotifyCookie && window.__onAndroidSpotifyCookie('$safe');",
            null
          )
        }
      }
    }
  }
}
