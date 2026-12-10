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

private struct PipelineProfile: Codable, Equatable {
    var providers: [String]
    var CLAUDE, CODEX, ANTIGRAVITY: [[String]]
}

private struct ModelEditor: View {
    typealias Profiles = [String: PipelineProfile]
    typealias Rows = WritableKeyPath<PipelineProfile, [[String]]>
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
    private let stages = ["계획", "구현", "독립 검토", "최종 판단"]
    private let providers: [(String, String, Rows)] = [
        ("CLAUDE", "Claude Code", \.CLAUDE), ("CODEX", "Codex", \.CODEX),
        ("ANTIGRAVITY", "Antigravity", \.ANTIGRAVITY)
    ]
    private let efforts = ["minimal", "low", "medium", "high", "xhigh", "max"]

    private var primary: Binding<String> {
        let selected = profile, stage = phase
        return Binding(get: { current[selected]?.providers[stage] ?? "AUTO" }, set: { value in
            current[selected]?.providers[stage] = value
            message = ""
        })
    }

    private func setting(_ rows: Rows, _ index: Int) -> Binding<String> {
        let selected = profile, stage = phase
        return Binding(get: {
            current[selected]?[keyPath: rows][stage][index] ?? ""
        }, set: { value in
            current[selected]?[keyPath: rows][stage][index] = value
            message = ""
        })
    }

    private func valid(_ profiles: Profiles) -> Bool {
        ["economy", "balanced", "deep"].allSatisfy { key in
            guard let p = profiles[key], p.providers.count == 4,
                  p.providers.allSatisfy({ (["AUTO"] + providers.map(\.0)).contains($0) }) else { return false }
            return providers.allSatisfy { _, _, path in
                let rows = p[keyPath: path]
                return rows.count == 4 && rows.allSatisfy {
                    $0.count == 2 && efforts.contains($0[1]) &&
                    $0[0].range(of: #"\A[A-Za-z0-9][A-Za-z0-9._-]{0,63}\z"#, options: .regularExpression) != nil
                }
            }
        }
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
            guard let profiles = reply.profiles, valid(profiles) else { message = "모델 설정 형식을 확인하세요."; return }
            current = profiles
            saved = profiles
            message = save ? "새 작업부터 적용됩니다." : ""
        } catch { message = "실행 Mac의 실행기를 업데이트하고 다시 불러오세요." }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("작업 파이프라인").font(.headline)
                Spacer()
                Picker("프로필", selection: $profile) {
                    Text("Eco").tag("economy")
                    Text("Balance").tag("balanced")
                    Text("Deep").tag("deep")
                }.pickerStyle(.segmented).labelsHidden().frame(width: 238)
            }
            Divider()
            HStack(alignment: .top, spacing: 18) {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(stages.indices, id: \.self) { index in
                        let key = current[profile]?.providers[index] ?? "AUTO"
                        Button {
                            phase = index
                        } label: {
                            HStack(spacing: 8) {
                                if key == "AUTO" {
                                    Image(systemName: "arrow.triangle.branch").frame(width: 16)
                                } else { BrandMark(key: key) }
                                Text(stages[index])
                                Spacer(minLength: 0)
                            }
                            .padding(.horizontal, 9).frame(width: 112, height: 32)
                            .background(phase == index ? Color.primary.opacity(0.1) : .clear, in: RoundedRectangle(cornerRadius: 7))
                            .contentShape(Rectangle())
                        }.buttonStyle(.plain)
                        .accessibilityLabel(stages[index] + " · " + (key == "AUTO" ? "자동" : key))
                        .accessibilityAddTraits(phase == index ? .isSelected : [])
                    }
                }
                VStack(alignment: .leading, spacing: 10) {
                    Picker("우선 AI", selection: primary) {
                        Text("자동").tag("AUTO")
                        ForEach(providers, id: \.0) { key, label, _ in Text(label).tag(key) }
                    }.frame(width: 212, alignment: .leading)
                    Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 8) {
                        GridRow {
                            Text("제공자")
                            Text("모델 ID")
                            Text("추론 강도")
                        }.font(.caption).foregroundStyle(.secondary)
                        ForEach(providers, id: \.0) { key, label, path in
                            GridRow {
                                HStack(spacing: 6) {
                                    BrandMark(key: key)
                                    Text(label).fontWeight(primary.wrappedValue == key ? .semibold : .regular)
                                }.frame(width: 114, alignment: .leading)
                                TextField("default", text: setting(path, 0)).frame(width: 202)
                                    .accessibilityLabel(label + " 모델 ID")
                                Picker(label + " 추론 강도", selection: setting(path, 1)) {
                                    ForEach(efforts, id: \.self) { Text($0).tag($0) }
                                }.labelsHidden().frame(width: 96)
                            }
                        }
                    }
                }
            }.disabled(current.isEmpty)
            Text(phase == 2 ? "코드를 작성한 AI는 독립 검토에서 제외됩니다. 다른 AI가 없으면 검토가 미완료로 남습니다." :
                 "선택한 AI를 먼저 사용하고, 사용할 수 없으면 다른 제공자를 시도합니다. default는 CLI 기본 모델입니다.")
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true).frame(height: 36, alignment: .topLeading)
            Divider()
            HStack {
                if busy { ProgressView().controlSize(.small) }
                Text(!current.isEmpty && !valid(current) ? "모델 ID를 확인하세요. 기본값은 default입니다." : message)
                    .font(.callout).foregroundStyle(.secondary).lineLimit(2)
                Spacer()
                Button("다시 불러오기") { Task { await load() } }
                Button("저장") { Task { await load(save: true) } }
                    .keyboardShortcut(.defaultAction).disabled(current == saved || !valid(current))
            }
        }
        .padding(20).frame(width: 636).disabled(busy)
        .task { if current == saved { await load() } }
    }
}
