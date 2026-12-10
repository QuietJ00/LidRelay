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

// Keep every popup flush with its column even when selected titles have different lengths.
private struct PipelinePopup: NSViewRepresentable {
    let title: String
    @Binding var choice: String
    let items: [(String, String)]
    @Environment(\.isEnabled) private var enabled

    init(_ title: String, _ choice: Binding<String>, _ items: [(String, String)]) {
        self.title = title
        self._choice = choice
        self.items = items
    }

    final class Coordinator: NSObject {
        var selection: Binding<String>
        init(_ binding: Binding<String>) { selection = binding }
        @objc func changed(_ sender: NSPopUpButton) {
            if let id = sender.selectedItem?.representedObject as? String { selection.wrappedValue = id }
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator($choice) }

    func makeNSView(context: Context) -> NSPopUpButton {
        let button = NSPopUpButton(frame: .zero, pullsDown: false)
        button.target = context.coordinator
        button.action = #selector(Coordinator.changed(_:))
        button.setContentHuggingPriority(.defaultLow, for: .horizontal)
        button.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        button.cell?.lineBreakMode = .byTruncatingMiddle
        return button
    }

    func updateNSView(_ button: NSPopUpButton, context: Context) {
        context.coordinator.selection = $choice
        if button.itemArray.compactMap({ $0.representedObject as? String }) != items.map({ $0.0 }) {
            button.removeAllItems()
            for (id, name) in items {
                button.addItem(withTitle: name)
                button.lastItem?.representedObject = id
            }
        }
        if let index = items.firstIndex(where: { $0.0 == choice }) { button.selectItem(at: index) }
        button.isEnabled = enabled
        button.setAccessibilityLabel(title)
        button.toolTip = button.titleOfSelectedItem
    }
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
    typealias Catalog = [String: [String: [String]]]
    @PanelState private var catalog: Catalog = [:]
    @PanelState private var reading = false
    @PanelState private var expanded: Int?
    @PanelState private var busy = false
    @PanelState private var message = ""
    private let stages = ["계획", "구현", "독립 검토", "최종 판단"]
    private let providers: [(String, String, Rows)] = [
        ("CLAUDE", "Claude Code", \.CLAUDE), ("CODEX", "Codex", \.CODEX),
        ("ANTIGRAVITY", "Antigravity", \.ANTIGRAVITY)
    ]
    private let efforts = ["minimal", "low", "medium", "high", "xhigh", "max"]

    private func primary(_ stage: Int) -> Binding<String> {
        let selected = profile
        return Binding(get: { current[selected]?.providers[stage] ?? "AUTO" }, set: { value in
            current[selected]?.providers[stage] = value
            message = ""
        })
    }

    private func models(_ key: String, _ path: Rows) -> [String] {
        let aliases = key == "CLAUDE" ? ["opus", "sonnet", "haiku", "fable"] : []
        let stored = (Array(saved.values) + Array(current.values)).flatMap { $0[keyPath: path].map { $0[0] } }
        let ids = Set(stored + (catalog[key]?.keys.sorted() ?? [])).subtracting(aliases + ["default"])
        return ["default"] + aliases + ids.sorted()
    }

    private func levels(_ key: String, _ id: String) -> [String] {
        if let known = catalog[key]?[id], !known.isEmpty { return known }
        if key == "ANTIGRAVITY", let suffix = id.split(separator: "-").last,
           efforts.contains(String(suffix)) { return [String(suffix)] }
        return Array(efforts.dropFirst())
    }

    private func setting(_ key: String, _ rows: Rows, _ stage: Int, _ index: Int) -> Binding<String> {
        let selected = profile
        return Binding(get: {
            current[selected]?[keyPath: rows][stage][index] ?? (index == 0 ? "default" : "medium")
        }, set: { value in
            guard var data = current[selected] else { return }
            data[keyPath: rows][stage][index] = value
            if index == 0 {
                let allowed = levels(key, value)
                if !allowed.contains(data[keyPath: rows][stage][1]) {
                    data[keyPath: rows][stage][1] = allowed.contains("medium") ? "medium" : allowed[0]
                }
            }
            current[selected] = data
            message = ""
        })
    }

    private func readCatalog() async {
        guard !reading else { return }
        reading = true
        defer { reading = false }
        let data = await Task.detached { fetch("models", body: Data(#"{"catalog":true}"#.utf8)).0 }.value
        if let data, let result = try? JSONDecoder().decode([String: Catalog].self, from: data),
           let rows = result["catalog"] {
            for (key, models) in rows where !models.isEmpty { catalog[key] = models }
        }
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

    private func modelFields(_ key: String, _ label: String, _ path: Rows, _ stage: Int) -> some View {
        let model = setting(key, path, stage, 0)
        let effort = setting(key, path, stage, 1)
        let allowed = levels(key, model.wrappedValue)
        let values = allowed.contains(effort.wrappedValue) ? allowed : allowed + [effort.wrappedValue]
        let context = stages[stage] + " " + label
        return HStack(spacing: 10) {
            PipelinePopup(context + " 모델", model, models(key, path).map {
                ($0, $0 == "default" ? "CLI 기본 모델" : $0)
            }).frame(width: 246)
            PipelinePopup(context + " 추론 강도", effort, values.map { ($0, $0) })
                .frame(width: 88).disabled(values.count == 1)
        }
    }

    private var orderMenu: some View {
        let orders = [[0,1,2], [0,2,1], [1,0,2], [1,2,0], [2,0,1], [2,1,0]]
        let names = ["Claude", "Codex", "Gemini"]
        return Menu("순서 변경") {
            Text("계획 → 구현 → 독립 검토")
            ForEach(orders, id: \.self) { order in
                let ids = order.map { providers[$0].0 }
                let title = order.map { names[$0] }.joined(separator: " → ")
                Button {
                    for i in ids.indices { primary(i).wrappedValue = ids[i] }
                } label: {
                    if current[profile]?.providers.prefix(3).elementsEqual(ids) == true {
                        Label(title, systemImage: "checkmark")
                    } else { Text(title) }
                }
            }
            Divider()
            Button("세 단계 자동 선택") { for i in 0..<3 { primary(i).wrappedValue = "AUTO" } }
        }.fixedSize().disabled(current.isEmpty)
    }

    private func stageRow(_ stage: Int) -> some View {
        let selection = primary(stage)
        let selected = selection.wrappedValue
        let showing = Binding(get: { expanded == stage }, set: { if !$0 { expanded = nil } })
        return HStack(spacing: 10) {
            HStack(spacing: 7) {
                Text(String(stage + 1)).foregroundStyle(.secondary).monospacedDigit()
                Text(stages[stage])
            }.frame(width: 88, alignment: .leading)
            PipelinePopup(stages[stage] + " 담당 AI", selection,
                          [("AUTO", "자동")] + providers.map { ($0.0, $0.1) }).frame(width: 134)
            if let p = providers.first(where: { $0.0 == selected }) {
                modelFields(p.0, p.1, p.2, stage)
            }
            Button { expanded = stage } label: {
                if selected == "AUTO" {
                    HStack(spacing: 6) {
                        Text("제공자별 모델 및 강도")
                        Image(systemName: "chevron.right").font(.caption)
                    }.foregroundStyle(.secondary).frame(width: 378, height: 24, alignment: .leading)
                        .contentShape(Rectangle())
                } else {
                    Image(systemName: "ellipsis").frame(width: 24, height: 24).contentShape(Rectangle())
                }
            }.buttonStyle(.plain).help(stages[stage] + " · 대체 AI 포함 전체 모델 설정")
            .popover(isPresented: showing, arrowEdge: .trailing) {
                VStack(alignment: .leading, spacing: 12) {
                    Text(stages[stage] + " · 제공자별 모델").font(.headline)
                    ForEach(providers, id: \.0) { key, label, path in
                        HStack(spacing: 10) {
                            HStack(spacing: 6) { BrandMark(key: key); Text(label) }
                                .frame(width: 116, alignment: .leading)
                            modelFields(key, label, path, stage)
                        }
                    }
                    Text("자동 선택과 사용량 소진 시에도 이 설정을 사용합니다.").font(.callout).foregroundStyle(.secondary)
                }.padding(16)
            }
        }.frame(height: 30).disabled(current.isEmpty)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("작업 파이프라인").font(.headline)
                orderMenu
                Spacer()
                Picker("프로필", selection: $profile) {
                    Text("Eco").tag("economy")
                    Text("Balance").tag("balanced")
                    Text("Deep").tag("deep")
                }.pickerStyle(.segmented).labelsHidden().frame(width: 224)
            }
            Divider()
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 10) {
                    Text("단계").frame(width: 88, alignment: .leading)
                    Text("담당 AI").frame(width: 134, alignment: .leading)
                    Text("모델").frame(width: 246, alignment: .leading)
                    Text(current[profile]?.providers.allSatisfy { $0 == "AUTO" } == true ? "" : "추론 강도").frame(width: 88, alignment: .leading)
                }.font(.caption).foregroundStyle(.secondary)
                ForEach(stages.indices, id: \.self) { stage in stageRow(stage) }
            }
            Text("Gemini는 Antigravity로 실행합니다. 코드를 작성한 AI는 독립 검토에서 제외됩니다.")
                .font(.callout).foregroundStyle(.secondary)
            Divider()
            HStack {
                if busy || reading { ProgressView().controlSize(.small) }
                Text(!message.isEmpty ? message : reading ? "모델 목록 조회 중…" :
                     (catalog["CODEX"] == nil || catalog["ANTIGRAVITY"] == nil ? "일부 목록을 불러오지 못해 기본값과 저장된 모델을 표시합니다." : ""))
                    .font(.callout).foregroundStyle(.secondary).lineLimit(2)
                Spacer()
                Button("다시 불러오기") { Task { await load(); await readCatalog() } }
                Button("저장") { Task { await load(save: true) } }
                    .keyboardShortcut(.defaultAction).disabled(current == saved || !valid(current))
            }
        }
        .padding(20).frame(width: 670).disabled(busy)
        .task { if current == saved { await load() }; await readCatalog() }
    }
}
