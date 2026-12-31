import SwiftUI

/// An agent that an AI started inside its own call, as that AI's CLI reported it.
struct SubAgent: Equatable, Decodable {
    let id: String, provider: String, state: String
    var name: String? = nil, task: String? = nil, model: String? = nil
    var detail: String { [task, model].compactMap { $0 }.joined(separator: " · ") }
}

/// A message that one AI sent straight to others while they worked on parts of one task.
struct PeerMessage: Equatable, Decodable {
    let from: String, to: [String], text: String
    var time: String? = nil
}

/// A finished run played again from the times that the runner recorded. Calls start and end and
/// messages appear in their real order. Only the speed differs.
struct AgentReplay: Equatable {
    struct Span: Equatable { let event: RunEvent, from: Double, to: Double }
    let spans: [Span]
    let words: [(at: Double, message: PeerMessage)]
    let length: Double
    static func == (a: Self, b: Self) -> Bool { a.spans == b.spans && a.words.map(\.message) == b.words.map(\.message) }

    /// Without two known moments there is nothing to play.
    init?(events: [RunEvent], talk: [PeerMessage]) {
        let known = events.compactMap { event in event.timestamp.map { (event, $0) } }.sorted { $0.1 < $1.1 }
        guard let first = known.first?.1 else { return nil }
        let at = { (date: Date) in max(0, date.timeIntervalSince(first)) }
        spans = known.enumerated().map { i, item in
            // An older runner does not report the end, so the call lasts until the next one.
            let next = known.dropFirst(i + 1).first { $0.1 > item.1 }?.1
            let end = RunEvent.date(item.0.ended) ?? next ?? item.1
            return Span(event: item.0, from: at(item.1), to: max(at(item.1), at(end)))
        }
        words = talk.compactMap { message in RunEvent.date(message.time).map { (at($0), message) } }
        length = spans.map(\.to).max() ?? 0
        guard length >= 1 else { return nil }
    }
    /// Seconds of the run that pass in one second. A replay takes 8 to 24 seconds.
    var speed: Double { length / min(24, max(8, length / 4)) }

    /// The calls that had started by then, in the state that they had.
    func events(at now: Double) -> [RunEvent] {
        spans.filter { $0.from <= now }.map { span in
            now < span.to ? RunEvent(title: span.event.title, detail: span.event.detail, state: "running", time: span.event.time) : span.event
        }
    }
    func graph(at now: Double) -> AgentGraph {
        AgentGraph(events: events(at: now), talk: words.filter { $0.at <= now }.map(\.message), phase: nil,
                          live: true, finished: false, succeeded: false)
    }
}

/// The parts of one run and how they are connected. The runner calls every AI and every tool, so
/// both hang on LidRelay. AIs are connected to each other only after they exchanged messages.
/// Only parts that the runner reported are shown.
struct AgentGraph: Equatable {
    enum State: Equatable { case idle, active, done, warning }
    enum Kind: Equatable { case request, relay, ai, agent, tool, result }
    struct Node: Identifiable, Equatable {
        let id: String, kind: Kind, title: String
        var note = ""
        var state = State.idle
        var parent = "relay"
    }
    /// Two AIs that talked. `out` and `back` tell who wrote to whom.
    struct Peers: Identifiable, Equatable {
        let a: String, b: String
        var id: String { a + "-" + b }
        var out = false, back = false, state = State.done
    }
    let nodes: [Node]
    let peers: [Peers]
    let talk: [PeerMessage]
    /// Agents that do not fit in the picture.
    let hidden: Int
    static let shown = 6

    /// Links run from the request to LidRelay, and from LidRelay to every other node.
    /// An agent hangs on the AI that started it.
    var links: [(from: String, to: String, state: State)] {
        nodes.compactMap { node in
            switch node.kind {
            case .relay: return nil
            case .request: return (node.id, "relay", .done)
            default: return (node.parent, node.id, node.state)
            }
        }
    }
    var moving: Bool { nodes.contains { $0.kind != .relay && $0.state == .active } }

    static let tools = [("shell", "명령 실행"), ("web", "웹 조회"), ("github", "GitHub"), ("work", "작업")]
    static func tool(_ event: RunEvent) -> String? {
        // The runner names an AI call after the action that the AI chose.
        tools.first { $0.1 == event.title }?.0
    }
    static func events(_ id: String, _ events: [RunEvent]) -> [RunEvent] {
        events.filter { AgentTrace.key($0) == id || tool($0) == id }
    }
    private static func state(_ event: RunEvent?, live: Bool) -> State {
        switch event?.state {
        case "running": return live ? .active : .idle
        case "ok", "passed": return .done
        case "failed", "interrupted", "quota", "timeout", "invalid": return .warning
        default: return .idle
        }
    }

    init(events: [RunEvent], agents: [SubAgent] = [], talk: [PeerMessage] = [], phase: String?, live: Bool, finished: Bool, succeeded: Bool) {
        let command = live && phase == "격리 명령 실행"
        let external = live && phase == "외부 요청 실행"
        var ais = [Node](), used = [Node]()
        for key in AgentTrace.lanes(events) {
            let mine = events.filter { AgentTrace.key($0) == key }
            let last = mine.last { $0.state == "running" } ?? mine.last
            let busy = live ? mine.filter { $0.state == "running" }.count : 0
            let named = ["Claude", "Codex", "Antigravity"].contains(last?.title ?? "")
            ais.append(Node(id: key, kind: .ai, title: SoloChoice.label(key),
                            note: busy > 1 ? String(format: tr("동시 작업 %d개"), busy) : named ? "" : last?.title ?? "",
                            state: Self.state(last, live: live)))
        }
        for (id, title) in Self.tools {
            let mine = events.filter { Self.tool($0) == id }
            // A choice that is still being made has not run a command yet.
            let ran = mine.last { $0.state != "running" }
            let now = id == "shell" && command
            guard ran != nil || now else { continue }
            var state = Self.state(ran, live: false)
            if now { state = .active }
            used.append(Node(id: id, kind: .tool, title: title, state: state))
        }
        // An agent works only while the call of its AI does. Running and recent ones come first.
        var team = [Node]()
        for (index, agent) in agents.enumerated() {
            guard let owner = ais.first(where: { $0.id == agent.provider }) else { continue }
            var state = State.idle
            switch agent.state {
            case "running": state = owner.state == .active ? .active : .idle
            case "ok": state = .done
            case "failed", "interrupted": state = .warning
            default: break
            }
            team.append(Node(id: "agent-" + agent.id, kind: .agent,
                             title: agent.name ?? String(format: tr("에이전트 %d"), index + 1),
                             note: agent.detail, state: state, parent: owner.id))
        }
        let working = team.filter { $0.state == .active }, rest = team.filter { $0.state != .active }
        let chosen = Set((Array(rest) + working).suffix(Self.shown).map(\.id))
        hidden = team.count - chosen.count
        // Agents of one AI stay together, in the order of the AIs.
        let crew = ais.flatMap { ai in team.filter { $0.parent == ai.id && chosen.contains($0.id) } }
        var pairs = [Peers]()
        for (i, a) in ais.enumerated() {
            for b in ais.dropFirst(i + 1) {
                let out = talk.contains { $0.from == a.id && $0.to.contains(b.id) }
                let back = talk.contains { $0.from == b.id && $0.to.contains(a.id) }
                guard out || back else { continue }
                pairs.append(Peers(a: a.id, b: b.id, out: out, back: back,
                                   state: a.state == .active && b.state == .active ? .active : .done))
            }
        }
        peers = pairs
        self.talk = talk.filter { message in ais.contains { $0.id == message.from } }
        // The phase does not name the outside service, so LidRelay itself shows that work.
        let calling = ais.contains { $0.state == .active } || command
        nodes = [Node(id: "request", kind: .request, title: "요청", state: .done),
                 Node(id: "relay", kind: .relay, title: "LidRelay", note: calling ? "" : phase ?? "",
                      state: live && (external || !calling) ? .active : .done)]
            + ais + crew + used
            + [Node(id: "result", kind: .result, title: "결과",
                    state: finished ? (succeeded ? .done : .warning) : .idle)]
    }
}

/// A link between two circles. Its ends move with the circles.
private struct Curve: Shape {
    var a: CGPoint, b: CGPoint
    /// How far a link between two circles of one row hangs down.
    var sag: CGFloat = 0
    var animatableData: AnimatablePair<CGPoint.AnimatableData, CGPoint.AnimatableData> {
        get { AnimatablePair(a.animatableData, b.animatableData) }
        set { a.animatableData = newValue.first; b.animatableData = newValue.second }
    }
    func path(in rect: CGRect) -> Path {
        let level = abs(a.y - b.y) < 1, middle = CGPoint(x: (a.x + b.x) / 2, y: (a.y + b.y) / 2)
        return Path {
            $0.move(to: a)
            $0.addCurve(to: b, control1: level ? CGPoint(x: a.x + (b.x - a.x) * 0.25, y: a.y + sag * 4 / 3) : CGPoint(x: a.x, y: middle.y),
                        control2: level ? CGPoint(x: a.x + (b.x - a.x) * 0.75, y: b.y + sag * 4 / 3) : CGPoint(x: b.x, y: middle.y))
        }
    }
}

/// One clock for the light and for the circle that it reaches, so that both stay in step.
private enum Beat {
    static let length = 2.2, lights = 2
    static let clock = AnimationTimelineSchedule(minimumInterval: 1 / 30)
    /// 0 when a light leaves and 1 when it arrives. It starts and ends gently.
    static func phase(_ date: Date, _ light: Int) -> Double {
        let t = (date.timeIntervalSinceReferenceDate / length + Double(light) / Double(lights))
            .truncatingRemainder(dividingBy: 1)
        return t
    }
    static func ease(_ t: Double) -> Double { t * t * (3 - 2 * t) }
}

/// Lights that run along one working link.
private struct LinkLight: View, Animatable {
    var curve: Curve
    let tint: Color, dark: Bool
    /// Where the lights start in the common beat. Answers run between the questions.
    var delay = 0.0
    var animatableData: Curve.AnimatableData {
        get { curve.animatableData }
        set { curve.animatableData = newValue }
    }
    private static let parts = 22

    private func draw(_ context: GraphicsContext, _ size: CGSize, _ date: Date) {
        let path = curve.path(in: CGRect(origin: .zero, size: size))
        for light in 0..<Beat.lights {
            // The tail runs out after the head has arrived.
            let head = Beat.ease(Beat.phase(date.addingTimeInterval(-delay * Beat.length), light)) * 1.34
            let tail = 0.34
            var glow = context
            if dark { glow.blendMode = .plusLighter }
            glow.drawLayer { layer in
                layer.addFilter(.blur(radius: 5))
                let part = path.trimmedPath(from: min(1, max(0, head - tail * 0.6)), to: min(1, max(0, head)))
                layer.stroke(part, with: .color(tint.opacity(dark ? 0.85 : 0.55)), style: StrokeStyle(lineWidth: 7, lineCap: .round))
            }
            for i in 0..<Self.parts {
                let near = Double(i + 1) / Double(Self.parts)
                let from = head - tail * (1 - Double(i) / Double(Self.parts)), to = head - tail * (1 - near)
                guard to > 0, from < 1 else { continue }
                glow.stroke(path.trimmedPath(from: max(0, from), to: min(1, to)),
                            with: .color(tint.opacity(near * near)),
                            style: StrokeStyle(lineWidth: 0.8 + 2.4 * near, lineCap: .butt))
            }
            guard head <= 1, let tip = path.trimmedPath(from: max(0, head - 0.012), to: max(0.001, head)).currentPoint else { continue }
            glow.fill(Path(ellipseIn: CGRect(x: tip.x - 7, y: tip.y - 7, width: 14, height: 14)), with: .radialGradient(
                Gradient(colors: [tint.opacity(dark ? 0.7 : 0.45), .clear]), center: tip, startRadius: 0, endRadius: 7))
            glow.fill(Path(ellipseIn: CGRect(x: tip.x - 2.2, y: tip.y - 2.2, width: 4.4, height: 4.4)),
                      with: .color(dark ? .white : tint))
            // Sparks fall behind the light and fade.
            for i in 1...5 {
                let back = head - Double(i) * 0.055
                guard back > 0.01, let spot = path.trimmedPath(from: max(0, back - 0.01), to: back).currentPoint else { continue }
                let turn = Double(i) * 2.4 + Double(light) * 1.7 + head * 9
                let r = 1.1 - Double(i) * 0.13, reach = 1.5 + Double(i) * 0.9
                glow.fill(Path(ellipseIn: CGRect(x: spot.x + cos(turn) * reach - r, y: spot.y + sin(turn) * reach - r, width: r * 2, height: r * 2)),
                          with: .color(tint.opacity(0.75 - Double(i) * 0.12)))
            }
        }
    }

    var body: some View {
        TimelineView(Beat.clock) { now in
            Canvas { context, size in draw(context, size, now.date) }
        }
    }
}

private struct NetworkLink: View {
    let curve: Curve, state: AgentGraph.State, tint: Color
    let dimmed: Bool, still: Bool, animated: Bool
    var out = true, back = false
    @Environment(\.colorScheme) private var scheme
    @PanelState private var drawn: CGFloat = 0

    var body: some View {
        ZStack {
            GeometryReader { geo in
                let unit = { (p: CGPoint) in UnitPoint(x: p.x / max(1, geo.size.width), y: p.y / max(1, geo.size.height)) }
                let strong = state == .idle ? 0.28 : 0.75
                curve.trim(from: 0, to: drawn)
                    .stroke(LinearGradient(colors: [tint.opacity(strong * 0.35), tint.opacity(strong)],
                                           startPoint: unit(curve.a), endPoint: unit(curve.b)),
                            style: StrokeStyle(lineWidth: state == .active && still ? 3 : 1.5, lineCap: .round,
                                               dash: state == .idle ? [2, 6] : []))
            }
            if state == .active && !still {
                if out { LinkLight(curve: curve, tint: tint, dark: scheme == .dark).transition(.opacity) }
                if back {
                    LinkLight(curve: Curve(a: curve.b, b: curve.a, sag: curve.sag), tint: tint, dark: scheme == .dark,
                              delay: out ? 0.25 : 0).transition(.opacity)
                }
            }
        }
        .opacity(dimmed ? 0.22 : 1)
        .onAppear {
            // A link that joins a running picture draws itself from its start.
            if animated && !still { withAnimation(.easeOut(duration: 0.7)) { drawn = 1 } } else { drawn = 1 }
        }
    }
}

/// The circle of one node with everything that moves around it.
private struct NetworkOrb<Icon: View>: View {
    let side: CGFloat, state: AgentGraph.State, tint: Color
    let chosen: Bool, still: Bool
    /// The colors of the AIs that work now. They circle around LidRelay.
    var moons = [Color]()
    var badge: (symbol: String, color: Color)? = nil
    @ViewBuilder let icon: Icon
    @Environment(\.colorScheme) private var scheme
    @PanelState private var burst = false

    private var working: Bool { state == .active && !still }

    private func motion(_ date: Date) -> some View {
        let turn = date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 2.6) / 2.6
        let breath = 0.5 + 0.5 * sin(date.timeIntervalSinceReferenceDate * 2 * .pi / Beat.length)
        return ZStack {
            Circle().fill(tint).blur(radius: side * 0.3).opacity(0.28 + 0.27 * breath).scaleEffect(1.05 + 0.08 * breath)
            ForEach(0..<Beat.lights, id: \.self) { light in
                // A ripple starts when the light arrives and leaves the circle.
                let head = Beat.ease(Beat.phase(date, light)) * 1.34
                let age = max(0, (head - 1) / 0.34)
                Circle().stroke(tint, lineWidth: 1.5 * (1 - age)).scaleEffect(1 + 0.75 * age).opacity(age > 0 ? 0.7 * (1 - age) : 0)
            }
            Circle().trim(from: 0, to: 0.72)
                .stroke(AngularGradient(colors: [tint.opacity(0), tint], center: .center,
                                        startAngle: .zero, endAngle: .degrees(259)),
                        style: StrokeStyle(lineWidth: 2, lineCap: .round))
                .rotationEffect(.degrees(turn * 360)).padding(-3.5)
        }
    }

    /// Two dashed orbits turn against each other. Every working AI is a moon on the outer one.
    private func orbits(_ date: Date) -> some View {
        let t = date.timeIntervalSinceReferenceDate
        return ZStack {
            Circle().stroke(tint.opacity(0.35), style: StrokeStyle(lineWidth: 1, dash: [1.5, 5]))
                .frame(width: side * 1.42, height: side * 1.42).rotationEffect(.degrees((t * 14).truncatingRemainder(dividingBy: 360)))
            Circle().stroke(tint.opacity(0.22), style: StrokeStyle(lineWidth: 1, dash: [10, 7]))
                .frame(width: side * 1.78, height: side * 1.78).rotationEffect(.degrees(-(t * 9).truncatingRemainder(dividingBy: 360)))
            ForEach(moons.indices, id: \.self) { i in
                let angle = t * 0.9 + Double(i) * 2 * .pi / Double(moons.count)
                Circle().fill(moons[i]).frame(width: 5, height: 5).shadow(color: moons[i], radius: 4)
                    .offset(x: cos(angle) * side * 0.89, y: sin(angle) * side * 0.89)
            }
        }
    }

    var body: some View {
        icon.frame(width: side, height: side)
            .background {
                ZStack {
                    Circle().fill(Look.canvas)
                    Circle().fill(LinearGradient(colors: [tint.opacity(state == .idle ? 0.06 : 0.26), tint.opacity(0.05)],
                                                 startPoint: .topLeading, endPoint: .bottomTrailing))
                    // Light from above gives the circle depth.
                    Circle().strokeBorder(LinearGradient(colors: [tint.opacity(state == .idle ? 0.4 : 1), tint.opacity(state == .idle ? 0.2 : 0.45)],
                                                         startPoint: .top, endPoint: .bottom), lineWidth: chosen ? 2.5 : 1.25)
                    Circle().inset(by: 1.5).trim(from: 0.58, to: 0.92)
                        .stroke(Color.white.opacity(scheme == .dark ? 0.22 : 0.8), lineWidth: 1)
                }.shadow(color: .black.opacity(scheme == .dark ? 0.45 : 0.14), radius: 5, y: 2)
            }
            .overlay(alignment: .bottomTrailing) {
                if let badge {
                    Image(systemName: badge.symbol).font(.system(size: side * 0.2, weight: .heavy)).foregroundStyle(.white)
                        .frame(width: side * 0.38, height: side * 0.38).background(badge.color, in: Circle())
                        .overlay(Circle().stroke(Look.canvas, lineWidth: 1.5))
                        .offset(x: side * 0.08, y: side * 0.08).transition(.scale.combined(with: .opacity))
                }
            }
            .background {
                if !moons.isEmpty && !still {
                    TimelineView(Beat.clock) { now in orbits(now.date) }.transition(.opacity)
                }
                if working {
                    TimelineView(Beat.clock) { now in motion(now.date) }.transition(.opacity)
                } else if state == .active {
                    Circle().stroke(tint, lineWidth: 2).padding(-3.5)
                }
                Circle().stroke(tint, lineWidth: burst ? 0 : 3).scaleEffect(burst ? 2.3 : 1).opacity(burst ? 0 : 0.001)
            }
            .onChange(of: state) { _, now in
                // One wave when the part finishes. It ends by itself.
                guard now == .done, !still else { return }
                burst = false
                withAnimation(.easeOut(duration: 0.8)) { burst = true }
            }
    }
}

/// Light moves only along links that work right now.
struct AgentNetwork: View {
    let current: AgentGraph
    let events: [RunEvent]
    let large: Bool
    /// The size of the picture behind a conversation. It has no names, controls or sky of its own.
    private var backdrop: CGFloat?
    /// The size of the picture in its own place above a conversation. It has no frame there.
    private var stage: CGFloat?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var scheme
    @PanelState private var selected: String?
    @PanelState private var hovered: String?
    @PanelState private var settled = false
    @PanelState private var replay: AgentReplay?
    @PanelState private var frame: AgentGraph?
    @PanelState private var moment = 0.0
    @PanelState private var playing = false
    @PanelState private var enlarged = false

    /// `moment` opens the picture inside the replay, at that second of the run.
    init(graph: AgentGraph, events: [RunEvent], large: Bool = false, moment: Double? = nil) {
        current = graph
        self.events = events
        self.large = large
        guard let moment, let start = AgentReplay(events: events, talk: graph.talk) else { return }
        _replay = PanelState(initialValue: start)
        _frame = PanelState(initialValue: start.graph(at: moment))
        _moment = PanelState(initialValue: moment)
    }

    /// The picture with names and a replay, for `NetworkStage`.
    fileprivate init(stage graph: AgentGraph, events: [RunEvent], scale: CGFloat, moment: Double? = nil) {
        self.init(graph: graph, events: events, moment: moment)
        stage = scale
    }

    /// The picture alone, for `NetworkBackdrop`.
    fileprivate init(backdrop graph: AgentGraph, scale: CGFloat) {
        current = graph
        events = []
        large = scale > 1.3
        backdrop = scale
    }

    /// The run as it is now, or the shown moment of its replay.
    private var graph: AgentGraph { frame ?? current }
    private var shown: [RunEvent] { replay.map { $0.events(at: moment) } ?? events }
    private var finished: Bool { current.nodes.last?.state != .idle }

    private static let base: CGFloat = 252, crew: CGFloat = 76
    private var scale: CGFloat { backdrop ?? stage ?? (large ? 1.6 : 1) }
    /// In its own place the picture is lower, to leave room for the conversation.
    private static let tight: CGFloat = 214
    private var base: CGFloat { stage == nil ? Self.base : Self.tight }
    /// The lowest row stays free while a tool can still appear, so that nothing moves then.
    private var spare: CGFloat { finished && !current.nodes.contains { $0.kind == .tool } ? base * 0.2 * scale : 0 }
    private var height: CGFloat { (base + (current.nodes.contains { $0.kind == .agent } ? Self.crew : 0)) * scale }

    private func show(_ seconds: Double) {
        guard let replay else { return }
        moment = min(replay.length, max(0, seconds))
        let next = moment >= replay.length ? nil : replay.graph(at: moment)
        if next != frame { frame = next }
    }
    private func play() {
        if replay == nil { replay = AgentReplay(events: events, talk: current.talk); moment = 0 }
        guard let replay else { return }
        selected = nil
        if moment >= replay.length { moment = 0 }
        show(moment)
        playing = true
    }
    private func leave() { playing = false; replay = nil; frame = nil; moment = 0 }

    /// Agents above their AI, AIs above LidRelay, tools below it, the request on the left and the result on the right.
    static func position(_ node: AgentGraph.Node, in graph: AgentGraph, size: CGSize, scale k: CGFloat = 1, base: CGFloat = base) -> CGPoint {
        let edge = base < Self.base ? 41 * k : 48 * k
        let top = size.height - base * k
        let middle = top + base * k / 2
        switch node.kind {
        case .request: return CGPoint(x: 34 * k, y: middle)
        case .relay: return CGPoint(x: size.width / 2, y: middle)
        case .result: return CGPoint(x: size.width - 34 * k, y: middle)
        case .ai, .tool:
            let row = graph.nodes.filter { $0.kind == node.kind }
            let index = CGFloat(row.firstIndex(of: node) ?? 0)
            let gap = min(k < 1 ? 160 * k : 120 * k * k, (size.width - 72 * k) / CGFloat(max(1, row.count - 1)))
            let x = size.width / 2 + (index - CGFloat(row.count - 1) / 2) * gap
            return CGPoint(x: x, y: node.kind == .ai ? top + edge : size.height - edge)
        case .agent:
            // Centered above the AIs that started them, but always inside the picture.
            let row = graph.nodes.filter { $0.kind == .agent }
            let owners = row.compactMap { agent in graph.nodes.first { $0.id == agent.parent } }
            let center = owners.map { position($0, in: graph, size: size, scale: k, base: base).x }.reduce(0, +) / CGFloat(max(1, owners.count))
            let count = CGFloat(row.count - 1), gap = count > 0 ? min(64 * k, (size.width - 56 * k) / count) : 0
            let start = min(max(28 * k, center - count * gap / 2), size.width - 28 * k - count * gap)
            return CGPoint(x: start + CGFloat(row.firstIndex(of: node) ?? 0) * gap, y: 42 * k)
        }
    }

    /// Messages have their own color, so that they differ from the work that LidRelay hands out.
    private var voice: Color { scheme == .dark ? Color(red: 0.76, green: 0.6, blue: 1) : Color(red: 0.5, green: 0.25, blue: 0.9) }

    private func color(_ state: AgentGraph.State) -> Color {
        switch state {
        case .active: return Look.accent
        case .done: return Look.done
        case .warning: return .orange
        case .idle: return .secondary
        }
    }

    /// Every AI has its own light. Its state is also shown by the badge, the ring and the text.
    private func light(_ key: String) -> Color? {
        let dark = scheme == .dark
        switch key {
        case "CLAUDE": return dark ? Color(red: 1, green: 0.6, blue: 0.42) : Color(red: 0.82, green: 0.36, blue: 0.18)
        case "CODEX": return dark ? Color(red: 0.32, green: 0.86, blue: 0.86) : Color(red: 0, green: 0.52, blue: 0.56)
        case "ANTIGRAVITY": return dark ? Color(red: 0.5, green: 0.64, blue: 1) : Color(red: 0.2, green: 0.38, blue: 0.92)
        default: return nil
        }
    }
    private func tint(_ node: AgentGraph.Node?) -> Color {
        guard let node else { return .secondary }
        guard node.state == .active || node.state == .done else { return color(node.state) }
        return light(node.kind == .agent ? node.parent : node.id) ?? color(node.state)
    }

    /// While the pointer rests on a node, only its own links stay bright.
    private func dimmed(_ link: (from: String, to: String, state: AgentGraph.State)) -> Bool {
        guard let focus = hovered ?? selected, graph.nodes.contains(where: { $0.id == focus }) else { return false }
        return link.from != focus && link.to != focus
    }

    @ViewBuilder private func icon(_ node: AgentGraph.Node) -> some View {
        switch node.kind {
        case .ai: BrandMark(key: node.id == "ANTIGRAVITY" ? "GEMINI" : node.id).scaleEffect(large ? 1.45 : 1.1)
        case .relay: RelayGlyph(working: (node.state == .active || graph.moving) && !reduceMotion).frame(width: 21 * scale, height: 21 * scale)
        case .agent: Image(systemName: "person.fill").font(.system(size: 10 * scale))
        case .request: Image(systemName: "text.bubble")
        case .result: Image(systemName: node.state == .done ? "checkmark" : node.state == .warning ? "exclamationmark" : "doc")
        case .tool:
            Image(systemName: ["shell": "terminal", "web": "globe", "github": "chevron.left.forwardslash.chevron.right"][node.id]
                  ?? "wrench.and.screwdriver")
        }
    }

    private func status(_ node: AgentGraph.Node) -> String {
        switch node.state {
        case .active: return tr("실행 중")
        case .done: return tr("완료")
        case .warning: return tr("확인 필요")
        case .idle: return tr("대기")
        }
    }

    private func name(_ node: AgentGraph.Node) -> some View {
        Text(tr(node.title)).font((large ? Font.callout : .caption).weight(node.state == .active ? .semibold : .regular))
            .foregroundStyle(node.state == .idle ? .secondary : .primary).lineLimit(1).frame(height: line)
            .frame(maxWidth: node.kind == .agent ? 50 * scale : nil)
            .padding(.horizontal, 4)
            .background(Look.canvas.opacity(node.kind == .ai ? 0.9 : 0), in: Capsule())
    }

    /// Height of a name. The circle keeps its place on the link when this changes.
    private var line: CGFloat { large ? 18 : 14 }

    private func orb(_ node: AgentGraph.Node, chosen: Bool) -> some View {
        let big = node.kind == .relay
        return NetworkOrb(side: (big ? 46 : node.kind == .agent ? 22 : 34) * scale, state: node.state, tint: tint(node), chosen: chosen, still: reduceMotion,
                          moons: big ? graph.nodes.filter { $0.kind == .ai && $0.state == .active }.map { tint($0) } : [],
                          badge: node.kind != .ai ? nil : node.state == .done ? ("checkmark", color(.done))
                              : node.state == .warning ? ("exclamationmark", .orange) : nil) {
            icon(node).contentTransition(.symbolEffect(.replace))
        }
    }

    private func label(_ node: AgentGraph.Node) -> some View {
        let big = node.kind == .relay
        let above = node.kind == .ai || node.kind == .agent
        let open = selected == node.id
        return Button {
            withAnimation(reduceMotion ? nil : .snappy(duration: 0.25)) { selected = open ? nil : node.id }
        } label: {
            // Names stay off the links: above an AI, below a tool and beside LidRelay.
            VStack(spacing: 5) {
                if above { name(node) }
                orb(node, chosen: open)
                .overlay(alignment: .bottomTrailing) {
                    if big { name(node).fixedSize().offset(x: large ? 88 : 68, y: large ? 4 : 1) }
                }
                if !above && !big { name(node) }
            }.contentShape(Rectangle())
        }.buttonStyle(.plain)
            .scaleEffect(hovered == node.id && !reduceMotion ? 1.07 : 1)
            .onHover { inside in
                withAnimation(reduceMotion ? nil : .easeOut(duration: 0.16)) {
                    if inside { hovered = node.id } else if hovered == node.id { hovered = nil }
                }
            }
            .accessibilityLabel([tr(node.title), node.note.isEmpty ? nil : tr(node.note), status(node)]
                .compactMap { $0 }.joined(separator: " · "))
    }

    /// Slow clouds in the colors of the AIs that work, behind a field of stars.
    private func sky(_ context: GraphicsContext, _ size: CGSize, _ time: Double) {
        let dark = scheme == .dark, k = scale
        let hub = CGPoint(x: size.width / 2, y: size.height - base * k / 2), reach = max(size.width, base * k) * 0.62
        if graph.moving {
            let busy = graph.nodes.filter { $0.kind == .ai && $0.state == .active }
            let clouds = busy.isEmpty ? [color(.active)] : busy.map { tint($0) }
            for (i, cloud) in clouds.enumerated() {
                let angle = time * 0.22 + Double(i) * 2 * .pi / Double(clouds.count)
                let spot = CGPoint(x: hub.x + cos(angle) * size.width * 0.24, y: hub.y + sin(angle * 1.3) * size.height * 0.24)
                context.fill(Path(CGRect(origin: .zero, size: size)), with: .radialGradient(
                    Gradient(colors: [cloud.opacity(dark ? 0.2 : 0.13), cloud.opacity(0)]), center: spot, startRadius: 0, endRadius: reach * 0.8))
            }
        }
        // The places come from the index, so the stars stay where they are.
        for i in 0..<Int(size.width * size.height / (420 * k)) {
            let seed = Double(i) + 1
            let x = (seed * 0.754877666).truncatingRemainder(dividingBy: 1) * size.width
            let y = (seed * 0.569840291).truncatingRemainder(dividingBy: 1) * size.height
            let near = 1 - min(1, hypot(x - hub.x, y - hub.y) / reach)
            let twinkle = graph.moving ? 0.65 + 0.35 * sin(time * 1.6 + seed * 1.9) : 1
            let r = i % 7 == 0 ? 1.0 : 0.6
            context.fill(Path(ellipseIn: CGRect(x: x - r, y: y - r, width: r * 2, height: r * 2)),
                         with: .color(.primary.opacity((0.05 + (dark ? 0.32 : 0.2) * near) * twinkle)))
        }
    }

    private var field: some View {
        let edge = RoundedRectangle(cornerRadius: 16, style: .continuous)
        return SwiftUI.Group {
            if graph.moving && !reduceMotion {
                TimelineView(AnimationTimelineSchedule(minimumInterval: 1 / 15)) { now in
                    Canvas { sky($0, $1, now.date.timeIntervalSinceReferenceDate) }
                }
            } else {
                Canvas { sky($0, $1, 0) }
            }
        }
        .background(LinearGradient(colors: stage != nil ? [.clear] : scheme == .dark ? [Look.raised, Look.deep]
                                       : [Look.raised, Look.deep],
                                   startPoint: .top, endPoint: .bottom))
        .mask {
            // Without a frame the sky fades into the window.
            if stage != nil {
                LinearGradient(stops: [.init(color: .clear, location: 0), .init(color: .black, location: 0.25),
                                       .init(color: .black, location: 0.75), .init(color: .clear, location: 1)], startPoint: .leading, endPoint: .trailing)
                    .mask(LinearGradient(stops: [.init(color: .clear, location: 0), .init(color: .black, location: 0.3), .init(color: .black, location: 0.65), .init(color: .clear, location: 1)], startPoint: .top, endPoint: .bottom))
            } else { edge }
        }
        .overlay(edge.strokeBorder(LinearGradient(colors: [Color.primary.opacity(0.16), Color.primary.opacity(0.05)], startPoint: .top, endPoint: .bottom)).opacity(stage == nil ? 1 : 0))
        .accessibilityHidden(true)
    }

    private static func clock(_ seconds: Double) -> String {
        String(format: "%d:%02d", Int(seconds) / 60, Int(seconds) % 60)
    }

    /// When every AI worked and when messages were sent. Drag to any moment of the run.
    private func schedule(_ replay: AgentReplay) -> some View {
        let lanes = AgentTrace.lanes(replay.spans.map(\.event))
        return GeometryReader { geo in
            let x = { (seconds: Double) in geo.size.width * CGFloat(seconds / replay.length) }
            ZStack(alignment: .topLeading) {
                ForEach(lanes.indices, id: \.self) { row in
                    let key = lanes[row], hue = light(key) ?? .secondary
                    Capsule().fill(Color.primary.opacity(0.07)).frame(height: 6).offset(y: CGFloat(row) * 11)
                    ForEach(replay.spans.indices, id: \.self) { i in
                        let span = replay.spans[i]
                        if AgentTrace.key(span.event) == key {
                            Capsule().fill(hue.opacity(span.from <= moment ? 1 : 0.35))
                                .frame(width: max(4, x(span.to) - x(span.from)), height: 6)
                                .offset(x: min(x(span.from), geo.size.width - 4), y: CGFloat(row) * 11)
                        }
                    }
                    ForEach(replay.words.indices, id: \.self) { i in
                        if replay.words[i].message.from == key {
                            Circle().fill(voice).frame(width: 6, height: 6).overlay(Circle().stroke(.white, lineWidth: 1))
                                .offset(x: x(replay.words[i].at) - 3, y: CGFloat(row) * 11)
                        }
                    }
                }
                Capsule().fill(Color.primary).frame(width: 2, height: CGFloat(lanes.count) * 11 + 3)
                    .offset(x: x(moment) - 1, y: -4)
            }
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0).onChanged { drag in
                playing = false
                show(Double(drag.location.x / max(1, geo.size.width)) * replay.length)
            })
        }
        .frame(height: CGFloat(lanes.count) * 11)
        .accessibilityElement().accessibilityLabel(tr("작업 시간표")).accessibilityValue(Self.clock(moment))
        .accessibilityAdjustableAction { change in
            playing = false
            show(moment + (change == .increment ? 1 : -1) * replay.length / 20)
        }
    }

    private func control(_ symbol: String, _ title: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol).font(.system(size: 11, weight: .semibold)).frame(width: 24, height: 24)
                .background(.ultraThinMaterial, in: Circle()).overlay(Circle().strokeBorder(Color.primary.opacity(0.12)))
                .contentShape(Circle())
        }.buttonStyle(.plain).named(LocalizedStringKey(title))
    }

    /// While a run goes on there is only one button. In a small place it needs no row of its own.
    private var corner: Bool { stage != nil && replay == nil && !finished }

    /// The row below the picture. A replay is offered once the run has ended.
    @ViewBuilder private var controls: some View {
        HStack(spacing: 8) {
            if let replay {
                control(playing ? "pause.fill" : "play.fill", playing ? "일시 정지" : "계속 재생") { if playing { playing = false } else { play() } }
                schedule(replay)
                Text(Self.clock(moment) + " / " + Self.clock(replay.length)).font(.caption).monospacedDigit().foregroundStyle(.secondary).fixedSize()
                control("xmark", "재생 끝내기") { leave() }
            } else {
                if finished && AgentReplay(events: events, talk: current.talk) != nil {
                    Button { play() } label: {
                        Label("작업 과정 다시 재생", systemImage: "play.fill").font(.caption.weight(.medium))
                            .padding(.horizontal, 10).frame(height: 24).background(.ultraThinMaterial, in: Capsule())
                            .overlay(Capsule().strokeBorder(Color.primary.opacity(0.12))).contentShape(Capsule())
                    }.buttonStyle(.plain)
                }
                Spacer(minLength: 0)
            }
            if !large { control("arrow.up.left.and.arrow.down.right", "연결망 크게 보기") { playing = false; enlarged = true } }
        }
    }

    private func facts(_ title: String, _ detail: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).fontWeight(.medium).foregroundStyle(.primary)
            if !detail.isEmpty { Text(detail).foregroundStyle(.secondary).lineLimit(3).textSelection(.enabled) }
        }.frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder private func messages(_ all: [PeerMessage], _ count: Int) -> some View {
        let rows = Array(all.suffix(count))
        ForEach(rows.indices, id: \.self) { i in
            HStack(alignment: .firstTextBaseline, spacing: 7) {
                Image(systemName: "bubble.left.and.bubble.right.fill").font(.caption2).foregroundStyle(voice).accessibilityHidden(true)
                facts(SoloChoice.label(rows[i].from) + " → " + rows[i].to.map { SoloChoice.label($0) }.joined(separator: ", "), rows[i].text)
            }
        }
    }

    /// The selected part, or everything that works right now.
    @ViewBuilder private var details: some View {
        if let node = graph.nodes.first(where: { $0.id == selected }) {
            let mine = Array(AgentGraph.events(node.id, shown).suffix(3).reversed())
            VStack(alignment: .leading, spacing: 8) {
                facts([tr(node.title), node.note.isEmpty || node.kind == .agent ? nil : tr(node.note), status(node)]
                    .compactMap { $0 }.joined(separator: " · "), node.kind == .agent ? node.note : "")
                ForEach(mine.indices, id: \.self) { i in facts(tr(mine[i].title), mine[i].displayDetail) }
                messages(graph.talk.filter { $0.from == node.id || $0.to.contains(node.id) }, 4)
                ForEach(graph.nodes.filter { $0.parent == node.id && node.id != "relay" }) { agent in
                    facts(tr(agent.title) + " · " + status(agent), agent.note)
                }
            }
        } else {
            let now = graph.nodes.filter { $0.state == .active }
            ForEach(now) { node in
                if node.kind == .agent { facts(tr(node.title), node.note) } else {
                let event = node.kind == .ai ? AgentGraph.events(node.id, shown).last { $0.state == "running" } : nil
                facts([tr(node.title), node.note.isEmpty ? nil : tr(node.note)].compactMap { $0 }.joined(separator: " · "),
                      event?.displayDetail ?? "")
                }
            }
            if graph.peers.contains(where: { $0.state == .active }) { messages(graph.talk, large ? 4 : 2) }
        }
        if graph.hidden > 0 {
            Text(String(format: tr("다른 에이전트 %d개"), graph.hidden)).font(.caption).foregroundStyle(.secondary)
        }
    }

    /// A link has the color of the AI at one of its ends.
    private func hue(_ link: (from: String, to: String, state: AgentGraph.State)) -> Color {
        guard link.state == .active || link.state == .done, let key = light(link.to) ?? light(link.from) else { return color(link.state) }
        return key
    }

    private func picture(_ size: CGSize) -> some View {
        let spots = Dictionary(graph.nodes.map { ($0.id, Self.position($0, in: graph, size: size, scale: scale, base: base)) }, uniquingKeysWith: { first, _ in first })
        return ZStack {
            ForEach(graph.links, id: \.to) { link in
                // The request flows into LidRelay, everything else starts there.
                NetworkLink(curve: Curve(a: spots[link.from] ?? .zero, b: spots[link.to] ?? .zero), state: link.state,
                            tint: hue(link), dimmed: dimmed(link), still: reduceMotion, animated: settled)
                    .transition(.opacity)
            }.allowsHitTesting(false).accessibilityHidden(true)
            ForEach(graph.peers) { pair in
                let a = spots[pair.a] ?? .zero, b = spots[pair.b] ?? .zero
                // A link past another AI goes below its circle.
                let beside = !graph.nodes.contains { $0.kind == .ai && (spots[$0.id] ?? .zero).x > a.x + 1 && (spots[$0.id] ?? .zero).x < b.x - 1 }
                NetworkLink(curve: Curve(a: a, b: b, sag: (beside ? 9 : 34) * scale), state: pair.state, tint: voice,
                            dimmed: dimmed((pair.a, pair.b, pair.state)), still: reduceMotion, animated: settled,
                            out: pair.out, back: pair.back)
                    .transition(.opacity)
            }.allowsHitTesting(false).accessibilityHidden(true)
            ForEach(graph.nodes) { node in
                let spot = spots[node.id] ?? .zero
                // The circle, not the whole label, sits on the link.
                let shift: CGFloat = node.kind == .relay ? 0 : node.kind == .ai || node.kind == .agent ? -(line + 5) / 2 : (line + 5) / 2
                if backdrop != nil {
                    orb(node, chosen: false).transition(.opacity).position(spot)
                } else {
                    label(node).fixedSize().transition(.scale(scale: 0.3).combined(with: .opacity))
                        .position(x: spot.x, y: spot.y + shift)
                }
            }
        }
    }

    var body: some View {
        if backdrop != nil {
            GeometryReader { geo in picture(geo.size) }
                .frame(height: height)
                .animation(reduceMotion ? nil : .smooth(duration: 0.5), value: graph)
                .onAppear { settled = true }
        } else {
            panel
        }
    }

    private var panel: some View {
        VStack(alignment: .leading, spacing: stage == nil ? 10 : 2) {
            GeometryReader { geo in picture(geo.size) }
                .frame(maxWidth: stage.map { 640 * $0 }).frame(maxWidth: .infinity)
                .frame(height: height).frame(height: height - spare, alignment: .top)
                .background { field }
                .animation(reduceMotion ? nil : .smooth(duration: 0.5), value: graph)
                .overlay(alignment: .bottomTrailing) { if corner { controls } }
            if !corner { controls }
            if stage == nil || selected != nil { details.font(.callout) }
        }
        .onAppear { settled = true }
        .task(id: playing) {
            guard playing, let replay else { return }
            var last = Date()
            while !Task.isCancelled && moment < replay.length {
                try? await Task.sleep(for: .milliseconds(50))
                let now = Date()
                guard !Task.isCancelled else { return }
                show(moment + now.timeIntervalSince(last) * replay.speed)
                last = now
            }
            if !Task.isCancelled { playing = false }
        }
        // A run that goes on is more important than its past.
        .onChange(of: finished) { _, ended in if !ended { leave() } }
        .sheet(isPresented: $enlarged) {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text("작업 연결망").font(.title3.weight(.semibold))
                    Spacer()
                    Button("닫기") { enlarged = false }.keyboardShortcut(.cancelAction)
                }
                ScrollView { AgentNetwork(graph: current, events: events, large: true) }
            }.padding(20).frame(width: 860, height: 640)
        }
        .accessibilityElement(children: .contain).accessibilityLabel("작업 연결망")
    }
}

extension AgentGraph {
    /// The network of one run, the same in the work panel and behind the conversation.
    init(run job: Conversation?, turn: Turn?) {
        let running = job?.status == "running" && job?.finished == false && turn?.approval == nil
        self.init(events: turn?.events ?? [], agents: turn?.agents ?? [], talk: turn?.talk ?? [], phase: job?.phase,
                  live: running, finished: job?.finished == true, succeeded: JobAlerts.notice(job?.status ?? "") == "작업 완료")
    }
}

/// Where the main window shows the network of the open conversation.
enum NetworkPlace: String {
    case stage, behind, hidden
    static let key = "networkPlace"
}

/// The network in its own place above the conversation, so that no text covers it. It is open
/// while the AIs work and folds to one line when they end.
struct NetworkStage: View {
    let graph: AgentGraph, events: [RunEvent], live: Bool
    /// A low window gets a smaller picture.
    var low = false
    var moment: Double? = nil
    @AppStorage(NetworkPlace.key) private var place = NetworkPlace.stage
    @PanelState private var chosen: Bool?
    private var open: Bool { chosen ?? (live || moment != nil) }

    var body: some View {
        if place == .stage {
            VStack(spacing: 0) {
                Button {
                    // The place changes in one step. If it slid, the conversation below would be laid
                    // out again for every frame and tremble. Only the picture fades in.
                    chosen = !open
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "point.3.connected.trianglepath.dotted").font(.caption)
                        Text("작업 연결망").font(.caption.weight(.medium))
                        Image(systemName: open ? "chevron.up" : "chevron.down").font(.system(size: 8, weight: .semibold))
                        Spacer(minLength: 0)
                    }.foregroundStyle(.secondary).frame(height: 26).contentShape(Rectangle())
                }.buttonStyle(.plain).accessibilityValue(tr(open ? "펼쳐짐" : "접힘"))
                if open {
                    AgentNetwork(stage: graph, events: events, scale: low ? 0.62 : 0.84, moment: moment)
                        .padding(.top, 4).padding(.bottom, 8).modifier(FadeIn())
                }
            }
            .frame(maxWidth: 688).padding(.horizontal, 20).frame(maxWidth: .infinity).clipped()
            Divider()
        }
    }
}

/// The network of the shown run, faint behind the conversation. It never takes clicks, and it is
/// brighter while the AIs work.
struct NetworkBackdrop: View {
    let graph: AgentGraph
    @AppStorage(NetworkPlace.key) private var place = NetworkPlace.stage
    @Environment(\.accessibilityReduceTransparency) private var solid
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.colorScheme) private var scheme

    private var strength: Double {
        let dark = scheme == .dark
        return graph.moving ? (dark ? 0.34 : 0.3) : (dark ? 0.26 : 0.24)
    }

    var body: some View {
        if place == .behind && !solid && contrast == .standard {
            GeometryReader { geo in
                let scale = min(2.1, geo.size.width / 400, geo.size.height / 400)
                AgentNetwork(backdrop: graph, scale: scale)
                    .frame(width: min(geo.size.width, 430 * scale))
                    .frame(width: geo.size.width, height: geo.size.height)
            }
            .compositingGroup().opacity(strength).animation(.easeInOut(duration: 0.8), value: graph.moving)
            .allowsHitTesting(false).accessibilityHidden(true)
        }
    }
}
