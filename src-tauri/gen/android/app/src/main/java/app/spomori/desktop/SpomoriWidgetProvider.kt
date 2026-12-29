package app.spomori.desktop

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.os.Build
import android.widget.RemoteViews

/**
 * Dark Spotify-style One UI home screen media widget (4x1, resizable to 4x2).
 * Driven directly by MediaPlaybackService broadcasts/PendingIntents.
 */
class SpomoriWidgetProvider : AppWidgetProvider() {
    override fun onUpdate(
        context: Context,
        appWidgetManager: AppWidgetManager,
        appWidgetIds: IntArray
    ) {
        for (id in appWidgetIds) {
            appWidgetManager.updateAppWidget(
                id,
                buildViews(context, "Spomori", "Tap to play", false, null)
            )
        }
    }

    companion object {
        fun updateAll(
            context: Context,
            title: String,
            artist: String,
            isPlaying: Boolean,
            artwork: Bitmap?
        ) {
            try {
                val mgr = AppWidgetManager.getInstance(context)
                val ids = mgr.getAppWidgetIds(
                    ComponentName(context, SpomoriWidgetProvider::class.java)
                )
                if (ids.isEmpty()) return
                val views = buildViews(context, title, artist, isPlaying, artwork)
                for (id in ids) {
                    mgr.updateAppWidget(id, views)
                }
            } catch (_: Exception) {
            }
        }

        private fun piFlags(): Int {
            return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
            } else {
                PendingIntent.FLAG_UPDATE_CURRENT
            }
        }

        private fun servicePi(context: Context, action: String, code: Int): PendingIntent {
            val intent = Intent(context, MediaPlaybackService::class.java).apply {
                this.action = action
            }
            return PendingIntent.getService(context, code, intent, piFlags())
        }

        private fun buildViews(
            context: Context,
            title: String,
            artist: String,
            isPlaying: Boolean,
            artwork: Bitmap?
        ): RemoteViews {
            val views = RemoteViews(context.packageName, R.layout.widget_spomori)
            views.setTextViewText(R.id.widget_title, title.ifBlank { "Spomori" })
            views.setTextViewText(R.id.widget_artist, artist.ifBlank { "Tap to play" })
            views.setImageViewResource(
                R.id.widget_toggle,
                if (isPlaying) android.R.drawable.ic_media_pause else android.R.drawable.ic_media_play
            )
            if (artwork != null) {
                views.setImageViewBitmap(R.id.widget_art, artwork)
            } else {
                views.setImageViewResource(R.id.widget_art, R.mipmap.ic_launcher)
            }

            val launchIntent = (context.packageManager.getLaunchIntentForPackage(context.packageName)
                ?: Intent(context, MainActivity::class.java)).apply {
                flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            }
            val openPi = PendingIntent.getActivity(context, 400, launchIntent, piFlags())
            views.setOnClickPendingIntent(R.id.widget_root, openPi)
            views.setOnClickPendingIntent(R.id.widget_art, openPi)
            views.setOnClickPendingIntent(
                R.id.widget_prev,
                servicePi(context, MediaPlaybackService.ACTION_PREV, 401)
            )
            views.setOnClickPendingIntent(
                R.id.widget_toggle,
                servicePi(context, MediaPlaybackService.ACTION_TOGGLE, 402)
            )
            views.setOnClickPendingIntent(
                R.id.widget_next,
                servicePi(context, MediaPlaybackService.ACTION_NEXT, 403)
            )
            return views
        }
    }
}
