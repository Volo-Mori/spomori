package app.spomori.desktop

import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  private var bridgeAttached = false
  private var hostWebView: WebView? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    startPlaybackService()
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        val wv = hostWebView
        if (wv == null) {
          moveTaskToBack(true)
          return
        }
        wv.evaluateJavascript(
          "(function(){return window.__handleAndroidBack ? window.__handleAndroidBack() : false;})()"
        ) { result ->
          if (result != "true") {
            moveTaskToBack(true)
          }
        }
      }
    })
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
      hostWebView = wv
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

  @JavascriptInterface
  fun updateMediaMetadata(title: String, artist: String, isPlaying: Boolean) {
    try {
      val svc = Intent(activity, MediaPlaybackService::class.java).apply {
        action = MediaPlaybackService.ACTION_UPDATE
        putExtra(MediaPlaybackService.EXTRA_TITLE, title)
        putExtra(MediaPlaybackService.EXTRA_ARTIST, artist)
        putExtra(MediaPlaybackService.EXTRA_PLAYING, isPlaying)
      }
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        activity.startForegroundService(svc)
      } else {
        activity.startService(svc)
      }
    } catch (_: Exception) {
    }
  }
}
