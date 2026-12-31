package com.llmstats.android.ui.settings

import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import com.llmstats.android.R
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.domain.ProviderCatalog
import com.llmstats.android.theme.DashboardColors
import kotlinx.coroutines.delay
import kotlin.math.abs

private val RowShape = RoundedCornerShape(14.dp)
private val HandleHitZoneWidth = 64.dp
private val AutoScrollEdge = 64.dp

/**
 * Manual provider ordering shared by the status screen and the badge.
 *
 * Supports immediate drag-and-drop from the trailing handle as well as
 * long-press-to-drag anywhere on a row, with smooth auto-scrolling near the
 * viewport edges and custom accessibility actions for TalkBack. Order changes
 * are committed to [SettingsStore] when a drag ends; Reset in the top bar
 * restores [ProviderCatalog.order].
 */
@Composable
fun ProviderOrderScreen(
    modifier: Modifier = Modifier,
    settings: SettingsStore,
) {
    val current by settings.state.collectAsState()
    val persistedOrder = remember(current.customProviderOrder) {
        if (current.customProviderOrder.isEmpty()) {
            ProviderCatalog.order
        } else {
            ProviderCatalog.sortedProviders(
                ProviderCatalog.order.toSet(),
                current.customProviderOrder,
            )
        }
    }

    var items by remember { mutableStateOf(persistedOrder) }
    val latestPersistedOrder by rememberUpdatedState(persistedOrder)
    var draggingKey by remember { mutableStateOf<String?>(null) }
    var touchOffsetInItem by remember { mutableFloatStateOf(0f) }
    var pointerY by remember { mutableFloatStateOf(0f) }

    // Keep local drag list synced with SettingsStore (e.g. Reset) when idle.
    LaunchedEffect(persistedOrder, draggingKey) {
        if (draggingKey == null) {
            items = persistedOrder
        }
    }

    val listState = rememberLazyListState()
    val haptic = LocalHapticFeedback.current
    val density = LocalDensity.current
    val layoutDirection = LocalLayoutDirection.current
    val handleZonePx = with(density) { HandleHitZoneWidth.toPx() }
    val autoScrollEdgePx = with(density) { AutoScrollEdge.toPx() }
    val maxAutoScrollPx = with(density) { 16.dp.toPx() }

    fun maybeSwapDraggedItem() {
        val key = draggingKey ?: return
        val layoutInfo = listState.layoutInfo
        val visible = layoutInfo.visibleItemsInfo
        val draggedInfo = visible.firstOrNull { it.key == key } ?: return
        val fromIndex = items.indexOf(key)
        if (fromIndex == -1) return

        val yInContent = pointerY - layoutInfo.beforeContentPadding
        val desiredTop = yInContent - touchOffsetInItem
        val draggedCenterY = desiredTop + draggedInfo.size / 2f

        val target = visible.firstOrNull { candidate ->
            candidate.key != key &&
                draggedCenterY >= candidate.offset &&
                draggedCenterY <= candidate.offset + candidate.size
        } ?: return

        val toIndex = items.indexOf(target.key)
        if (toIndex == -1 || toIndex == fromIndex) return

        // Require crossing the neighbour's midpoint to avoid oscillation on tall rows.
        val targetMid = target.offset + target.size / 2f
        val crossed = if (toIndex > fromIndex) {
            draggedCenterY > targetMid
        } else {
            draggedCenterY < targetMid
        }
        if (!crossed) return

        val firstIndex = listState.firstVisibleItemIndex
        val firstOffset = listState.firstVisibleItemScrollOffset
        val updated = items.toMutableList()
        val moved = updated.removeAt(fromIndex)
        updated.add(toIndex, moved)
        items = updated

        // Prevent LazyColumn from jump-scrolling when index 0 changes key.
        if (fromIndex == 0 || toIndex == 0) {
            listState.requestScrollToItem(firstIndex, firstOffset)
        }
    }

    // Smooth edge auto-scrolling while dragging near the top or bottom of the list.
    LaunchedEffect(draggingKey) {
        if (draggingKey == null) return@LaunchedEffect
        while (draggingKey != null) {
            val viewportHeight = listState.layoutInfo.viewportSize.height.toFloat()
            val scrollDelta = when {
                viewportHeight <= 0f -> 0f
                pointerY < autoScrollEdgePx -> {
                    val fraction = ((autoScrollEdgePx - pointerY) / autoScrollEdgePx).coerceIn(0f, 1f)
                    -maxAutoScrollPx * fraction
                }
                pointerY > viewportHeight - autoScrollEdgePx -> {
                    val fraction = ((pointerY - (viewportHeight - autoScrollEdgePx)) / autoScrollEdgePx)
                        .coerceIn(0f, 1f)
                    maxAutoScrollPx * fraction
                }
                else -> 0f
            }
            if (scrollDelta != 0f) {
                listState.scrollBy(scrollDelta)
                maybeSwapDraggedItem()
            }
            delay(16L)
        }
    }

    fun moveAndPersist(from: Int, to: Int) {
        if (from !in items.indices || to !in items.indices || from == to) return
        val updated = items.toMutableList()
        val moved = updated.removeAt(from)
        updated.add(to, moved)
        items = updated
        settings.setCustomProviderOrder(updated)
    }

    Column(modifier = modifier.fillMaxSize()) {
        Text(
            text = stringResource(R.string.provider_order_hint),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 20.dp, vertical = 10.dp),
        )

        LazyColumn(
            state = listState,
            userScrollEnabled = draggingKey == null,
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .pointerInput(listState, layoutDirection, handleZonePx) {
                    val touchSlop = viewConfiguration.touchSlop
                    val longPressTimeout = viewConfiguration.longPressTimeoutMillis
                    awaitEachGesture {
                        val down = awaitFirstDown(
                            requireUnconsumed = false,
                            pass = PointerEventPass.Initial,
                        )
                        val onHandle = if (layoutDirection == LayoutDirection.Rtl) {
                            down.position.x <= handleZonePx
                        } else {
                            down.position.x >= size.width - handleZonePx
                        }

                        val hitItem = listState.itemAtViewportY(down.position.y) ?: return@awaitEachGesture
                        val hitKey = hitItem.key as? String ?: return@awaitEachGesture

                        var dragStarted = false
                        var startPos = down.position

                        if (onHandle) {
                            // Immediate vertical drag when grabbing the drag handle.
                            while (true) {
                                val event = awaitPointerEvent(PointerEventPass.Initial)
                                val change = event.changes.firstOrNull { it.id == down.id } ?: break
                                if (!change.pressed) break
                                val dx = change.position.x - down.position.x
                                val dy = change.position.y - down.position.y
                                if (abs(dy) > touchSlop && abs(dy) >= abs(dx)) {
                                    change.consume()
                                    startPos = change.position
                                    dragStarted = true
                                    break
                                } else if (abs(dx) > touchSlop) {
                                    break
                                }
                            }
                        } else {
                            // Long-press anywhere else on the row so normal scrolling still works.
                            val triggered = withTimeoutOrNull(longPressTimeout) {
                                while (true) {
                                    val event = awaitPointerEvent(PointerEventPass.Initial)
                                    val change = event.changes.firstOrNull { it.id == down.id } ?: return@withTimeoutOrNull false
                                    if (!change.pressed) return@withTimeoutOrNull false
                                    val moved = (change.position - down.position).getDistance()
                                    if (moved > touchSlop) return@withTimeoutOrNull false
                                }
                            }
                            // Timeout returning null means the finger stayed held for longPressTimeout.
                            if (triggered == null) {
                                startPos = down.position
                                dragStarted = true
                            }
                        }

                        if (!dragStarted) return@awaitEachGesture

                        val activeItem = listState.layoutInfo.visibleItemsInfo
                            .firstOrNull { it.key == hitKey } ?: return@awaitEachGesture
                        val startContentY = startPos.y - listState.layoutInfo.beforeContentPadding
                        touchOffsetInItem = (startContentY - activeItem.offset)
                            .coerceIn(0f, activeItem.size.toFloat())
                        pointerY = startPos.y
                        draggingKey = hitKey
                        haptic.performHapticFeedback(HapticFeedbackType.LongPress)

                        try {
                            while (true) {
                                val event = awaitPointerEvent(PointerEventPass.Initial)
                                val change = event.changes.firstOrNull { it.id == down.id } ?: break
                                if (!change.pressed) {
                                    change.consume()
                                    break
                                }
                                change.consume()
                                pointerY = change.position.y
                                maybeSwapDraggedItem()
                            }
                        } finally {
                            draggingKey = null
                            if (items != latestPersistedOrder) {
                                settings.setCustomProviderOrder(items)
                            }
                        }
                    }
                },
        ) {
            itemsIndexed(
                items = items,
                key = { _, provider -> provider },
            ) { index, provider ->
                val isDragging = draggingKey == provider
                val moveUpLabel = stringResource(R.string.provider_order_move_up)
                val moveDownLabel = stringResource(R.string.provider_order_move_down)

                ProviderOrderRow(
                    provider = provider,
                    isDragging = isDragging,
                    translationYProvider = {
                        if (!isDragging) {
                            0f
                        } else {
                            val layoutInfo = listState.layoutInfo
                            val info = layoutInfo.visibleItemsInfo.firstOrNull { it.key == provider }
                            if (info != null) {
                                val yInContent = pointerY - layoutInfo.beforeContentPadding
                                (yInContent - touchOffsetInItem) - info.offset
                            } else {
                                0f
                            }
                        }
                    },
                    modifier = Modifier
                        .then(if (isDragging) Modifier else Modifier.animateItem())
                        .zIndex(if (isDragging) 1f else 0f)
                        .semantics {
                            customActions = buildList {
                                if (index > 0) {
                                    add(
                                        CustomAccessibilityAction(moveUpLabel) {
                                            moveAndPersist(index, index - 1)
                                            true
                                        },
                                    )
                                }
                                if (index < items.lastIndex) {
                                    add(
                                        CustomAccessibilityAction(moveDownLabel) {
                                            moveAndPersist(index, index + 1)
                                            true
                                        },
                                    )
                                }
                            }
                        },
                )
            }
        }
    }
}

private fun LazyListState.itemAtViewportY(viewportY: Float) =
    (viewportY - layoutInfo.beforeContentPadding).let { contentY ->
        layoutInfo.visibleItemsInfo.firstOrNull { item ->
            contentY >= item.offset && contentY <= item.offset + item.size
        }
    }

@Composable
private fun ProviderOrderRow(
    provider: String,
    isDragging: Boolean,
    translationYProvider: () -> Float,
    modifier: Modifier = Modifier,
) {
    val accent = DashboardColors.providerColor(provider)
    val iconRes = ProviderCatalog.iconRes(provider)
    val scale by animateFloatAsState(
        targetValue = if (isDragging) 1.02f else 1f,
        label = "providerRowScale",
    )
    val elevation by animateDpAsState(
        targetValue = if (isDragging) 8.dp else 0.dp,
        label = "providerRowElevation",
    )

    Surface(
        modifier = modifier
            .fillMaxWidth()
            .graphicsLayer {
                translationY = translationYProvider()
                scaleX = scale
                scaleY = scale
            },
        shape = RowShape,
        color = if (isDragging) {
            MaterialTheme.colorScheme.surfaceVariant
        } else {
            MaterialTheme.colorScheme.surface
        },
        shadowElevation = elevation,
        border = BorderStroke(
            width = if (isDragging) 1.5.dp else 1.dp,
            color = if (isDragging) {
                MaterialTheme.colorScheme.primary
            } else {
                MaterialTheme.colorScheme.outline
            },
        ),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(start = 16.dp, end = 12.dp, top = 14.dp, bottom = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (iconRes != null) {
                Image(
                    painter = painterResource(iconRes),
                    contentDescription = null,
                    colorFilter = ColorFilter.tint(accent),
                    modifier = Modifier.size(20.dp),
                )
            } else {
                Box(
                    modifier = Modifier
                        .size(12.dp)
                        .clip(CircleShape)
                        .background(accent),
                )
            }
            Spacer(modifier = Modifier.width(14.dp))
            Text(
                text = ProviderCatalog.title(provider),
                style = MaterialTheme.typography.bodyLarge,
                fontWeight = if (isDragging) FontWeight.SemiBold else FontWeight.Medium,
                color = MaterialTheme.colorScheme.onSurface,
                modifier = Modifier.weight(1f),
            )
            Icon(
                imageVector = Icons.Filled.Menu,
                contentDescription = stringResource(R.string.provider_order_drag),
                tint = if (isDragging) {
                    MaterialTheme.colorScheme.primary
                } else {
                    MaterialTheme.colorScheme.onSurfaceVariant
                },
                modifier = Modifier.padding(horizontal = 8.dp),
            )
        }
    }
}
