package app.spomori.desktop

import android.annotation.SuppressLint
import android.app.Dialog
import android.content.Context
import android.graphics.Color
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.WebView
import android.webkit.WebViewClient

/**
 * Native dark in-app Spotify login dialog for Android (no PC required).
 * Captures the `sp_dc` cookie from `https://open.spotify.com` immediately on login
 * and hands it back to the caller callback.
 */
object SpotifyLoginDialog {
    @SuppressLint("SetJavaScriptEnabled")
    fun show(context: Context, onCookieCaptured: (String) -> Unit) {
        val dialog = Dialog(context, android.R.style.Theme_DeviceDefault_NoActionBar_Fullscreen)
        val webView = WebView(context).apply {
            setBackgroundColor(Color.parseColor("#121212"))
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.databaseEnabled = true
        }

        val cm = CookieManager.getInstance()
        cm.setAcceptCookie(true)
        cm.setAcceptThirdPartyCookies(webView, true)

        var done = false
        webView.webViewClient = object : WebViewClient() {
            override fun onPageFinished(view: WebView?, url: String?) {
                super.onPageFinished(view, url)
                if (done) return
                val cookies = cm.getCookie("https://open.spotify.com") ?: return
                val spDc = cookies.split(";")
                    .map { it.trim() }
                    .firstOrNull { it.startsWith("sp_dc=") }
                    ?.removePrefix("sp_dc=")
                    ?.trim()
                if (!spDc.isNullOrEmpty() && spDc.length > 20) {
                    done = true
                    cm.flush()
                    dialog.dismiss()
                    onCookieCaptured(spDc)
                }
            }
        }

        dialog.setContentView(webView)
        dialog.show()
        webView.loadUrl("https://accounts.spotify.com/en/login?continue=https%3A%2F%2Fopen.spotify.com%2F")
    }
}
