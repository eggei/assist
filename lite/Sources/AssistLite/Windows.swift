import AppKit
import Observation
import SwiftUI

/// The black tab that makes the notch wider on the right, with the hoop and the number.
struct PillView: View {
    static let wing: CGFloat = 66, bareWing: CGFloat = 40
    var count: Int
    var isStale: Bool
    var isSignedOut: Bool
    var height: CGFloat

    static func wing(_ model: AppModel) -> CGFloat {
        if model.isSignedOut { return wing }
        let digits = String(model.board.count).count
        return model.board.count == 0 ? bareWing : wing + CGFloat(max(0, digits - 2)) * 9
    }

    var body: some View {
        let isEmpty = count == 0 || isSignedOut
        HStack(spacing: 6) {
            HoopView(size: 20, ink: .white, ball: isEmpty ? nil : isStale ? Color(hex: 0x8e8e94) : Theme.orange)
            if isSignedOut { Text("!") } else if count > 0 { Text("\(count)").monospacedDigit() }
        }
        .font(.system(size: 14, weight: .semibold)).foregroundStyle(.white).opacity(isStale ? 0.55 : 1)
        .padding(.trailing, 4).frame(maxWidth: .infinity).frame(height: height)
    }
}

private struct Pill: View {
    var model: AppModel
    var notch: CGSize

    var body: some View {
        let wing = PillView.wing(model)
        PillView(count: model.board.count, isStale: model.isStale, isSignedOut: model.isSignedOut, height: notch.height)
            .frame(width: wing).padding(.leading, notch.width)
            .background(.black, in: UnevenRoundedRectangle(bottomLeadingRadius: 10, bottomTrailingRadius: 10))
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .accessibilityElement(children: .ignore).accessibilityAddTraits(.isButton).accessibilityLabel(model.summary)
            .accessibilityAction { model.toggle() }
    }
}

/// Takes the first click, although its window is never active.
private final class ClickView<Content: View>: NSHostingView<Content> {
    var click: () -> Void = {}
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with event: NSEvent) { click() }
}

private final class PanelHost<Content: View>: NSHostingView<Content> {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

private final class KeyPanel: NSPanel {
    override var canBecomeKey: Bool { true }
}

/// Stays where it is put: macOS would move a window that reaches into the menu bar below it.
private final class OverlayPanel: NSPanel {
    override func constrainFrameRect(_ frameRect: NSRect, to screen: NSScreen?) -> NSRect { frameRect }
}

/// The wide, soft shadow behind the list, on top of the small one macOS draws.
private final class ShadeView: NSView {
    static let margin: CGFloat = 170
    private let shade = CALayer()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        shade.shadowOpacity = 0.6
        shade.shadowRadius = 50
        shade.shadowOffset = CGSize(width: 0, height: -28)
        layer?.addSublayer(shade)
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    /// The list is the window without its margin.
    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        let list = bounds.insetBy(dx: ShadeView.margin, dy: ShadeView.margin)
        guard list.width > 28, list.height > 28 else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        shade.frame = bounds
        shade.shadowPath = CGPath(roundedRect: list, cornerWidth: 14, cornerHeight: 14, transform: nil)
        CATransaction.commit()
    }
}

/// Shows the model on screen: at the notch, or as an icon in the menu bar, and the list below it.
@MainActor
final class Windows: NSObject, NSWindowDelegate {
    private let model: AppModel
    private let panel = KeyPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: true)
    private let pill = Windows.overlay(), glow = Windows.overlay(), shade = Windows.overlay()
    private var item: NSStatusItem?
    private var panelHeight: CGFloat = 0
    private var closedAt = Date.distantPast
    private var monitors: [Any] = []

    private struct Notch: Equatable {
        var frame: CGRect
        var screen: CGRect
    }
    private var notch: Notch?

    init(model: AppModel) {
        self.model = model
        super.init()
        panel.delegate = self
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.hidesOnDeactivate = false
        panel.animationBehavior = .none
        panel.level = .statusBar + 3
        panel.collectionBehavior = Windows.everywhere
        panel.title = "assist lite"
        // Under the menu bar, over everything else, and clicks go through it.
        shade.level = .mainMenu + -1
        shade.ignoresMouseEvents = true
        shade.contentView = ShadeView()

        NotificationCenter.default.addObserver(forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.findNotch(); self?.update() }
        }
        // Clicks in other apps close the list. Keys belong to the list while it is open.
        monitors = [
            NSEvent.addGlobalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown]) { [weak self] _ in self?.model.close() },
            NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                guard let self, event.window === panel else { return event }
                return model.press(event) ? nil : event
            },
            NSEvent.addLocalMonitorForEvents(matching: .flagsChanged) { [weak self] event in
                guard let self, event.window === panel else { return event }
                let holds = event.modifierFlags.intersection(Shortcut.modifiers) == .command
                if model.holdsCommand != holds { model.holdsCommand = holds }
                return event
            },
        ].compactMap { $0 }
        findNotch()
        watch()
    }

    /// On every desktop, and in place during Mission Control. All windows share it: macOS would hide the list there and leave its shadow.
    private static let everywhere: NSWindow.CollectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]

    /// A window that lies over the menu bar on every desktop.
    private static func overlay() -> NSPanel {
        let window = OverlayPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: true)
        window.isOpaque = false
        window.backgroundColor = .clear
        window.hasShadow = false
        window.hidesOnDeactivate = false
        window.animationBehavior = .none
        window.collectionBehavior = everywhere
        return window
    }

    private func findNotch() {
        let found = NSScreen.screens.lazy.compactMap { screen -> Notch? in
            guard screen.safeAreaInsets.top > 0, let left = screen.auxiliaryTopLeftArea, let right = screen.auxiliaryTopRightArea else { return nil }
            let height = screen.safeAreaInsets.top
            return Notch(frame: CGRect(x: left.maxX, y: screen.frame.maxY - height, width: right.minX - left.maxX, height: height), screen: screen.frame)
        }.first
        if found != notch {
            notch = found
            if let notch { build(notch) }
        }
        model.hasNotch = notch != nil
    }

    private func build(_ notch: Notch) {
        let view = ClickView(rootView: Pill(model: model, notch: notch.frame.size))
        view.click = { [weak self] in self?.toggle() }
        view.sizingOptions = []
        pill.contentView = view
        pill.level = .statusBar + 2
        glow.level = .statusBar + 1
        glow.ignoresMouseEvents = true
    }

    /// Calls `update` now and after every change of what it read.
    private func watch() {
        withObservationTracking { update() } onChange: { [weak self] in
            Task { @MainActor in self?.watch() }
        }
    }

    private func update() {
        if model.usesNotch, let notch {
            if let item { NSStatusBar.system.removeStatusItem(item) }
            item = nil
            let size = CGSize(width: notch.frame.width + PillView.wing(model), height: notch.frame.height)
            pill.setFrame(CGRect(origin: notch.frame.origin, size: size), display: true)
            pill.orderFrontRegardless()
            updateGlow(shape: size, at: notch.frame.origin)
        } else {
            pill.orderOut(nil)
            updateGlow(shape: nil, at: .zero)
            updateItem()
        }
        updatePanel()
    }

    private func updateGlow(shape: CGSize?, at origin: CGPoint) {
        guard let shape, model.isGlowing else {
            glow.orderOut(nil)
            // Without a view nothing is drawn, so it costs nothing.
            glow.contentView = nil
            return
        }
        guard (glow.contentView as? GlowView)?.shape != shape else { return }
        let m = GlowView.margin
        glow.setFrame(CGRect(x: origin.x - m, y: origin.y - m, width: shape.width + 2 * m, height: shape.height + m), display: false)
        glow.contentView = GlowView(shape: shape)
        glow.orderFrontRegardless()
        pill.orderFrontRegardless()
    }

    private func updateItem() {
        let item = item ?? NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        self.item = item
        guard let button = item.button else { return }
        button.target = self
        button.action = #selector(clickItem)
        button.sendAction(on: [.leftMouseDown, .rightMouseDown])
        let count = model.board.count, isEmpty = count == 0 || model.isSignedOut
        button.image = Hoop.image(size: 18, ball: isEmpty ? nil : model.isStale ? .secondaryLabelColor : Hoop.ball)
        button.imagePosition = .imageLeading
        button.attributedTitle = NSAttributedString(
            string: model.isSignedOut ? " !" : count > 0 ? " \(count)" : "", attributes: [.font: NSFont.monospacedDigitSystemFont(ofSize: 13, weight: .semibold)])
        button.alphaValue = model.isStale ? 0.6 : 1
        button.setAccessibilityLabel(model.summary)
        button.toolTip = model.summary
        let isOpen = model.isOpen
        DispatchQueue.main.async { button.highlight(isOpen) }
    }

    // MARK: The list

    @objc private func clickItem() { toggle() }

    func toggle() {
        // The click that closed the list just now is not a click to open it again.
        if !model.isOpen, Date.now.timeIntervalSince(closedAt) < 0.2 { return }
        model.toggle()
    }

    private func updatePanel() {
        guard model.isOpen else {
            if panel.isVisible {
                closedAt = .now
                panel.orderOut(nil)
                panel.contentView = nil
                shade.orderOut(nil)
            }
            return
        }
        guard !panel.isVisible, let place = place() else { return }
        let view = PanelHost(rootView: PanelView(model: model, maxHeight: place.space) { [weak self] height in self?.resize(height) })
        view.sizingOptions = []
        panel.contentView = view
        panelHeight = min(500, place.space)
        panel.setFrame(frame(height: panelHeight), display: false)
        view.layoutSubtreeIfNeeded()
        placeShade()
        shade.orderFrontRegardless()
        panel.makeKeyAndOrderFront(nil)
        panel.makeFirstResponder(nil)
    }

    private func resize(_ height: CGFloat) {
        guard height > 0, height != panelHeight else { return }
        panelHeight = height
        panel.setFrame(frame(height: height), display: true)
        placeShade()
        DispatchQueue.main.async { [panel] in panel.invalidateShadow() }
    }

    private func placeShade() { shade.setFrame(panel.frame.insetBy(dx: -ShadeView.margin, dy: -ShadeView.margin), display: true) }

    /// Where the list hangs: its middle, its top edge, the space below and the screen it is on.
    private func place() -> (middle: CGFloat, top: CGFloat, space: CGFloat, screen: CGRect)? {
        let anchor: CGRect, screen: CGRect
        if model.usesNotch, let notch {
            (anchor, screen) = (notch.frame, notch.screen)
        } else if let window = item?.button?.window, let on = window.screen ?? NSScreen.main {
            (anchor, screen) = (window.frame, on.frame)
        } else {
            return nil
        }
        let top = anchor.minY - 8
        return (anchor.midX, top, max(300, top - screen.minY - 24), screen)
    }

    private func frame(height: CGFloat) -> CGRect {
        guard let place = place() else { return panel.frame }
        let x = min(max(place.middle - PanelView.width / 2, place.screen.minX + 8), place.screen.maxX - PanelView.width - 8)
        return CGRect(x: x.rounded(), y: place.top - height, width: PanelView.width, height: height)
    }

    func windowDidResignKey(_ notification: Notification) { model.close() }
}

private func + (level: NSWindow.Level, by: Int) -> NSWindow.Level { NSWindow.Level(rawValue: level.rawValue + by) }
