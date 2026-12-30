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
    static let clock = AnimationTimelineSchedule(minimumInterval: 1 / 45)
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
            glow.fill(Path(ellipseIn: CGRect(x: tip.x - 2.2, y: tip.y - 2.2, width: 4.4, height: 4.4)),
                      with: .color(dark ? .white : tint))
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

    var body: some View {
        icon.frame(width: side, height: side)
            .background {
                ZStack {
                    Circle().fill(Color(nsColor: .windowBackgroundColor))
                    Circle().fill(LinearGradient(colors: [tint.opacity(state == .idle ? 0.06 : 0.26), tint.opacity(0.05)],
                                                 startPoint: .topLeading, endPoint: .bottomTrailing))
                    // Light from above gives the circle depth.
                    Circle().strokeBorder(LinearGradient(colors: [tint.opacity(state == .idle ? 0.4 : 1), tint.opacity(state == .idle ? 0.2 : 0.45)],
                                                         startPoint: .top, endPoint: .bottom), lineWidth: chosen ? 2.5 : 1.25)
                    Circle().inset(by: 1.5).trim(from: 0.58, to: 0.92)
                        .stroke(Color.white.opacity(scheme == .dark ? 0.22 : 0.8), lineWidth: 1)
                }.shadow(color: .black.opacity(scheme == .dark ? 0.45 : 0.14), radius: 5, y: 2)
            }
            .background {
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
    let graph: AgentGraph
    let events: [RunEvent]
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var scheme
    @PanelState private var selected: String?
    @PanelState private var hovered: String?
    @PanelState private var settled = false

    private static let base: CGFloat = 252, crew: CGFloat = 76
    private var height: CGFloat { Self.base + (graph.nodes.contains { $0.kind == .agent } ? Self.crew : 0) }

    /// Agents above their AI, AIs above LidRelay, tools below it, the request on the left and the result on the right.
    static func position(_ node: AgentGraph.Node, in graph: AgentGraph, size: CGSize) -> CGPoint {
        let top = size.height - base
        let middle = top + base / 2
        switch node.kind {
        case .request: return CGPoint(x: 34, y: middle)
        case .relay: return CGPoint(x: size.width / 2, y: middle)
        case .result: return CGPoint(x: size.width - 34, y: middle)
        case .ai, .tool:
            let row = graph.nodes.filter { $0.kind == node.kind }
            let index = CGFloat(row.firstIndex(of: node) ?? 0)
            let gap = min(120, (size.width - 72) / CGFloat(max(1, row.count - 1)))
            let x = size.width / 2 + (index - CGFloat(row.count - 1) / 2) * gap
            return CGPoint(x: x, y: node.kind == .ai ? top + 48 : size.height - 48)
        case .agent:
            // Centered above the AIs that started them, but always inside the picture.
            let row = graph.nodes.filter { $0.kind == .agent }
            let owners = row.compactMap { agent in graph.nodes.first { $0.id == agent.parent } }
            let center = owners.map { position($0, in: graph, size: size).x }.reduce(0, +) / CGFloat(max(1, owners.count))
            let count = CGFloat(row.count - 1), gap = count > 0 ? min(64, (size.width - 56) / count) : 0
            let start = min(max(28, center - count * gap / 2), size.width - 28 - count * gap)
            return CGPoint(x: start + CGFloat(row.firstIndex(of: node) ?? 0) * gap, y: 42)
        }
    }

    /// Messages have their own color, so that they differ from the work that LidRelay hands out.
    private var voice: Color { scheme == .dark ? Color(red: 0.76, green: 0.6, blue: 1) : Color(red: 0.5, green: 0.25, blue: 0.9) }

    private func color(_ state: AgentGraph.State) -> Color {
        switch state {
        case .active: return scheme == .dark ? Color(red: 0.36, green: 0.72, blue: 1) : Color(red: 0.05, green: 0.42, blue: 0.95)
        case .done: return scheme == .dark ? Color(red: 0.35, green: 0.83, blue: 0.66) : Color(red: 0.05, green: 0.6, blue: 0.45)
        case .warning: return .orange
        case .idle: return .secondary
        }
    }

    /// While the pointer rests on a node, only its own links stay bright.
    private func dimmed(_ link: (from: String, to: String, state: AgentGraph.State)) -> Bool {
        guard let focus = hovered ?? selected, graph.nodes.contains(where: { $0.id == focus }) else { return false }
        return link.from != focus && link.to != focus
    }

    @ViewBuilder private func icon(_ node: AgentGraph.Node) -> some View {
        switch node.kind {
        case .ai: BrandMark(key: node.id == "ANTIGRAVITY" ? "GEMINI" : node.id)
        case .relay: RelayGlyph(working: (node.state == .active || graph.moving) && !reduceMotion).frame(width: 21, height: 21)
        case .agent: Image(systemName: "person.fill").font(.system(size: 10))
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
        Text(tr(node.title)).font(.caption.weight(node.state == .active ? .semibold : .regular))
            .foregroundStyle(node.state == .idle ? .secondary : .primary).lineLimit(1).frame(height: 14)
            .frame(maxWidth: node.kind == .agent ? 50 : nil)
            .padding(.horizontal, 4)
            .background(Color(nsColor: .windowBackgroundColor).opacity(node.kind == .ai ? 0.9 : 0), in: Capsule())
    }

    private func label(_ node: AgentGraph.Node) -> some View {
        let big = node.kind == .relay
        let above = node.kind == .ai || node.kind == .agent, side: CGFloat = big ? 46 : node.kind == .agent ? 22 : 34
        let open = selected == node.id
        return Button {
            withAnimation(reduceMotion ? nil : .snappy(duration: 0.25)) { selected = open ? nil : node.id }
        } label: {
            // Names stay off the links: above an AI, below a tool and beside LidRelay.
            VStack(spacing: 5) {
                if above { name(node) }
                NetworkOrb(side: side, state: node.state, tint: color(node.state), chosen: open, still: reduceMotion) {
                    icon(node).contentTransition(.symbolEffect(.replace))
                }
                .overlay(alignment: .bottomTrailing) {
                    if big { name(node).fixedSize().offset(x: 58, y: 1) }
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

    /// A quiet field of points that is brightest around LidRelay.
    private var field: some View {
        Canvas { context, size in
            let hub = CGPoint(x: size.width / 2, y: size.height - Self.base / 2), reach = max(size.width, Self.base) * 0.62
            if graph.moving {
                context.fill(Path(CGRect(origin: .zero, size: size)), with: .radialGradient(
                    Gradient(colors: [color(.active).opacity(scheme == .dark ? 0.13 : 0.08), .clear]),
                    center: hub, startRadius: 0, endRadius: reach))
            }
            for x in stride(from: 9.0, to: size.width, by: 18) {
                for y in stride(from: 9.0, to: size.height, by: 18) {
                    let near = 1 - min(1, hypot(x - hub.x, y - hub.y) / reach)
                    context.fill(Path(ellipseIn: CGRect(x: x - 0.6, y: y - 0.6, width: 1.2, height: 1.2)),
                                 with: .color(.primary.opacity(0.03 + 0.15 * near)))
                }
            }
        }
        .background(Color.primary.opacity(scheme == .dark ? 0.035 : 0.02))
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Color.primary.opacity(0.08)))
        .accessibilityHidden(true)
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
            let mine = Array(AgentGraph.events(node.id, events).suffix(3).reversed())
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
                let event = node.kind == .ai ? AgentGraph.events(node.id, events).last { $0.state == "running" } : nil
                facts([tr(node.title), node.note.isEmpty ? nil : tr(node.note)].compactMap { $0 }.joined(separator: " · "),
                      event?.displayDetail ?? "")
                }
            }
            if graph.peers.contains(where: { $0.state == .active }) { messages(graph.talk, 2) }
        }
        if graph.hidden > 0 {
            Text(String(format: tr("다른 에이전트 %d개"), graph.hidden)).font(.caption).foregroundStyle(.secondary)
        }
    }

    private func picture(_ size: CGSize) -> some View {
        let spots = Dictionary(graph.nodes.map { ($0.id, Self.position($0, in: graph, size: size)) }, uniquingKeysWith: { first, _ in first })
        return ZStack {
            ForEach(graph.links, id: \.to) { link in
                // The request flows into LidRelay, everything else starts there.
                NetworkLink(curve: Curve(a: spots[link.from] ?? .zero, b: spots[link.to] ?? .zero), state: link.state,
                            tint: color(link.state), dimmed: dimmed(link), still: reduceMotion, animated: settled)
                    .transition(.opacity)
            }.allowsHitTesting(false).accessibilityHidden(true)
            ForEach(graph.peers) { pair in
                let a = spots[pair.a] ?? .zero, b = spots[pair.b] ?? .zero
                // A link past another AI goes below its circle.
                let beside = !graph.nodes.contains { $0.kind == .ai && (spots[$0.id] ?? .zero).x > a.x + 1 && (spots[$0.id] ?? .zero).x < b.x - 1 }
                NetworkLink(curve: Curve(a: a, b: b, sag: beside ? 9 : 34), state: pair.state, tint: voice,
                            dimmed: dimmed((pair.a, pair.b, pair.state)), still: reduceMotion, animated: settled,
                            out: pair.out, back: pair.back)
                    .transition(.opacity)
            }.allowsHitTesting(false).accessibilityHidden(true)
            ForEach(graph.nodes) { node in
                let spot = spots[node.id] ?? .zero
                // The circle, not the whole label, sits on the link.
                let shift: CGFloat = node.kind == .relay ? 0 : node.kind == .ai || node.kind == .agent ? -9.5 : 9.5
                label(node).fixedSize().transition(.scale(scale: 0.3).combined(with: .opacity))
                    .position(x: spot.x, y: spot.y + shift)
            }
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            GeometryReader { geo in picture(geo.size) }
                .frame(height: height)
                .background { field }
                .animation(reduceMotion ? nil : .spring(duration: 0.55, bounce: 0.22), value: graph)
            details.font(.callout)
        }
        .onAppear { settled = true }
        .accessibilityElement(children: .contain).accessibilityLabel("작업 연결망")
    }
}
