import AppKit
import SwiftUI

/// The colors of the main window: warm paper by day, deep ink by night and one iris light.
enum Look {
    private static func pair(_ light: UInt32, _ dark: UInt32) -> Color {
        let color = { (hex: UInt32) in
            NSColor(srgbRed: CGFloat(hex >> 16 & 255) / 255, green: CGFloat(hex >> 8 & 255) / 255, blue: CGFloat(hex & 255) / 255, alpha: 1)
        }
        let day = color(light), night = color(dark)
        return Color(nsColor: NSColor(name: nil) { $0.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? night : day })
    }
    static let accent = pair(0x4A50C8, 0x9DA6FF)
    /// The second end of a gradient. It never carries text.
    static let glow = pair(0x8A5AD6, 0xC79BFF)
    static let done = pair(0x0F8C6C, 0x5AD1A8)
    static let canvas = pair(0xFBFAF8, 0x14151B)
    static let deep = pair(0xF5F4F9, 0x0F1015)
    static let raised = pair(0xFFFFFF, 0x1C1E27)
    static let line = pair(0xE3E1E8, 0x2C2F3C)
    static let light = LinearGradient(colors: [accent, glow], startPoint: .topLeading, endPoint: .bottomTrailing)
    /// White text is readable on it in both modes.
    static let button = LinearGradient(colors: [pair(0x4A50C8, 0x5C64E0), pair(0x7A4CC4, 0x8455CF)], startPoint: .topLeading, endPoint: .bottomTrailing)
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
