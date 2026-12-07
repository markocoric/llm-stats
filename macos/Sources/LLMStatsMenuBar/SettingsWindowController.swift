import AppKit
import SwiftUI

@MainActor
final class SettingsWindowController {
    private let model: StatusViewModel
    private var window: NSWindow?

    init(model: StatusViewModel) {
        self.model = model
    }

    func show() {
        let window = self.window ?? makeWindow()
        self.window = window

        NSApp.activate()
        NSRunningApplication.current.activate(options: [.activateAllWindows])
        window.makeKeyAndOrderFront(nil)
        NSApp.activate()
    }

    private func makeWindow() -> NSWindow {
        let hosting = NSHostingController(rootView: SettingsView(model: model))
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 480, height: 760),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )

        window.contentViewController = hosting
        window.title = "LLM Stats Settings"
        window.isReleasedWhenClosed = false
        window.collectionBehavior = [.moveToActiveSpace]
        window.contentMinSize = NSSize(width: 480, height: 560)
        window.setContentSize(NSSize(width: 480, height: 760))
        window.center()
        window.orderOut(nil)
        return window
    }
}
