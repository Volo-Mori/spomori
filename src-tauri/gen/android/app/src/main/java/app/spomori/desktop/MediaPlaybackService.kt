package app.spomori.desktop

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.util.LruCache
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.Executors

/**
 * Spotify-grade Android foreground media playback service (Android 8-16).
 * - Notification.MediaStyle with album art, title, artist, live scrubber, Prev/Play-Pause/Next
 * - WakeLock + WifiLock held strictly while playing (released on pause/stop/destroy)
 * - Routes MediaSession.Callback, notification buttons, AudioFocus & BECOMING_NOISY to JS/Rust
 */
class MediaPlaybackService : Service() {
    companion object {
        const val CHANNEL_ID = "spomori_playback"
        const val NOTIFICATION_ID = 4201
        const val ACTION_UPDATE = "app.spomori.desktop.UPDATE_MEDIA"
        const val ACTION_PREV = "app.spomori.desktop.MEDIA_PREV"
        const val ACTION_TOGGLE = "app.spomori.desktop.MEDIA_TOGGLE"
        const val ACTION_NEXT = "app.spomori.desktop.MEDIA_NEXT"
        const val EXTRA_TITLE = "title"
        const val EXTRA_ARTIST = "artist"
        const val EXTRA_ALBUM = "album"
        const val EXTRA_ART_URL = "artUrl"
        const val EXTRA_DURATION_MS = "durationMs"
        const val EXTRA_POSITION_MS = "positionMs"
        const val EXTRA_PLAYING = "playing"

        @Volatile
        var commandSink: ((String, Long) -> Unit)? = null
    }

    private var mediaSession: MediaSession? = null
    private var audioManager: AudioManager? = null
    private var focusRequest: AudioFocusRequest? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null
    private var noisyReceiverRegistered = false
    private val artExecutor = Executors.newSingleThreadExecutor()
    private val artCache = object : LruCache<String, Bitmap>(16) {}

    private var curTitle = "Spomori"
    private var curArtist = "Audio engine ready"
    private var curAlbum = ""
    private var curArtUrl = ""
    private var curArtBitmap: Bitmap? = null
    private var curDurationMs = 0L
    private var curPositionMs = 0L
    private var curPlaying = false
    private var pausedByTransientFocus = false

    private val noisyReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent?.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY) {
                commandSink?.invoke("pause", 0L)
                curPlaying = false
                updateLocks(false)
                refreshMediaUi()
            }
        }
    }

    override fun onCreate() {
        super.onCreate()
        audioManager = getSystemService(Context.AUDIO_SERVICE) as AudioManager
        val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "Spomori::PlaybackWake").apply {
            setReferenceCounted(false)
        }
        val wm = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
        val wifiMode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            WifiManager.WIFI_MODE_FULL_LOW_LATENCY
        } else {
            @Suppress("DEPRECATION")
            WifiManager.WIFI_MODE_FULL_HIGH_PERF
        }
        wifiLock = wm.createWifiLock(wifiMode, "Spomori::PlaybackWifi").apply {
            setReferenceCounted(false)
        }

        createNotificationChannel()
        initMediaSession()
        requestAudioFocus()

        if (!noisyReceiverRegistered) {
            registerReceiver(
                noisyReceiver,
                IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
            )
            noisyReceiverRegistered = true
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_PREV -> commandSink?.invoke("previous", 0L)
            ACTION_TOGGLE -> commandSink?.invoke("toggle", 0L)
            ACTION_NEXT -> commandSink?.invoke("next", 0L)
            ACTION_UPDATE -> {
                curTitle = intent.getStringExtra(EXTRA_TITLE) ?: curTitle
                curArtist = intent.getStringExtra(EXTRA_ARTIST) ?: curArtist
                curAlbum = intent.getStringExtra(EXTRA_ALBUM) ?: curAlbum
                val newArtUrl = intent.getStringExtra(EXTRA_ART_URL) ?: ""
                curDurationMs = intent.getLongExtra(EXTRA_DURATION_MS, curDurationMs)
                curPositionMs = intent.getLongExtra(EXTRA_POSITION_MS, curPositionMs)
                curPlaying = intent.getBooleanExtra(EXTRA_PLAYING, curPlaying)
                updateLocks(curPlaying)
                if (newArtUrl.isNotEmpty() && newArtUrl != curArtUrl) {
                    curArtUrl = newArtUrl
                    loadArtworkAsync(newArtUrl)
                }
                refreshMediaUi()
            }
            else -> {
                refreshMediaUi()
            }
        }
        return START_STICKY
    }

    override fun onDestroy() {
        updateLocks(false)
        if (noisyReceiverRegistered) {
            try { unregisterReceiver(noisyReceiver) } catch (_: Exception) {}
            noisyReceiverRegistered = false
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            focusRequest?.let { audioManager?.abandonAudioFocusRequest(it) }
        }
        artExecutor.shutdownNow()
        commandSink = null
        mediaSession?.isActive = false
        mediaSession?.release()
        mediaSession = null
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun updateLocks(playing: Boolean) {
        try {
            if (playing) {
                if (wakeLock?.isHeld == false) wakeLock?.acquire(4 * 60 * 60 * 1000L)
                if (wifiLock?.isHeld == false) wifiLock?.acquire()
            } else {
                if (wakeLock?.isHeld == true) wakeLock?.release()
                if (wifiLock?.isHeld == true) wifiLock?.release()
            }
        } catch (_: Exception) {}
    }

    private fun initMediaSession() {
        mediaSession = MediaSession(this, "SpomoriMediaSession").apply {
            setCallback(object : MediaSession.Callback() {
                override fun onPlay() { commandSink?.invoke("play", 0L) }
                override fun onPause() { commandSink?.invoke("pause", 0L) }
                override fun onSkipToNext() { commandSink?.invoke("next", 0L) }
                override fun onSkipToPrevious() { commandSink?.invoke("previous", 0L) }
                override fun onSeekTo(pos: Long) { commandSink?.invoke("seek", pos) }
                override fun onStop() {
                    commandSink?.invoke("pause", 0L)
                    updateLocks(false)
                }
            })
            isActive = true
        }
    }

    private fun loadArtworkAsync(url: String) {
        artCache.get(url)?.let {
            curArtBitmap = it
            refreshMediaUi()
            return
        }
        artExecutor.execute {
            try {
                val conn = (URL(url).openConnection() as HttpURLConnection).apply {
                    connectTimeout = 5000
                    readTimeout = 5000
                }
                conn.inputStream.use { stream ->
                    val bmp = BitmapFactory.decodeStream(stream)
                    if (bmp != null) {
                        val scaled = if (bmp.width > 512 || bmp.height > 512) {
                            Bitmap.createScaledBitmap(bmp, 512, 512, true)
                        } else bmp
                        artCache.put(url, scaled)
                        if (curArtUrl == url) {
                            curArtBitmap = scaled
                            refreshMediaUi()
                        }
                    }
                }
            } catch (_: Exception) {}
        }
    }

    private fun refreshMediaUi() {
        val ms = mediaSession ?: return
        val mdBuilder = MediaMetadata.Builder()
            .putString(MediaMetadata.METADATA_KEY_TITLE, curTitle)
            .putString(MediaMetadata.METADATA_KEY_ARTIST, curArtist)
            .putString(MediaMetadata.METADATA_KEY_ALBUM, curAlbum)
            .putLong(MediaMetadata.METADATA_KEY_DURATION, curDurationMs)
        curArtBitmap?.let { mdBuilder.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, it) }
        ms.setMetadata(mdBuilder.build())

        val state = if (curPlaying) PlaybackState.STATE_PLAYING else PlaybackState.STATE_PAUSED
        val pb = PlaybackState.Builder()
            .setActions(
                PlaybackState.ACTION_PLAY or
                    PlaybackState.ACTION_PAUSE or
                    PlaybackState.ACTION_PLAY_PAUSE or
                    PlaybackState.ACTION_SKIP_TO_NEXT or
                    PlaybackState.ACTION_SKIP_TO_PREVIOUS or
                    PlaybackState.ACTION_SEEK_TO or
                    PlaybackState.ACTION_STOP
            )
            .setState(state, curPositionMs, if (curPlaying) 1.0f else 0.0f)
            .build()
        ms.setPlaybackState(pb)

        val notif = buildNotification()
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(
                    NOTIFICATION_ID,
                    notif,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
                )
            } else {
                startForeground(NOTIFICATION_ID, notif)
            }
        } catch (_: Exception) {
            val mgr = getSystemService(NotificationManager::class.java)
            mgr?.notify(NOTIFICATION_ID, notif)
        }
        SpomoriWidgetProvider.updateAll(this, curTitle, curArtist, curPlaying, curArtBitmap)
    }

    private fun requestAudioFocus() {
        val am = audioManager ?: return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val req = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                .setAudioAttributes(
                    AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_MEDIA)
                        .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                        .build()
                )
                .setOnAudioFocusChangeListener { focus ->
                    when (focus) {
                        AudioManager.AUDIOFOCUS_LOSS -> {
                            pausedByTransientFocus = false
                            commandSink?.invoke("pause", 0L)
                            curPlaying = false
                            updateLocks(false)
                            refreshMediaUi()
                        }
                        AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {
                            pausedByTransientFocus = curPlaying
                            commandSink?.invoke("pause", 0L)
                            curPlaying = false
                            updateLocks(false)
                            refreshMediaUi()
                        }
                        AudioManager.AUDIOFOCUS_GAIN -> {
                            if (pausedByTransientFocus) {
                                pausedByTransientFocus = false
                                commandSink?.invoke("play", 0L)
                                curPlaying = true
                                updateLocks(true)
                                refreshMediaUi()
                            }
                        }
                    }
                }
                .build()
            focusRequest = req
            am.requestAudioFocus(req)
        }
    }

    private fun createNotificationChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val mgr = getSystemService(NotificationManager::class.java)
            val ch = NotificationChannel(
                CHANNEL_ID,
                "Spomori Playback",
                NotificationManager.IMPORTANCE_LOW
            ).apply {
                description = "Active audio playback controls"
                setShowBadge(false)
                setSound(null, null)
            }
            mgr?.createNotificationChannel(ch)
        }
    }

    private fun servicePendingIntent(action: String, code: Int): PendingIntent {
        val intent = Intent(this, MediaPlaybackService::class.java).apply { this.action = action }
        val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        } else {
            PendingIntent.FLAG_UPDATE_CURRENT
        }
        return PendingIntent.getService(this, code, intent, flags)
    }

    private fun buildNotification(): Notification {
        val launchIntent = (packageManager.getLaunchIntentForPackage(packageName) ?: Intent(this, MainActivity::class.java)).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val piFlags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        } else {
            PendingIntent.FLAG_UPDATE_CURRENT
        }
        val contentIntent = PendingIntent.getActivity(this, 0, launchIntent, piFlags)
        val toggleIcon = if (curPlaying) android.R.drawable.ic_media_pause else android.R.drawable.ic_media_play
        val toggleLabel = if (curPlaying) "Pause" else "Play"

        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(this, CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }

        val style = Notification.MediaStyle()
            .setShowActionsInCompactView(0, 1, 2)
        mediaSession?.sessionToken?.let { style.setMediaSession(it) }

        builder
            .setContentTitle(curTitle)
            .setContentText(curArtist)
            .setSmallIcon(R.drawable.ic_stat_spomori)
            .setContentIntent(contentIntent)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setOngoing(curPlaying)
            .setShowWhen(false)
            .setStyle(style)
            .addAction(Notification.Action.Builder(android.R.drawable.ic_media_previous, "Previous", servicePendingIntent(ACTION_PREV, 1)).build())
            .addAction(Notification.Action.Builder(toggleIcon, toggleLabel, servicePendingIntent(ACTION_TOGGLE, 2)).build())
            .addAction(Notification.Action.Builder(android.R.drawable.ic_media_next, "Next", servicePendingIntent(ACTION_NEXT, 3)).build())

        curArtBitmap?.let { builder.setLargeIcon(it) }
        return builder.build()
    }
}
