package com.llmstats.android.ui.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.llmstats.android.R
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.domain.ProviderCatalog
import com.llmstats.android.theme.DashboardColors

/**
 * Manual provider ordering shared by the status screen and the badge.
 *
 * The custom order is persisted in [SettingsStore]; an empty list falls back to
 * the factory [ProviderCatalog.order] and can be restored with Reset.
 */
@Composable
fun ProviderOrderScreen(
    modifier: Modifier = Modifier,
    settings: SettingsStore,
) {
    val current by settings.state.collectAsState()
    val displayOrder = if (current.customProviderOrder.isEmpty()) {
        ProviderCatalog.order
    } else {
        ProviderCatalog.sortedProviders(
            ProviderCatalog.order.toSet(),
            current.customProviderOrder,
        )
    }

    fun move(from: Int, to: Int) {
        if (from !in displayOrder.indices || to !in displayOrder.indices) return
        val updated = displayOrder.toMutableList()
        val provider = updated.removeAt(from)
        updated.add(to, provider)
        settings.setCustomProviderOrder(updated)
    }

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(vertical = 8.dp),
    ) {
        itemsIndexed(displayOrder, key = { _, provider -> provider }) { index, provider ->
            ProviderOrderRow(
                provider = provider,
                canMoveUp = index > 0,
                canMoveDown = index < displayOrder.lastIndex,
                onMoveUp = { move(index, index - 1) },
                onMoveDown = { move(index, index + 1) },
            )
        }
        item(key = "reset") {
            TextButton(
                onClick = { settings.resetProviderOrder() },
                enabled = current.customProviderOrder.isNotEmpty(),
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            ) {
                Text(stringResource(R.string.provider_order_reset))
            }
        }
    }
}

@Composable
private fun ProviderOrderRow(
    provider: String,
    canMoveUp: Boolean,
    canMoveDown: Boolean,
    onMoveUp: () -> Unit,
    onMoveDown: () -> Unit,
) {
    val accent = DashboardColors.providerColor(provider)

    ListItem(
        leadingContent = {
            Box(
                modifier = Modifier
                    .size(12.dp)
                    .clip(CircleShape)
                    .background(accent),
            )
        },
        headlineContent = {
            Text(
                text = ProviderCatalog.title(provider),
                color = MaterialTheme.colorScheme.onSurface,
            )
        },
        trailingContent = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                IconButton(onClick = onMoveUp, enabled = canMoveUp) {
                    Icon(
                        imageVector = Icons.Filled.KeyboardArrowUp,
                        contentDescription = stringResource(R.string.provider_order_move_up),
                    )
                }
                IconButton(onClick = onMoveDown, enabled = canMoveDown) {
                    Icon(
                        imageVector = Icons.Filled.KeyboardArrowDown,
                        contentDescription = stringResource(R.string.provider_order_move_down),
                    )
                }
            }
        },
    )
}
