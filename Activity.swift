import SwiftUI
import UserNotifications

struct RunEvent: Equatable, Decodable {
    let title: String, detail: String, state: String, time: String
    var ended: String? = nil
    private static let clock = ISO8601DateFormatter()
    var timestamp: Date? { Self.clock.date(from: time) }
    static func date(_ text: String?) -> Date? { text.flatMap { clock.date(from: $0) } }
    var displayDetail: String {
        guard title == "작업 분배" else { return detail }
        return detail.components(separatedBy: " · ").map { tr($0) }.joined(separator: " · ")
    }
    var symbol: String {
        if title == "작업 분배" && state != "running" { return "person.2" }
        if title == "시각 검토" && state == "ok" { return "viewfinder" }
        if title == "결과 비교" { return "arrow.left.arrow.right" }
        switch state {
        case "running": return "circle.dotted"
        case "ok", "passed": return "checkmark"
        case "failed", "interrupted", "quota": return "exclamationmark.triangle"
        default: return "minus"
        }
    }
}

struct ActivityList: View {
    let events: [RunEvent]
    let current: String?
    @PanelState private var expanded = false
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Button {
                expanded.toggle()
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: expanded ? "chevron.down" : "chevron.right").font(
                        .system(size: 9, weight: .medium)
                    ).frame(width: 12)
                    Text(current.flatMap { $0.isEmpty ? nil : tr($0) } ?? tr("작업 과정")).lineLimit(1)
                    Text("\(events.count)건").monospacedDigit().foregroundStyle(.tertiary)
                }.frame(height: 21).contentShape(Rectangle())
            }.buttonStyle(.plain)
            if expanded {
                if !AgentTrace.lanes(events).isEmpty { AgentTrace(events:events,live:current != nil) }
                ForEach(events.indices, id: \.self) { i in
                    let item = events[i]
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Image(systemName: item.symbol).frame(width: 14).foregroundStyle(
                            item.state == "running" ? Look.accent : .secondary)
                        VStack(alignment: .leading, spacing: 3) {
                            HStack {
                                Text(tr(item.title)).fontWeight(.medium).foregroundStyle(.primary)
                                Spacer(minLength: 3)
                                if let date = item.timestamp {
                                    Text(date, style: .time).monospacedDigit().font(.caption)
                                }
                            }
                            if !item.detail.isEmpty {
                                Text(item.displayDetail).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                            }
                        }
                    }
                }
            }
        }.font(.system(size: 12)).foregroundStyle(.secondary)
    }
}

struct WaitingItem: Decodable, Identifiable, Equatable {
    let id: String, text: String, mode: String, state: String
    let error: String?
}

struct QueueBar: View {
    @ObservedObject var model: Studio
    @Binding var immediate: Bool
    @PanelState private var inspect = false
    var body: some View {
        HStack(spacing: 8) {
            if model.current?.stopped == true {
                // Nothing starts behind a stopped task. Say so, or the queue only seems stuck.
                if !model.queue.isEmpty {
                    Text("작업이 멈춰 대기 중 · 재개하면 이어집니다").lineLimit(1).foregroundStyle(.orange)
                        .help("작업이 멈춰 대기 중 · 재개하면 이어집니다")
                }
            } else if model.current?.finished == true {
                Text("후속 작업").foregroundStyle(.secondary)
            } else {
                Menu {
                    Button("다음 AI 단계에 반영") { immediate = true }
                    Button("완료 후 별도 실행") { immediate = false }
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: immediate ? "arrow.turn.down.right" : "clock")
                        Text(immediate ? "다음 단계에 반영" : "완료 후 실행")
                        Image(systemName: "chevron.down").font(.system(size: 9))
                    }
                }.menuStyle(.button).menuIndicator(.hidden).buttonStyle(.plain).fixedSize()
                    .help("다음 AI 호출이 없으면 완료 후 이어서 실행합니다. 승인이나 사용자 확인이 필요한 경우 대기합니다.")
            }
            Spacer()
            Button {
                inspect = true
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "list.bullet")
                    Text(model.queue.contains { $0.state == "error" } ? tr("접수 확인") : String(format: tr("대기 %d개"), model.queue.count))
                }
            }.buttonStyle(.plain).disabled(model.queue.isEmpty)
                .popover(isPresented: $inspect) {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 12) {
                            ForEach(model.queue) { item in
                                HStack(alignment: .top) {
                                    VStack(alignment: .leading, spacing: 4) {
                                        Text(
                                            item.state == "sending"
                                                ? "접수 중" : item.mode == "steer" ? "다음 단계에 반영" : "완료 후 실행"
                                        ).font(.caption).foregroundStyle(.secondary)
                                        Text(item.text).lineLimit(4).textSelection(.enabled).help(item.text)
                                        if let error = item.error { Text(tr(error)).foregroundStyle(.orange) }
                                    }
                                    Spacer(minLength: 5)
                                    Button {
                                        NSPasteboard.general.clearContents()
                                        NSPasteboard.general.setString(item.text, forType: .string)
                                    } label: {
                                        Image(systemName: "doc.on.doc").frame(width: 22, height: 23)
                                    }.buttonStyle(.plain).named("요청 복사")
                                    Button {
                                        model.cancelItem(item)
                                    } label: {
                                        Image(systemName: "xmark").frame(width: 24, height: 24)
                                    }.buttonStyle(.plain).named("대기열에서 제거").disabled(item.state == "sending")
                                }
                            }
                        }.padding(15)
                    }.frame(width: 310, height: min(340, CGFloat(model.queue.count) * 96 + 16))
                }.onChange(of: model.queue.isEmpty) { _, v in if v { inspect = false } }
        }.font(.system(size: 12, weight: .medium)).foregroundStyle(.secondary).frame(height: 30)
    }
}

final class JobAlerts: NSObject, UNUserNotificationCenterDelegate {
    static let shared = JobAlerts()
    private var previous: [String: String]?
    private var lastOnline: Bool?
    private var low = Set<String>()
    private var trackedUsage = false
    static func notice(_ status: String) -> String? {
        switch status {
        case "verified", "agent_done", "ai_reviewed": return "작업 완료"
        case "awaiting_action", "needs_user", "review_incomplete", "review_required": return "확인 필요"
        case "tests_failed", "needs_fix", "failed", "interrupted", "agent_denied": return "작업 중단 또는 검증 실패"
        case "paused_quota", "waiting_reset": return "사용량 대기"
        default: return nil
        }
    }
    func enable(_ yes: Bool) {
        let d = UserDefaults.standard
        if !yes {
            d.set(false, forKey: "jobAlerts")
            return
        }
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { ok, _ in
            DispatchQueue.main.async {
                d.set(ok, forKey: "jobAlerts")
                if !ok, let link = URL(string: "x-apple.systempreferences:com.apple.Notifications-Settings.extension")
                {
                    NSWorkspace.shared.open(link)
                }
            }
        }
    }
    private func post(_ title: String, _ body: String, id: String? = nil) {
        guard UserDefaults.standard.bool(forKey: "jobAlerts") else { return }
        let c = UNMutableNotificationContent()
        c.title = tr(title)
        c.body = tr(body)
        c.sound = .default
        if let id { c.userInfo = ["run": id] }
        UNUserNotificationCenter.current().add(
            UNNotificationRequest(identifier: id ?? UUID().uuidString, content: c, trigger: nil))
    }
    func update(_ store: Store) {
        let online = store.errors["jobs"] == nil
        if lastOnline == false && online { post(String(format: tr("%@ 연결 복구"), tr(Endpoint.hostLabel)), "작업 목록을 다시 불러왔습니다.") }
        lastOnline = online
        if online, store.last["jobs"] != nil {
            let old = previous
            previous = Dictionary(store.jobs.map { ($0.id, $0.status) }, uniquingKeysWith: { a, _ in a })
            if let old {
                for j in store.jobs where j.archived != true && old[j.id] != j.status {
                    if let title = Self.notice(j.status) {
                        let delivered = ["답변 완료", "파일 생성 완료", "초안 제공", "부분 답변"].contains(j.label)
                        post(tr(delivered ? j.label : title), delivered ? j.name : j.name + " · " + tr(j.label), id: j.id)
                    } else if j.status == "running", ["waiting_reset", "paused_quota"].contains(old[j.id] ?? "") {
                        post("작업 재개", j.name, id: j.id)
                    }
                }
            }
        }
        if store.last["usage"] != nil, store.errors["usage"] == nil {
            for key in store.enabled {
                guard let p = store.primaryUsage(key)?.remaining else { continue }
                if p > 10 {
                    low.remove(key)
                } else if low.insert(key).inserted && trackedUsage {
                    post("사용량 부족", key + " · " + pct(p) + tr(" 남음"))
                }
            }
            trackedUsage = true
        }
    }
    func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
        withCompletionHandler completion: @escaping (UNNotificationPresentationOptions) -> Void
    ) { completion([.banner, .sound]) }
    func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
        withCompletionHandler completion: @escaping () -> Void
    ) {
        let id = response.notification.request.content.userInfo["run"] as? String
        DispatchQueue.main.async {
            NotificationCenter.default.post(name: .init("LidRelay.openAlert"), object: id)
            completion()
        }
    }
}

// Every segment corresponds to a reported event. Missing stages stay missing.
struct AgentTrace: View {
    let events: [RunEvent]
    let live: Bool
    static func key(_ e: RunEvent) -> String? {
        switch e.title {
        case "Claude": return "CLAUDE"
        case "Codex": return "CODEX"
        case "Antigravity": return "ANTIGRAVITY"
        case "작업 분배": return nil
        default: return e.detail.components(separatedBy:" · ").first { SoloChoice.keys.contains($0) }
        }
    }
    static func lanes(_ events: [RunEvent]) -> [String] {
        var result = [String]()
        for event in events {
            if let k = key(event), !result.contains(k) { result.append(k) }
        }
        return result
    }
    func color(_ event: RunEvent) -> Color {
        switch event.state {
        case "running": return live ? Look.accent : .secondary
        case "failed","interrupted","quota","timeout","invalid": return .orange
        case "ok","passed": return Look.done
        default: return .secondary
        }
    }
    var body: some View {
        let steps = events.filter { Self.key($0) != nil }
        VStack(spacing:7) {
            ForEach(Self.lanes(steps),id:\.self) { key in
                let mine = steps.filter { Self.key($0) == key }
                let running = live && mine.contains { $0.state == "running" }
                HStack(spacing:7) {
                    BrandMark(key:key == "ANTIGRAVITY" ? "GEMINI" : key)
                    Text(SoloChoice.label(key)).lineLimit(1).frame(width:52,alignment:.leading)
                    HStack(spacing:2) {
                        ForEach(steps.indices,id:\.self) { i in
                            let e = steps[i]
                            Capsule().fill(Self.key(e) == key ? color(e) : Color.secondary.opacity(0.12))
                                .frame(maxWidth:.infinity).frame(height:6)
                                .help(tr(e.title) + " · " + e.displayDetail)
                        }
                    }
                    if running { ProgressView().controlSize(.mini).frame(width:16) }
                    else if let last = mine.last {
                        Image(systemName:last.state == "running" ? "pause" : last.symbol)
                            .foregroundStyle(color(last)).frame(width:16)
                    }
                }.frame(height:18).accessibilityElement(children:.ignore)
                    .accessibilityLabel(SoloChoice.label(key) + " · " + (running ? tr("실행 중") : tr(mine.last?.title ?? "")))
            }
        }.font(.caption)
    }
}
