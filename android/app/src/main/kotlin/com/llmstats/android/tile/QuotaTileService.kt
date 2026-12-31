package com.llmstats.android.tile

import android.content.ComponentName
import android.content.Context
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import com.llmstats.android.R
import com.llmstats.android.container
import com.llmstats.android.data.RenderState
import com.llmstats.android.data.summaryOrNull
import com.llmstats.android.domain.Badge
import com.llmstats.android.sync.SyncScheduler

/**
 * Quick Settings tile.
 *
 * The metric goes in the tile **subtitle**: `label` is the short, persistent name
 * users scan for, and QS truncates it aggressively. `Tile.setContentText` does not
 * exist — the visible text fields are `label`, `subtitle` and `stateDescription`.
 *
 * State mapping, chosen for how the system paints tiles rather than for the enum
 * names: `STATE_ACTIVE` renders in the accent colour, so it means "look at this"
 * (a warning), while `STATE_INACTIVE` is muted and means "healthy, nothing to do".
 * `STATE_UNAVAILABLE` is reserved for "cannot tell you" — not configured, offline.
 *
 * A tile may not do network work in `onClick`, so a tap enqueues expedited sync and
 * repaints from the cached state immediately.
 */
class QuotaTileService : TileService() {

    override fun onStartListening() {
        super.onStartListening()
        apply(qsTile)
    }

    override fun onClick() {
        super.onClick()
        SyncScheduler.syncNow(applicationContext)
        apply(qsTile)
    }

    private fun apply(tile: Tile?) {
        val tile = tile ?: return
        val container = applicationContext.container
        val state = container.repository.current
        val settings = container.settings
        val summary = state.summaryOrNull

        val badge = summary?.let {
            Badge.value(
                mode = settings.mode,
                summary = it,
                preferredProvider = settings.current.preferredProvider,
                preferredAccountId = settings.current.preferredAccountId,
            )
        }

        tile.label = getString(R.string.tile_label)

        when {
            state is RenderState.NotConfigured || summary == null -> {
                tile.state = Tile.STATE_UNAVAILABLE
                setSubtitle(tile, statusText(state))
                setStateDescription(
                    tile,
                    getString(
                        R.string.tile_state_description,
                        getString(R.string.tile_label),
                        statusText(state),
                    ),
                )
            }

            else -> {
                tile.state = if (summary.hasWarnings) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
                setSubtitle(tile, badge ?: statusText(state))
                val status = badge ?: statusText(state)
                setStateDescription(
                    tile,
                    if (summary.hasWarnings) {
                        getString(
                            R.string.tile_state_description_warning,
                            getString(R.string.tile_label),
                            status,
                        )
                    } else {
                        getString(
                            R.string.tile_state_description,
                            getString(R.string.tile_label),
                            status,
                        )
                    },
                )
            }
        }
        tile.updateTile()
    }

    /**
     * `Tile.setSubtitle` is API 29 and `setStateDescription` is API 30, while this
     * app supports 26. On older releases the tile shows only its label and loses
     * the number — acceptable because the notification is the primary surface and
     * the tile still refreshes on tap and opens the app.
     */
    private fun setSubtitle(tile: Tile, text: String) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) tile.subtitle = text
    }

    private fun setStateDescription(tile: Tile, text: String) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) tile.stateDescription = text
    }

    private fun statusText(state: RenderState): String = when (state) {
        RenderState.NotConfigured -> getString(R.string.tile_state_not_set_up)
        is RenderState.Reauth -> getString(R.string.tile_state_reauth)
        is RenderState.Unreachable -> getString(R.string.tile_state_offline)
        is RenderState.Invalid -> getString(R.string.tile_state_bad_data)
        else -> getString(R.string.tile_state_no_data)
    }

    companion object {

        /** Asks the system to redraw the tile; safe when it is not visible. */
        fun refresh(context: Context) {
            runCatching {
                TileService.requestListeningState(
                    context,
                    ComponentName(context, QuotaTileService::class.java),
                )
            }
        }
    }
}

/** Non-service entry point used by the worker. */
object QuotaTile {
    fun refresh(context: Context) = QuotaTileService.refresh(context)
}
