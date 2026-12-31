package com.llmstats.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Navigation rules behind the gesture-back regression: Setup opened from Settings
 * must be able to return to Settings instead of finishing the Activity.
 */
class AppBackStackTest {

    @Test
    fun firstRunStartsOnSetupWithNothingBehindIt() {
        val stack = AppBackStack.initial(configured = false)
        assertEquals(Screen.Setup, stack.current)
        assertFalse(stack.canGoBack)
        assertNull("system back must finish the Activity on first run", stack.pop())
    }

    @Test
    fun configuredAppStartsOnStatus() {
        val stack = AppBackStack.initial(configured = true)
        assertEquals(Screen.Status, stack.current)
        assertFalse(stack.canGoBack)
    }

    @Test
    fun changeServerCanGoBackToSettingsAndThenStatus() {
        val stack = AppBackStack.initial(configured = true)
            .push(Screen.Settings)
            .push(Screen.Setup)

        assertEquals(Screen.Setup, stack.current)
        assertTrue("Setup opened from Settings must have a back destination", stack.canGoBack)

        val backToSettings = stack.pop()
        assertNotNull(backToSettings)
        assertEquals(Screen.Settings, backToSettings?.current)
        assertTrue(backToSettings?.canGoBack ?: false)

        val backToStatus = backToSettings?.pop()
        assertNotNull(backToStatus)
        assertEquals(Screen.Status, backToStatus?.current)
        assertFalse("root cannot go back", backToStatus?.canGoBack ?: true)
        assertNull(backToStatus?.pop())
    }

    @Test
    fun savingFromReconfigureReturnsToSettings() {
        val stack = AppBackStack.initial(configured = true)
            .push(Screen.Settings)
            .push(Screen.Setup)
        val afterSave = stack.pop() ?: stack.root(Screen.Status)
        assertEquals(Screen.Settings, afterSave.current)
    }

    @Test
    fun savingFromFirstRunGoesToStatus() {
        val stack = AppBackStack.initial(configured = false)
        val afterSave = stack.pop() ?: stack.root(Screen.Status)
        assertEquals(Screen.Status, afterSave.current)
        assertFalse(afterSave.canGoBack)
    }

    @Test
    fun emptyStackFallsBackToStatusWithoutThrowing() {
        val stack = AppBackStack(emptyList())
        assertEquals(Screen.Status, stack.current)
        assertFalse(stack.canGoBack)
        assertNull(stack.pop())
    }

    @Test
    fun historyPushedFromStatusCanGoBack() {
        val stack = AppBackStack.initial(configured = true).push(Screen.History)
        assertEquals(Screen.History, stack.current)
        assertTrue("History must have a back destination", stack.canGoBack)

        val back = stack.pop()
        assertNotNull(back)
        assertEquals(Screen.Status, back?.current)
        assertFalse(back?.canGoBack ?: true)
    }

    @Test
    fun settingsHubSubScreenAndLeafScreenUnwindInOrder() {
        val stack = AppBackStack.initial(configured = true)
            .push(Screen.Settings)
            .push(Screen.SettingsAlerts)
            .push(Screen.AlertRules)

        assertEquals(Screen.AlertRules, stack.current)

        val backToAlertsCategory = stack.pop()
        assertEquals(Screen.SettingsAlerts, backToAlertsCategory?.current)

        val backToHub = backToAlertsCategory?.pop()
        assertEquals(Screen.Settings, backToHub?.current)

        val backToStatus = backToHub?.pop()
        assertEquals(Screen.Status, backToStatus?.current)
        assertFalse(backToStatus?.canGoBack ?: true)
    }

    @Test
    fun reconfigureFromServerCategoryReturnsToServerCategory() {
        val stack = AppBackStack.initial(configured = true)
            .push(Screen.Settings)
            .push(Screen.SettingsServer)
            .push(Screen.Setup)

        val afterSave = stack.pop() ?: stack.root(Screen.Status)
        assertEquals(Screen.SettingsServer, afterSave.current)
        assertEquals(Screen.Settings, afterSave.pop()?.current)
    }
}
