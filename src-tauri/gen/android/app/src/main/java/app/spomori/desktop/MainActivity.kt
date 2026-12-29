package app.spomori.desktop

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import org.json.JSONObject

class MainActivity : TauriActivity() {
  private var bridgeAttached = false
  private var hostWebView: WebView? = null
  private var lastSafeTopDp = 0
  private var lastSafeBottomDp = 0
  private var pendingShareUrl: String? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    pendingShareUrl = extractShareUrl(intent)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
      checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
    ) {
      requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1001)
    }
    MediaPlaybackService.commandSink = { cmd, posMs ->
      hostWebView?.post {
        hostWebView?.evaluateJavascript(
          "window.__onAndroidMediaCmd && window.__onAndroidMediaCmd('$cmd', $posMs);",
          null
        )
      }
    }
    startPlaybackService()
    ViewCompat.setOnApplyWindowInsetsListener(window.decorView) { _, insets ->
      val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars())
      val d = resources.displayMetrics.density.coerceAtLeast(1f)
      lastSafeTopDp = (bars.top / d).toInt()
      lastSafeBottomDp = (bars.bottom / d).toInt()
      applySafeInsetsToWebView()
      insets
    }
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        val wv = hostWebView
        if (wv == null) {
          moveTaskToBack(true)
          return
        }
        wv.evaluateJavascript(
          "(function(){return window.__spomoriHandleBack ? window.__spomoriHandleBack() : (window.__handleAndroidBack ? window.__handleAndroidBack() : false);})()"
        ) { result ->
          if (result != "true") {
            moveTaskToBack(true)
          }
        }
      }
    })
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    val shared = extractShareUrl(intent)
    if (shared != null) {
      pendingShareUrl = shared
      dispatchPendingShareUrl()
    }
  }

  override fun onResume() {
    super.onResume()
    attachJsBridgeIfNeeded()
    dispatchPendingShareUrl()
  }

  private fun extractShareUrl(intent: Intent?): String? {
    if (intent == null) return null
    val raw = when (intent.action) {
      Intent.ACTION_SEND -> intent.getStringExtra(Intent.EXTRA_TEXT)
      Intent.ACTION_VIEW -> intent.dataString
      else -> null
    }?.trim()
    return raw?.takeIf { it.isNotEmpty() }
  }

  private fun dispatchPendingShareUrl() {
    val wv = hostWebView ?: return
    val url = pendingShareUrl ?: return
    val quoted = JSONObject.quote(url)
    pendingShareUrl = null
    wv.post {
      wv.evaluateJavascript(
        "if (window.__onAndroidShareLink) { window.__onAndroidShareLink($quoted); }",
        null
      )
    }
  }

  override fun onDestroy() {
    MediaPlaybackService.commandSink = null
    hostWebView = null
    bridgeAttached = false
    super.onDestroy()
  }

  private fun attachJsBridgeIfNeeded(retriesLeft: Int = 12) {
    if (bridgeAttached) return
    val root = window.decorView as? ViewGroup ?: return
    val wv = findWebView(root)
    if (wv != null) {
      bridgeAttached = true
      hostWebView = wv
      wv.addJavascriptInterface(SpomoriJsBridge(this, wv), "SpomoriAndroid")
      applySafeInsetsToWebView()
      wv.postDelayed({ applySafeInsetsToWebView() }, 600L)
      wv.postDelayed({ applySafeInsetsToWebView() }, 1800L)
      wv.postDelayed({ dispatchPendingShareUrl() }, 1200L)
      return
    }
    if (retriesLeft > 0) {
      root.postDelayed({ attachJsBridgeIfNeeded(retriesLeft - 1) }, 150L)
    }
  }

  private fun applySafeInsetsToWebView() {
    val wv = hostWebView ?: return
    val top = lastSafeTopDp
    val bot = lastSafeBottomDp
    wv.post {
      wv.evaluateJavascript(
        "document.documentElement.style.setProperty('--safe-top','${top}px');document.documentElement.style.setProperty('--safe-bottom','${bot}px');",
        null
      )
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
  fun updateMediaMetadata(
    title: String,
    artist: String,
    album: String,
    artUrl: String,
    durationMs: Long,
    positionMs: Long,
    isPlaying: Boolean
  ) {
    try {
      val svc = Intent(activity, MediaPlaybackService::class.java).apply {
        action = MediaPlaybackService.ACTION_UPDATE
        putExtra(MediaPlaybackService.EXTRA_TITLE, title)
        putExtra(MediaPlaybackService.EXTRA_ARTIST, artist)
        putExtra(MediaPlaybackService.EXTRA_ALBUM, album)
        putExtra(MediaPlaybackService.EXTRA_ART_URL, artUrl)
        putExtra(MediaPlaybackService.EXTRA_DURATION_MS, durationMs)
        putExtra(MediaPlaybackService.EXTRA_POSITION_MS, positionMs)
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

  @JavascriptInterface
  fun haptic(kind: String) {
    activity.runOnUiThread {
      try {
        val code = when (kind) {
          "light" -> android.view.HapticFeedbackConstants.CLOCK_TICK
          else -> android.view.HapticFeedbackConstants.VIRTUAL_KEY
        }
        hostWebView.performHapticFeedback(code)
      } catch (_: Exception) {
      }
    }
  }

  @JavascriptInterface
  fun shareText(title: String, text: String) {
    activity.runOnUiThread {
      try {
        val send = Intent(Intent.ACTION_SEND).apply {
          type = "text/plain"
          putExtra(Intent.EXTRA_SUBJECT, title)
          putExtra(Intent.EXTRA_TEXT, text)
        }
        activity.startActivity(Intent.createChooser(send, title))
      } catch (_: Exception) {
      }
    }
  }
}
