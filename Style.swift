import AppKit
import SwiftUI

/// Neutral surfaces and controls. Warnings and destructive actions keep semantic colors.
enum Look {
    private static func pair(_ light: Int, _ dark: Int) -> Color {
        Color(nsColor: NSColor(name: nil) { appearance in
            let night = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
            let level = CGFloat(night ? dark : light) / 255
            return NSColor(srgbRed: level, green: level, blue: level, alpha: 1)
        })
    }
    static let accent = pair(36, 234)
    static let glow = pair(98, 169)
    static let done = pair(78, 194)
    static let canvas = pair(251, 21)
    static let deep = pair(244, 16)
    static let raised = pair(255, 31)
    static let line = pair(224, 53)
    static let control = pair(66, 99)
    static let light = LinearGradient(colors: [accent, glow], startPoint: .topLeading, endPoint: .bottomTrailing)
    /// White text is readable on it in both modes.
    static let button = LinearGradient(colors: [pair(29, 69), control], startPoint: .topLeading, endPoint: .bottomTrailing)
}

/// The background of the main window, with a faint light at its top.
struct WindowCanvas: View {
    @Environment(\.colorScheme) private var scheme
    var body: some View {
        LinearGradient(colors: [Look.canvas, Look.deep], startPoint: .top, endPoint: .bottom)
            .overlay(alignment: .top) {
                RadialGradient(colors: [Look.accent.opacity(scheme == .dark ? 0.1 : 0.06), .clear], center: .top, startRadius: 0, endRadius: 460)
                    .frame(height: 340)
            }
            .allowsHitTesting(false).accessibilityHidden(true)
    }
}

/// A light that runs around the edge while something works.
struct RunningEdge: View {
    let on: Bool
    let radius: CGFloat
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private func edge(_ turn: Double) -> some View {
        RoundedRectangle(cornerRadius: radius, style: .continuous).strokeBorder(
            AngularGradient(stops: [.init(color: Look.accent.opacity(0.12), location: 0), .init(color: Look.accent.opacity(0.12), location: 0.55),
                                    .init(color: Look.accent, location: 0.8), .init(color: Look.glow, location: 0.93),
                                    .init(color: Look.accent.opacity(0.12), location: 1)],
                            center: .center, angle: .degrees(turn)), lineWidth: 1.25)
    }
    var body: some View {
        SwiftUI.Group {
            if on && !reduceMotion {
                TimelineView(AnimationTimelineSchedule(minimumInterval: 1 / 30)) { now in
                    edge(now.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 4) * 90)
                }
            } else if on {
                RoundedRectangle(cornerRadius: radius, style: .continuous).strokeBorder(Look.accent.opacity(0.6))
            } else {
                RoundedRectangle(cornerRadius: radius, style: .continuous).strokeBorder(Look.line)
            }
        }.allowsHitTesting(false).accessibilityHidden(true)
    }
}

/// The dot of a running task. A ring leaves it like a slow pulse.
struct RunningDot: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @PanelState private var out = false
    var body: some View {
        Circle().fill(Look.light).frame(width: 7, height: 7)
            .background {
                Circle().stroke(Look.accent, lineWidth: 1).scaleEffect(out ? 2.3 : 1).opacity(out ? 0 : 0.8)
                    .animation(out ? .easeOut(duration: 1.8).repeatForever(autoreverses: false) : nil, value: out)
            }
            .onAppear { out = !reduceMotion }.onDisappear { out = false }
    }
}

/// Buttons sink a little under the pointer.
struct SoftPress: ButtonStyle {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.scaleEffect(configuration.isPressed && !reduceMotion ? 0.93 : 1)
            .opacity(configuration.isPressed ? 0.85 : 1)
            .animation(.snappy(duration: 0.18), value: configuration.isPressed)
    }
}

/// New content rises softly into its place once.
struct Entrance: ViewModifier {
    var delay = 0.0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @PanelState private var here = false
    func body(content: Content) -> some View {
        content.opacity(here || reduceMotion ? 1 : 0).offset(y: here || reduceMotion ? 0 : 10)
            .onAppear { withAnimation(.smooth(duration: 0.55).delay(delay)) { here = true } }
    }
}

/// Appears without moving or changing its size.
struct FadeIn: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @PanelState private var here = false
    func body(content: Content) -> some View {
        content.opacity(here || reduceMotion ? 1 : 0)
            .onAppear { withAnimation(.easeOut(duration: 0.35)) { here = true } }
    }
}
