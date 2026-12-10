import AppKit
import ServiceManagement
import SwiftUI

private struct JobLine: View {
    let job: Job, open: () -> Void
    var symbol: String {
        if job.label == "사용자 승인 완료" { return "checkmark" }
        switch job.status {
        case "running": return "circle.fill"
        case "queued": return "circle.dashed"
        case "waiting_reset": return "clock"
        case "verified", "agent_done": return "checkmark"
        case "awaiting_action": return "hand.raised"
        case "ai_reviewed": return "checkmark.circle"
        case "review_incomplete": return "person.crop.circle.badge.questionmark"
        case "tests_failed": return "xmark.circle"
        case "needs_fix": return "wrench"
        default: return "exclamationmark.circle"
        }
    }
    var tone: Color {
        if job.label == "사용자 승인 완료" { return .secondary }
        switch job.status {
        case "verified", "agent_done": return .green
        case "ai_reviewed": return .blue
        case "tests_failed": return .red
        default: return job.active ? .primary : .orange
        }
    }
    var stage: String {
        [job.phase, "\(job.cycle)/\(job.max)차", job.provider ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
    }
    var times: String {
        "시작 " + dayStamp(job.start) + (job.wake.map { " · 재개 " + dayStamp($0) } ?? "")
    }
    var body: some View {
        HStack(alignment: .top, spacing: Col.gap) {
            Button(action: open) {
                HStack(alignment: .top, spacing: Col.gap) {
                    Image(systemName: symbol).font(.system(size: job.status == "running" ? 7 : 10, weight: .semibold))
                        .foregroundStyle(tone).frame(width: Col.mark, height: 16).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text(job.name).font(.system(size: 12, weight: .medium)).lineLimit(1).truncationMode(
                                .middle
                            )
                            .help(job.name)
                            Spacer(minLength: 4)
                            Text(job.label).font(.system(size: 11)).foregroundStyle(tone).lineLimit(1)
                                .frame(maxWidth: 110, alignment: .trailing).layoutPriority(1).help(job.label)
                        }.frame(height: 16)
                        if job.active {
                            Text(stage).font(.system(size: 11)).foregroundStyle(.secondary).lineLimit(1)
                                .truncationMode(.tail).help(stage)
                        }
                        Text(job.status == "awaiting_action" ? "클릭하여 요청 확인" : times)
                            .font(.system(size: 11)).foregroundStyle(.secondary).lineLimit(1).truncationMode(.tail)
                            .help(times)
                    }.monospacedDigit()
                    Image(systemName: "chevron.right").font(.system(size: 9, weight: .medium)).foregroundStyle(
                        .tertiary
                    ).frame(height: 16)
                }.contentShape(Rectangle())
            }.buttonStyle(.plain).help("프로젝트에서 열기")

        }
    }
}

struct Panel: View {
    @ObservedObject var s: Store

    @PanelState private var login = SMAppService.mainApp.status == .enabled
    @PanelState private var loginError = false
    @AppStorage("installedIcons") private var installedIcons = true

    init(s: Store) { _s = ObservedObject(wrappedValue: s) }

    @AppStorage("jobAlerts") private var alerts = false
    @AppStorage("showSharedPool") private var showSharedPool = true
    private var usageGroups: [Group] {
        s.visibleUsage(shared: showSharedPool)
    }
    private func providerToggle(_ key: String, _ name: String) -> some View {
        Toggle(name, isOn: Binding(get: { s.enabled.contains(key) }, set: { s.setEnabled(key, $0) }))
    }
    var maxPanelHeight: CGFloat { min(660, max(360, (NSScreen.main?.visibleFrame.height ?? 800) - 48)) }
    var ordered: [Job] {
        let pending = s.jobs.filter { $0.status == "awaiting_action" } + s.jobs.filter { $0.active }
        return pending.isEmpty ? Array(s.jobs.filter { $0.archived != true }.prefix(1)) : pending
    }
    func launch(_ id: String? = nil, new: Bool = false) {
        (NSApp.delegate as? AppDelegate)?.popover.performClose(nil)
        Composer.shared.show(s, run: id, new: new)
    }
    var statusText: String { s.problem != nil ? "오프라인" : (s.last.isEmpty ? "연결 중" : "연결됨") }
    var offlineNote: String {
        let parts = [("사용량", "usage"), ("작업", "jobs")].compactMap { name, key -> String? in
            if key == "usage" && s.enabled.isEmpty { return nil }
            return s.last[key].map { name + " " + dayStamp($0.timeIntervalSince1970) }
        }
        return parts.isEmpty ? "아직 조회된 데이터가 없습니다." : "마지막 조회 결과 표시 중 · " + parts.joined(separator: " · ")
    }
    func since(_ m: String) -> String {
        if s.busy.contains(m) { return "갱신 중" }
        return s.last[m].map { dayStamp($0.timeIntervalSince1970) } ?? ""
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: Col.gap) {
                Image(systemName: Endpoint.device).font(.system(size: 12)).frame(width: Col.mark, height: 20)
                    .foregroundStyle(.secondary).accessibilityHidden(true)
                Text(Endpoint.hostLabel).font(.system(size: 13, weight: .semibold))
                Text(statusText).font(.system(size: 11)).foregroundStyle(
                    s.problem != nil ? Color.orange : Color.secondary
                ).lineLimit(1)
                Spacer(minLength: 4)
                if !s.busy.isEmpty { ProgressView().controlSize(.mini).accessibilityLabel(Text("갱신 중")) }
                Button {
                    s.all()
                } label: {
                    Image(systemName: "arrow.clockwise").font(.system(size: 12)).frame(width: 22, height: 22)
                        .contentShape(Rectangle())
                }.keyboardShortcut("r", modifiers: .command).disabled(s.busy.count == 2).help("모두 새로고침 (⌘R)")
                    .accessibilityLabel(Text("모두 새로고침"))
                Menu {
                    Button("모델 설정…") {
                        (NSApp.delegate as? AppDelegate)?.popover.performClose(nil)
                        ModelPreferences.shared.show()
                    }
                    Button("환경 및 앱 설정…") {
                        (NSApp.delegate as? AppDelegate)?.popover.performClose(nil)
                        AppPreferences.shared.show()
                    }
                    Button("스킬 및 도구…") {
                        (NSApp.delegate as? AppDelegate)?.popover.performClose(nil)
                        SkillPreferences.shared.show()
                    }
                    #if !LOCAL_ONLY
                    Button("SSH 호스트 설정…") { DispatchQueue.main.async { Endpoint.configure() } }
                    Divider()
                    #endif
                    Section("사용량 표시") {
                        providerToggle("CLAUDE", "Claude Code")
                        providerToggle("CODEX", "Codex")
                        providerToggle("ANTIGRAVITY", "Antigravity · Gemini")
                        if s.enabled.contains("ANTIGRAVITY") {
                            Toggle("Antigravity · Claude / GPT 추가 표시", isOn: $showSharedPool)
                        }
                    }
                    Divider()
                    Toggle("서비스 로고 표시", isOn: $installedIcons)
                        .onChange(of: installedIcons) { _, _ in s.update() }
                    Toggle("메뉴 막대 간략히 표시", isOn: $s.compact)
                    Toggle("작업 및 사용량 알림", isOn: Binding(get: { alerts }, set: { JobAlerts.shared.enable($0) }))
                    Toggle(
                        "로그인 시 실행",
                        isOn: Binding(
                            get: { login },
                            set: { on in
                                do {
                                    if on {
                                        try SMAppService.mainApp.register()
                                    } else {
                                        try SMAppService.mainApp.unregister()
                                    }
                                    login = SMAppService.mainApp.status == .enabled
                                    loginError = login != on
                                } catch { loginError = true }
                            }))
                    Divider()
                    Button(Endpoint.name + " 종료") { NSApp.terminate(nil) }.keyboardShortcut("q", modifiers: .command)
                } label: {
                    Image(systemName: "gearshape").font(.system(size: 13)).frame(width: 22, height: 22)
                }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().help("설정")
                    .accessibilityLabel(Text("설정")).padding(.trailing, -4)
            }.foregroundStyle(.primary)
            if let problem = s.problem {
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: Col.gap) {
                        Image(systemName: "exclamationmark.triangle").font(.system(size: 11)).foregroundStyle(.orange)
                            .frame(width: Col.mark)
                            .accessibilityHidden(true)
                        Text(problem).font(.system(size: 12, weight: .medium)).lineLimit(1).help(problem)
                        Spacer(minLength: 4)
                        #if !LOCAL_ONLY
                        Button("연결 설정") { DispatchQueue.main.async { Endpoint.configure() } }
                            .buttonStyle(.bordered).controlSize(.small)
                        #endif
                    }
                    Text(offlineNote).font(.system(size: 11)).foregroundStyle(.secondary).lineLimit(2)
                        .padding(.leading, Col.mark + Col.gap).monospacedDigit().help(offlineNote)
                }
            }
            if !s.enabled.isEmpty {
                Divider()
                ViewThatFits(in: .vertical) {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack(spacing: Col.gap) {
                            Text("사용량").fontWeight(.semibold).frame(width: Col.heading, alignment: .leading)
                                .accessibilityAddTraits(.isHeader)
                            Text(since("usage")).foregroundStyle(
                                s.errors["usage"] != nil ? Color.orange : Color.secondary)
                            Spacer(minLength: 0)
                            Text("잔여").frame(width: Col.value, alignment: .trailing).accessibilityHidden(true)
                            Text("초기화").frame(width: Col.reset, alignment: .trailing).accessibilityHidden(true)
                        }.font(.system(size: 11)).foregroundStyle(.secondary).monospacedDigit()
                        if usageGroups.isEmpty {
                            Text("사용량 조회 대기 중").font(.system(size: 12)).foregroundStyle(.secondary)
                        }
                        ForEach(usageGroups, id: \.title) { g in UsageBlock(group: g) }
                    }.fixedSize(horizontal: false, vertical: true)
                    VStack(alignment: .leading, spacing: 4) {
                        ForEach(usageGroups, id: \.title) { g in
                            HStack {
                                BrandMark(key: g.key)
                                Text(g.title).lineLimit(1).truncationMode(.middle)
                                Spacer(minLength: 2)
                                ForEach(["5시간", "주간"], id: \.self) { key in
                                    if let r = g.row(key) {
                                        Text(key + " " + pct(r.remaining)).monospacedDigit().help(resetLabel(r))
                                    }
                                }
                            }.font(.system(size: 11))
                        }
                    }
                }
            }
            Divider()
            HStack(spacing: Col.gap) {
                Text(
                    ordered.first.map { $0.status == "awaiting_action" ? "확인 필요" : ($0.active ? "진행 중" : "최근 작업") }
                        ?? "작업"
                ).fontWeight(.semibold)
                Spacer()
                Button {
                    launch()
                } label: {
                    HStack(alignment: .center, spacing: 6) {
                        Image(systemName: "sidebar.left").frame(width: 16, height: 16)
                        Text("프로젝트").font(.system(size: 11.5, weight: .medium)).lineLimit(1)
                    }.frame(height: 24).contentShape(Rectangle())
                }.foregroundStyle(.primary).help("프로젝트 및 전체 기록")
                Button {
                    launch(new: true)
                } label: {
                    Image(systemName: "square.and.pencil").font(.system(size: 12)).frame(width: 22, height: 24)
                        .contentShape(Rectangle())
                }.foregroundStyle(.primary).help("새 작업 (⌘N)").keyboardShortcut("n")
            }.font(.system(size: 11)).foregroundStyle(.secondary).monospacedDigit().frame(height: 24)
            if s.skipped > 0 { Text("읽을 수 없는 작업 \(s.skipped)건").font(.system(size: 11)).foregroundStyle(.orange) }
            if ordered.isEmpty {
                HStack(spacing: Col.gap) {
                    Image(systemName: "tray").font(.system(size: 11)).frame(width: Col.mark, height: 16)
                        .accessibilityHidden(true)
                    Text(s.last["jobs"] == nil ? "작업 조회 대기 중" : "진행 중인 작업 없음")
                }.font(.system(size: 12)).foregroundStyle(.secondary)
            }
            if !ordered.isEmpty {
                ScrollView(.vertical) {
                    VStack(alignment: .leading, spacing: 10) {
                        ForEach(ordered) { j in
                            JobLine(job: j, open: { launch(j.id) }).frame(height: j.active ? 50 : 34, alignment: .top)
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 2).padding(
                        .trailing, Col.inset)
                }.padding(.trailing, -Col.inset).scrollBounceBehavior(.basedOnSize)
                    .frame(height: CGFloat(ordered.prefix(3).reduce(0) { $0 + ($1.active ? 60 : 44) } - 6))
            }
            if loginError { Text("시스템 설정에서 로그인 항목을 확인하세요.").font(.system(size: 11)).foregroundStyle(.orange) }
        }
        .buttonStyle(.plain).padding(.horizontal, Col.inset).padding(.vertical, 14)
        .frame(width: 356)
        .frame(maxHeight: maxPanelHeight).fixedSize(horizontal: false, vertical: true)
        .onAppear { login = SMAppService.mainApp.status == .enabled }
    }
}
