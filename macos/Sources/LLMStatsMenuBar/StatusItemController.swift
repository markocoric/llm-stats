import AppKit
import Observation
import SwiftUI

@MainActor
final class StatusItemController: NSObject {
    private let model: StatusViewModel
    private let statusItem: NSStatusItem
    private let fullPopover = NSPopover()
    private let settingsWindow: SettingsWindowController

    init(model: StatusViewModel) {
        self.model = model
        self.statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        self.settingsWindow = SettingsWindowController(model: model)
        super.init()
    }

    func install() {
        guard let button = statusItem.button else { return }

        button.target = self
        button.action = #selector(statusItemClicked(_:))
        button.imagePosition = .imageLeading
        button.imageHugsTitle = true
        button.font = .monospacedDigitSystemFont(ofSize: 11, weight: .medium)
        button.setAccessibilityLabel("LLM Stats")

        // Native outside-click dismissal for the click-only popover.
        fullPopover.behavior = .transient
        fullPopover.animates = true

        observeModel()
    }

    private func observeModel() {
        withObservationTracking {
            updateStatusItem()
        } onChange: { [weak self] in
            Task { @MainActor in
                self?.observeModel()
            }
        }
    }

    private func updateStatusItem() {
        guard let button = statusItem.button else { return }

        let image = NSImage(
            systemSymbolName: model.menuBarSymbol,
            accessibilityDescription: "LLM Stats"
        )
        image?.isTemplate = true

        button.image = image
        button.title = model.menuBarBadge.map { " " + $0 } ?? ""
        button.setAccessibilityLabel(
            model.menuBarBadge.map { "LLM Stats, \($0)" } ?? "LLM Stats"
        )
        button.setAccessibilityHelp(model.menuBarAccessibilitySummary)
        // Native hover tooltip with the full per-window breakdown (for example
        // Ollama's 5-hour session and 7-day window side by side).
        button.toolTip = model.menuBarAccessibilitySummary
    }

    @objc private func statusItemClicked(_ sender: Any?) {
        if fullPopover.isShown {
            fullPopover.performClose(sender)
        } else {
            showFullPopover()
        }
    }

    private func showFullPopover() {
        guard let button = statusItem.button else { return }

        NSApp.activate()

        let view = MenuBarView(
            model: model,
            onOpenSettings: { [weak self] in
                self?.fullPopover.performClose(nil)
                self?.settingsWindow.show()
            },
            onClose: { [weak self] in
                self?.fullPopover.performClose(nil)
            }
        )

        let controller = NSHostingController(rootView: view)
        controller.view.layoutSubtreeIfNeeded()

        let fitting = controller.view.fittingSize
        let height = fitting.height.isFinite && fitting.height > 0
            ? fitting.height
            : 480

        fullPopover.contentViewController = controller
        fullPopover.contentSize = NSSize(
            width: 360,
            height: max(240, min(560, height))
        )
        fullPopover.show(
            relativeTo: button.bounds,
            of: button,
            preferredEdge: .minY
        )

        DispatchQueue.main.async { [weak self] in
            guard let self, self.fullPopover.isShown else { return }
            NSApp.activate()
            self.fullPopover.contentViewController?.view.window?.makeKey()
        }
    }
}
