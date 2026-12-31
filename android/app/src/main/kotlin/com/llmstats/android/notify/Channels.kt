package com.llmstats.android.notify

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import com.llmstats.android.R

/**
 * Notification channels.
 *
 * Ids are permanent: Android ignores importance changes to an existing channel, so
 * a renamed or reused id silently keeps old settings. The badge channel must be
 * silent — a quota display that beeps every 15 minutes is unusable.
 */
object Channels {

    const val BADGE = "quota_badge"
    const val ALERTS = "quota_alerts"
    const val DEBUG = "quota_debug"
    fun create(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return

        val badge = NotificationChannel(
            BADGE,
            context.getString(R.string.channel_badge_name),
            // LOW: visible in the shade, never a heads-up, never a sound.
            NotificationManager.IMPORTANCE_LOW,
        ).apply {
            description = context.getString(R.string.channel_badge_description)
            setShowBadge(false)
            lockscreenVisibility = android.app.Notification.VISIBILITY_PRIVATE
        }

        val alerts = NotificationChannel(
            ALERTS,
            context.getString(R.string.channel_alerts_name),
            NotificationManager.IMPORTANCE_HIGH,
        ).apply {
            description = context.getString(R.string.channel_alerts_description)
        }

        val debug = NotificationChannel(
            DEBUG,
            context.getString(R.string.channel_debug_name),
            NotificationManager.IMPORTANCE_DEFAULT,
        ).apply {
            description = context.getString(R.string.channel_debug_description)
            setShowBadge(false)
        }

        manager.createNotificationChannels(listOf(badge, alerts, debug))
    }

    /**
     * Whether a notification may be posted.
     *
     * Checks the runtime permission explicitly (Android 13+) in addition to the
     * global toggle, so callers both satisfy lint and avoid a `SecurityException`:
     * `areNotificationsEnabled()` alone covers the toggle but is not recognised as
     * a permission check by the MissingPermission analysis.
     */
    fun canPost(context: Context): Boolean {
        if (!NotificationManagerCompat.from(context).areNotificationsEnabled()) return false
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return true
        return ContextCompat.checkSelfPermission(
            context,
            Manifest.permission.POST_NOTIFICATIONS,
        ) == PackageManager.PERMISSION_GRANTED
    }
}
