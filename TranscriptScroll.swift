import AppKit
import QuartzCore
import SwiftUI

/// Lives inside the conversation's document view, so its enclosing scroll view is the transcript.
struct TranscriptScrollSurface: NSViewRepresentable {
    func makeNSView(context: Context) -> TranscriptScrollView { TranscriptScrollView() }
    func updateNSView(_ view: TranscriptScrollView, context: Context) {}
    static func dismantleNSView(_ view: TranscriptScrollView, coordinator: ()) { view.detach() }
}

final class TranscriptScrollView: NSView {
    private var monitor: Any?
    private var webGesture = false
    private var axis: Bool?
    private var sample = CGPoint.zero
    private var lastEventTime = -Double.infinity
    private var displayLink: CADisplayLink?
    private var destination: CGFloat = 0
    private var lastOrigin: CGFloat = 0
    private var lastTick: CFTimeInterval = 0
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        detach()
        guard window != nil else { return }
        keepEnd()
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.scrollWheel, .leftMouseDown, .keyDown]) { [weak self] event in
            let handled = MainActor.assumeIsolated { self?.route(event) == true }
            return handled ? nil : event
        }
    }
    /// When the area gets lower or higher, as by the network above it, a reader at the end stays at the end.
    /// This runs inside the layout, so no frame shows the text in another place.
    private var watchers = [NSObjectProtocol]()
    private var gap: CGFloat = 0
    private var area: CGFloat = 0
    private func keepEnd() {
        guard let scroll = enclosingScrollView else { return }
        // A scroller beside the text would push it sideways as soon as an answer gets long, away from
        // the network above and the input below. This one lies over the edge.
        scroll.scrollerStyle = .overlay
        let clip = scroll.contentView
        clip.postsFrameChangedNotifications = true
        clip.postsBoundsChangedNotifications = true
        area = clip.frame.height
        gap = below(clip)
        let center = NotificationCenter.default
        watchers = [
            center.addObserver(forName: NSView.frameDidChangeNotification, object: clip, queue: nil) { [weak self, weak clip] _ in
                MainActor.assumeIsolated {
                    guard let self, let clip, abs(clip.frame.height - self.area) > 0.5 else { return }
                    let atEnd = self.gap < 24
                    self.area = clip.frame.height
                    if atEnd, let document = clip.documentView, document.frame.height > clip.bounds.height, document.isFlipped {
                        clip.scroll(to: CGPoint(x: clip.bounds.minX, y: document.frame.height - clip.bounds.height))
                        clip.enclosingScrollView?.reflectScrolledClipView(clip)
                    }
                    self.gap = self.below(clip)
                }
            },
            center.addObserver(forName: NSView.boundsDidChangeNotification, object: clip, queue: nil) { [weak self, weak clip] _ in
                MainActor.assumeIsolated {
                    // A changed height is handled above, with the distance from before it.
                    guard let self, let clip, abs(clip.frame.height - self.area) <= 0.5 else { return }
                    self.gap = self.below(clip)
                }
            },
            // Connecting a mouse gives every scroll view the wide scroller again.
            center.addObserver(forName: NSScroller.preferredScrollerStyleDidChangeNotification, object: nil, queue: .main) { [weak scroll] _ in
                DispatchQueue.main.async { scroll?.scrollerStyle = .overlay }
            },
        ]
    }
    private func below(_ clip: NSClipView) -> CGFloat {
        guard let document = clip.documentView else { return 0 }
        return document.frame.height - clip.bounds.maxY
    }
    func detach() {
        watchers.forEach(NotificationCenter.default.removeObserver)
        watchers = []
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
        webGesture = false
        axis = nil
        stopEasing()
    }
    private func stopEasing() {
        displayLink?.invalidate()
        displayLink = nil
    }
    private func route(_ event: NSEvent) -> Bool {
        guard event.type == .scrollWheel else { stopEasing(); return false }
        guard event.modifierFlags.intersection([.control, .option, .command, .shift]).isEmpty else { stopEasing(); return false }
        guard let window, event.window === window, let scroll = enclosingScrollView,
              let root = window.contentView, !scroll.isHiddenOrHasHiddenAncestor else { return false }

        let point = event.locationInWindow
        let inside = scroll.contentView.bounds.contains(scroll.contentView.convert(point, from: nil))
        let discrete = !event.hasPreciseScrollingDeltas
        let unphased = event.phase.isEmpty && event.momentumPhase.isEmpty
        let newGesture = event.phase == .began || event.phase == .mayBegin || discrete || unphased ||
            event.timestamp - lastEventTime > 0.45
        lastEventTime = event.timestamp
        if newGesture {
            axis = nil
            sample = .zero
            webGesture = false
            guard inside, let hit = root.hitTest(root.superview?.convert(point, from: nil) ?? point),
                  hit.isDescendant(of: scroll) else { return false }
            var view: NSView? = hit
            while let current = view, current !== scroll {
                if current is AnswerWebView { webGesture = true; break }
                // Embedded controls with their own scroll views keep their native behavior.
                view = current.superview
            }
            if discrete && !webGesture && hit.enclosingScrollView !== scroll { return false }
        }
        if discrete {
            guard inside, abs(event.scrollingDeltaY) > abs(event.scrollingDeltaX) else { return false }
            if NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
                guard webGesture else { return false }
                scroll.scrollWheel(with: event)
                return true
            }
            return ease(event.scrollingDeltaY, in: scroll)
        }
        stopEasing()
        guard webGesture else { return false }
        sample.x += abs(event.scrollingDeltaX)
        sample.y += abs(event.scrollingDeltaY)
        if axis == nil, max(sample.x, sample.y) >= 4 {
            axis = sample.y >= sample.x * 0.85
        }
        let vertical = axis ?? (sample.y >= sample.x)
        if event.phase == .cancelled || event.momentumPhase == .ended { webGesture = false }
        guard vertical else { return false }
        // Dispatch before the nested WebKit content view can consume the gesture.
        scroll.scrollWheel(with: event)
        return true
    }
    private func ease(_ lines: CGFloat, in scroll: NSScrollView) -> Bool {
        let clip = scroll.contentView
        let current = clip.bounds.minY
        let distance = lines * max(1, scroll.verticalLineScroll) * (clip.isFlipped ? -1 : 1)
        guard distance != 0 else { return false }
        let continuing = displayLink != nil && abs(current-lastOrigin) < 1 && (destination-current)*distance > 0
        var bounds = clip.bounds
        bounds.origin.y = (continuing ? destination : current) + distance
        destination = clip.constrainBoundsRect(bounds).minY
        guard abs(destination-current) >= 0.1 else { stopEasing(); return false }
        lastOrigin = current
        if displayLink == nil {
            lastTick = CACurrentMediaTime()
            let link = self.displayLink(target: self, selector: #selector(advance(_:)))
            displayLink = link
            link.add(to: .main, forMode: .common)
        }
        return true
    }
    @objc private func advance(_ link: CADisplayLink) {
        guard let scroll = enclosingScrollView, window != nil else { stopEasing(); return }
        let clip = scroll.contentView
        let current = clip.bounds.minY
        guard abs(current-lastOrigin) < 1 else { stopEasing(); return }
        let now = CACurrentMediaTime()
        let dt = max(0, now-lastTick)
        lastTick = now
        let remaining = destination-current
        let step = remaining*(1-exp(-dt/0.042))
        let next = abs(remaining) < 1 ? destination : current + (remaining > 0 ? max(1, step) : min(-1, step))
        var bounds = clip.bounds
        bounds.origin.y = next
        let origin = clip.constrainBoundsRect(bounds).origin
        clip.scroll(to: origin)
        scroll.reflectScrolledClipView(clip)
        lastOrigin = clip.bounds.minY
        if next == destination || abs(origin.y-next)>0.5 { stopEasing() }
    }
}
