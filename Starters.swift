import SwiftUI

/// Example requests for an empty new task. They fill the draft and send nothing.
struct StarterRequests: View {
    @ObservedObject var draft: Studio.Draft
    @PanelState private var hovered: Int?
    static let items = [
        ("발표 자료", "rectangle.on.rectangle", "첨부한 자료로 발표 자료를 5장 만들어 주세요. 표지와 핵심 요약을 포함해 주세요."),
        ("표와 그래프", "chart.bar", "첨부한 데이터를 표와 그래프로 정리하고 눈에 띄는 변화를 설명해 주세요."),
        ("코드 수정", "chevron.left.forwardslash.chevron.right", "첨부한 프로젝트에서 다음 오류를 찾아 고치고 테스트해 주세요: "),
        ("자료 조사", "text.magnifyingglass", "/research 다음 주제를 조사하고 출처와 함께 정리해 주세요: "),
    ]
    var body: some View {
        if !draft.hasContent && draft.pending == nil {
            HStack(spacing: 8) {
                ForEach(Self.items.indices, id: \.self) { i in
                    let item = Self.items[i], lit = hovered == i
                    Button { draft.text = tr(item.2) } label: {
                        Label(tr(item.0), systemImage: item.1).lineLimit(1)
                            .foregroundStyle(lit ? Look.accent : .secondary)
                            .padding(.horizontal, 12).frame(height: 30)
                            .background(lit ? Look.accent.opacity(0.1) : Look.raised.opacity(0.7), in: Capsule())
                            .overlay(Capsule().strokeBorder(lit ? Look.accent.opacity(0.5) : Look.line))
                            .contentShape(Capsule())
                    }.buttonStyle(SoftPress()).help(tr(item.2))
                        .onHover { inside in if inside { hovered = i } else if hovered == i { hovered = nil } }
                        .modifier(Entrance(delay: 0.08 + Double(i) * 0.05))
                }
            }.font(.system(size: 12)).animation(.easeOut(duration: 0.16), value: hovered)
        }
    }
}

/// What a running task is doing now. The number of remaining steps is not known, so none is shown.
struct RunProgress: View {
    let phase: String?
    let provider: String?
    let start: Date?
    let events: [RunEvent]
    let waiting: Bool
    let open: Bool

    static func clock(_ seconds: TimeInterval) -> String {
        let n = max(0, Int(seconds))
        return n < 3600 ? String(format: "%d:%02d", n / 60, n % 60) : String(format: "%d:%02d:%02d", n / 3600, n / 60 % 60, n % 60)
    }
    private var step: Date? { events.last { $0.state == "running" }?.timestamp }
    private var finished: [RunEvent] { events.filter { $0.state != "running" } }

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack(spacing: 8) {
                if waiting {
                    Image(systemName: "clock").frame(width: 16)
                } else {
                    ProgressView().controlSize(.small).frame(width: 16)
                }
                Text(tr(phase ?? "작업 현황")).fontWeight(.medium).foregroundStyle(.primary).lineLimit(1)
                if let provider { Text(SoloChoice.label(provider)).lineLimit(1) }
                Spacer(minLength: 6)
                TimelineView(.periodic(from: .now, by: 1)) { now in
                    HStack(spacing: 10) {
                        if let step, !waiting { Text(tr("이 단계") + " " + Self.clock(now.date.timeIntervalSince(step))) }
                        if let start { Text(tr("경과") + " " + Self.clock(now.date.timeIntervalSince(start))) }
                    }.monospacedDigit().font(.caption)
                }.accessibilityHidden(true)
                Image(systemName: open ? "chevron.down" : "chevron.right").font(.caption)
            }
            if !open && !AgentTrace.lanes(events).isEmpty {
                AgentTrace(events:events, live:!waiting)
            } else if let last = finished.last {
                HStack(spacing: 6) {
                    Image(systemName: last.symbol).frame(width: 16)
                    Text(String(format: tr("완료한 단계 %d개 · 최근: %@"), finished.count, tr(last.title))).lineLimit(1)
                }.font(.caption)
            }
        }.font(.callout).foregroundStyle(.secondary).padding(.horizontal, 12).padding(.vertical, 10)
            .background(Look.raised.opacity(0.8), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            .overlay(RunningEdge(on: !waiting, radius: 12)).contentShape(Rectangle())
    }
}
