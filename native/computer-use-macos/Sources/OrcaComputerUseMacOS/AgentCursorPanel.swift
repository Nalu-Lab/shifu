import AppKit
import Security
import OrcaComputerUseMacOSCore
import QuartzCore

/// The helper's one agent cursor. Its window is made the first time a showing is asked for with the setting on, never
/// before (`AgentCursor`), and only in the long-running agent: the permission window and the status checks never call it.
let agentCursor = AgentCursor(
    hop: { wait, work in
        if Thread.isMainThread {
            MainActor.assumeIsolated { work() }
        } else if wait {
            DispatchQueue.main.sync { work() }
        } else {
            DispatchQueue.main.async { work() }
        }
    },
    makeSurface: { AgentCursorPanel() },
    displays: {
        NSScreen.screens.compactMap { ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value }
            .map { CGDisplayBounds($0) }
    },
    reduceMotion: { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }
)

/// The cursor's window level; windows of helper processes at this level are left out of the stacking order the
/// helper checks (`AgentCursorWindows`).
let agentCursorLevel = NSWindow.Level.screenSaver

/// The helper processes among `candidates`: this one, and other relays' helpers whose running code satisfies this
/// helper's own designated requirement (its signature, not just a bundle ID any app can declare). When that cannot be
/// checked, only this process counts, so no other window is ever left out of a cover check on trust.
func verifiedHelperPids(among candidates: Set<Int32>) -> Set<Int32> {
    let own = getpid()
    var pids: Set<Int32> = [own]
    guard let id = Bundle.main.bundleIdentifier else { return pids }
    let others = NSRunningApplication.runningApplications(withBundleIdentifier: id).map(\.processIdentifier)
        .filter { $0 != own && candidates.contains($0) }
    guard !others.isEmpty, let requirement = ownDesignatedRequirement() else { return pids }
    for pid in others {
        var code: SecCode?
        guard SecCodeCopyGuestWithAttributes(nil, [kSecGuestAttributePid: pid] as CFDictionary, [], &code) == errSecSuccess,
              let code, SecCodeCheckValidity(code, [], requirement) == errSecSuccess else { continue }
        pids.insert(pid)
    }
    return pids
}

private func ownDesignatedRequirement() -> SecRequirement? {
    var own: SecCode?
    var staticCode: SecStaticCode?
    var requirement: SecRequirement?
    guard SecCodeCopySelf([], &own) == errSecSuccess, let own,
          SecCodeCopyStaticCode(own, [], &staticCode) == errSecSuccess, let staticCode,
          SecCodeCopyDesignatedRequirement(staticCode, [], &requirement) == errSecSuccess else { return nil }
    return requirement
}

/// A panel that can never become key or main, so showing it cannot take focus from anyone.
private final class AgentCursorWindow: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }
}

/// Draws the cursor: a transparent panel over one display that ignores the mouse, never activates the helper or any
/// other app (it is ordered front with `orderFrontRegardless`, never made key), and joins every Space. The helper's own
/// captures leave it out by construction (a window capture holds only that window; a display capture lists the
/// windows it may show, never the helper's), and its cover checks skip its own process. `sharingType = .none` asks
/// other apps' captures to leave it out too, which newer macOS versions may not honour. It never moves the real pointer.
@MainActor
final class AgentCursorPanel: AgentCursorSurface {
    /// Shifu's blue (`--blue` in the app's style.css).
    private static let blue = CGColor(srgbRed: 0x5b / 255, green: 0x9c / 255, blue: 0xf5 / 255, alpha: 1)
    private static let spark = CGColor(srgbRed: 0xbf / 255, green: 0xd8 / 255, blue: 0xfc / 255, alpha: 1)
    private static let ringRadius: CGFloat = 13

    private let window: AgentCursorWindow
    private let ring = CAShapeLayer()
    private let sparkLayer = CALayer()
    /// Raised by every showing and every hide, so a fade that ends late never hides a newer showing.
    private var showing = 0

    init() {
        window = AgentCursorWindow(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: true)
        window.isOpaque = false
        window.backgroundColor = .clear
        window.hasShadow = false
        window.ignoresMouseEvents = true
        window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle, .transient]
        window.sharingType = .none
        window.isReleasedWhenClosed = false
        window.hidesOnDeactivate = false
        window.becomesKeyOnlyIfNeeded = true
        window.animationBehavior = .none
        window.isExcludedFromWindowsMenu = true
        window.setAccessibilityElement(false)
        // Last: other panel settings (`isFloatingPanel`) reset the level, and the cover checks find sibling cursors by it.
        window.level = agentCursorLevel
        let view = NSView(frame: .zero)
        view.wantsLayer = true
        view.setAccessibilityElement(false)
        window.contentView = view

        let diameter = Self.ringRadius * 2
        ring.bounds = CGRect(x: 0, y: 0, width: diameter, height: diameter)
        ring.path = CGPath(ellipseIn: ring.bounds.insetBy(dx: 1, dy: 1), transform: nil)
        ring.fillColor = Self.blue.copy(alpha: 0.14)
        ring.strokeColor = Self.blue.copy(alpha: 0.92)
        ring.lineWidth = 2
        ring.shadowColor = Self.blue
        ring.shadowOpacity = 0.85
        ring.shadowRadius = 7
        ring.shadowOffset = .zero
        ring.opacity = 0
        view.layer?.addSublayer(sparkLayer)
        view.layer?.addSublayer(ring)
    }

    func present(_ placement: AgentCursorPlacement, plan: AgentCursorPlan, sparks: [Spark]) {
        showing += 1
        let current = showing
        if window.frame != placement.panelFrame { window.setFrame(placement.panelFrame, display: false) }
        if let scale = window.screen?.backingScaleFactor { ring.contentsScale = scale; sparkLayer.contentsScale = scale }
        sparkLayer.frame = window.contentView?.bounds ?? .zero
        sparkLayer.sublayers?.forEach { $0.removeFromSuperlayer() }
        ring.removeAllAnimations()

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        ring.position = placement.point
        ring.opacity = 0
        CATransaction.commit()
        if !window.isVisible { window.orderFrontRegardless() }

        let start = CACurrentMediaTime()
        if let from = plan.from {
            let glide = CABasicAnimation(keyPath: "position")
            glide.fromValue = NSValue(point: from)
            glide.toValue = NSValue(point: placement.point)
            glide.duration = plan.glide
            glide.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            ring.add(glide, forKey: "glide")
        }
        let opacity = CAKeyframeAnimation(keyPath: "opacity")
        let total = plan.total
        let fadeStart = (total - plan.fade) / total
        // Fades in quickly (as it starts to glide, or in place), holds, fades out.
        opacity.values = [0, 1, 1, 0]
        opacity.keyTimes = [0, NSNumber(value: min(0.12, plan.total) / total), NSNumber(value: fadeStart), 1]
        opacity.duration = total
        ring.add(opacity, forKey: "opacity")
        if plan.burst {
            // A press: the ring tightens briefly where it lands.
            let press = CAKeyframeAnimation(keyPath: "transform.scale")
            press.values = [1, 0.78, 1.08, 1]
            press.keyTimes = [0, 0.3, 0.7, 1]
            press.beginTime = start + plan.glide
            press.duration = 0.28
            press.fillMode = .backwards
            ring.add(press, forKey: "press")
        }
        for spark in sparks { addSpark(spark, at: placement.point, startingAt: start + plan.glide) }

        DispatchQueue.main.asyncAfter(deadline: .now() + total + 0.05) { [weak self] in
            guard let self, self.showing == current else { return }
            self.hide()
        }
    }

    func hide() {
        showing += 1
        ring.removeAllAnimations()
        ring.opacity = 0
        sparkLayer.sublayers?.forEach { $0.removeFromSuperlayer() }
        window.orderOut(nil)
    }

    private func addSpark(_ spark: Spark, at point: CGPoint, startingAt start: CFTimeInterval) {
        let dot = CALayer()
        let size = CGFloat(spark.radius * 2)
        dot.bounds = CGRect(x: 0, y: 0, width: size, height: size)
        dot.cornerRadius = size / 2
        dot.backgroundColor = Self.spark
        dot.shadowColor = Self.blue
        dot.shadowOpacity = 0.9
        dot.shadowRadius = 3
        dot.shadowOffset = .zero
        dot.position = point
        dot.opacity = 0
        sparkLayer.addSublayer(dot)

        let end = CGPoint(x: point.x + CGFloat(cos(spark.angle) * spark.distance),
                          y: point.y + CGFloat(sin(spark.angle) * spark.distance))
        let fly = CABasicAnimation(keyPath: "position")
        fly.fromValue = NSValue(point: point)
        fly.toValue = NSValue(point: end)
        fly.timingFunction = CAMediaTimingFunction(controlPoints: 0.1, 0.7, 0.3, 1)
        let fade = CAKeyframeAnimation(keyPath: "opacity")
        fade.values = [1, 0.9, 0]
        fade.keyTimes = [0, 0.4, 1]
        let shrink = CABasicAnimation(keyPath: "transform.scale")
        shrink.fromValue = 1
        shrink.toValue = 0.3
        let group = CAAnimationGroup()
        group.animations = [fly, fade, shrink]
        group.beginTime = start + spark.delay
        group.duration = spark.duration
        // Not backwards: until its delay is over the spark keeps its model opacity (0), so nothing shows at the
        // destination before the ring arrives.
        group.fillMode = .forwards
        group.isRemovedOnCompletion = false
        dot.add(group, forKey: "spark")
    }
}
