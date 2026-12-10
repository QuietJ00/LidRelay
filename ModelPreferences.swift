import AppKit
import SwiftUI

@MainActor
final class ModelPreferences {
    static let shared = ModelPreferences()
    private var window: NSWindow?

    func show() {
        if window == nil {
            let panel = NSWindow(contentViewController: NSHostingController(rootView: ModelEditor()))
            panel.title = "모델 설정"
            panel.styleMask = [.titled, .closable]
            panel.isReleasedWhenClosed = false
            panel.center()
            window = panel
        }
        NSApp.activate(ignoringOtherApps: true)
        window?.makeKeyAndOrderFront(nil)
    }
}

private struct ModelEditor: View {
    typealias Profiles = [String: [String: [[String]]]]
    struct Reply: Decodable {
        let profiles: Profiles?
        let error: String?
    }
    @PanelState private var current: Profiles = [:]
    @PanelState private var saved: Profiles = [:]
    @PanelState private var profile = "balanced"
    @PanelState private var phase = 0
    @PanelState private var busy = false
    @PanelState private var message = ""
    private let stages = ["계획", "구현", "검토", "최종 판단"]
    private let providers = [("CLAUDE", "Claude Code"), ("CODEX", "Codex"), ("ANTIGRAVITY", "Antigravity")]

    private func setting(_ key: String, _ index: Int) -> Binding<String> {
        let selected = profile, stage = phase
        return Binding(get: {
            current[selected]?[key]?[stage][index] ?? ""
        }, set: { value in
            current[selected]?[key]?[stage][index] = value
        })
    }

    private func load(save: Bool = false) async {
        guard !busy else { return }
        busy = true
        defer { busy = false }
        let packet = save ? ["before": saved, "after": current] : [:]
        do {
            let payload = try JSONEncoder().encode(packet)
            let (result, problem) = await Task.detached { fetch("models", body: payload) }.value
            guard let result else { message = problem ?? "설정을 불러오지 못했습니다."; return }
            let reply = try JSONDecoder().decode(Reply.self, from: result)
            if let error = reply.error { message = error; return }
            guard let profiles = reply.profiles, ["economy","balanced","deep"].allSatisfy({ name in
                providers.allSatisfy { provider, _ in
                    guard let rows = profiles[name]?[provider] else { return false }
                    return rows.count == 4 && rows.allSatisfy { $0.count == 2 }
                }
            }) else { message = "모델 설정 형식을 확인하세요."; return }
            current = profiles
            saved = profiles
            message = save ? "새 작업부터 적용됩니다." : ""
        } catch { message = "모델 설정을 확인하세요." }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Picker("프로필", selection: $profile) {
                Text("Eco").tag("economy")
                Text("Balance").tag("balanced")
                Text("Deep").tag("deep")
            }.pickerStyle(.segmented).labelsHidden()
            Picker("단계", selection: $phase) {
                ForEach(stages.indices, id: \.self) { Text(stages[$0]).tag($0) }
            }.fixedSize()
            Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 10) {
                ForEach(providers, id: \.0) { key, label in
                    GridRow {
                        Label { Text(label) } icon: { BrandMark(key: key) }
                        TextField("모델 ID", text: setting(key, 0)).frame(width: 192)
                        Picker("추론 강도", selection: setting(key, 1)) {
                            ForEach(["minimal","low","medium","high","xhigh","max"], id: \.self) { Text($0) }
                        }.labelsHidden().frame(width: 94)
                    }
                }
            }.disabled(current.isEmpty)
            Text("default는 각 CLI의 기본 모델입니다. 계정에서 지원하는 모델 ID와 강도를 입력하세요.")
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            Divider()
            HStack {
                if busy { ProgressView().controlSize(.small) }
                Text(message).font(.callout).foregroundStyle(.secondary)
                Spacer()
                Button("다시 불러오기") { Task { await load() } }
                Button("저장") { Task { await load(save: true) } }
                    .keyboardShortcut(.defaultAction).disabled(current == saved)
            }
        }
        .padding(20).frame(width: 498).disabled(busy)
        .task { await load() }
    }
}
