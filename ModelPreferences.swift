import AppKit
import SwiftUI

private struct PipelineProfile: Codable, Equatable {
    var providers: [String]
    var CLAUDE, CODEX, ANTIGRAVITY: [[String]]
}

// Keep every popup flush with its column even when selected titles have different lengths.
private struct PipelinePopup: NSViewRepresentable {
    let title: String
    @Binding var choice: String
    let items: [(String, String)]
    let hint: String?
    @Environment(\.isEnabled) private var enabled

    init(_ title: String, _ choice: Binding<String>, _ items: [(String, String)], hint: String? = nil) {
        self.title = title
        self._choice = choice
        self.items = items
        self.hint = hint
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
        if button.itemTitles != items.map({ $0.1 }) || button.itemArray.compactMap({ $0.representedObject as? String }) != items.map({ $0.0 }) {
            button.removeAllItems()
            for (id, name) in items {
                let item = NSMenuItem(title: name, action: nil, keyEquivalent: "")
                item.representedObject = id
                button.menu?.addItem(item)
            }
        }
        if let index = items.firstIndex(where: { $0.0 == choice }) { button.selectItem(at: index) }
        button.isEnabled = enabled
        button.setAccessibilityLabel(title)
        button.toolTip = hint ?? button.titleOfSelectedItem
    }
}

struct ModelEditor: View {
    let active: Bool
    private typealias Profiles = [String: PipelineProfile]
    private typealias Rows = WritableKeyPath<PipelineProfile, [[String]]>
    private struct Reply: Decodable {
        let profiles: Profiles?
        let error: String?
    }
    @PanelState private var current: Profiles = [:]
    @PanelState private var saved: Profiles = [:]
    @PanelState private var profile = "balanced"
    typealias Catalog = [String: [String: [String]]]
    @PanelState private var catalog: Catalog = [:]
    @PanelState private var reading = false
    @PanelState private var phase = 0
    @PanelState private var busy = false
    @PanelState private var message = ""
    @PanelState private var teams: CatalogReply?
    @PanelState private var changes: [String: String] = [:]
    @PanelState private var scope = ""
    @PanelState private var advanced = false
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

    // A mixed field is a display value only. Never flatten another field on load or save.
    private func setting(_ key: String, _ rows: Rows, _ stage: Int?, _ index: Int) -> Binding<String> {
        let selected = profile
        return Binding(get: {
            guard let data = current[selected] else { return index == 0 ? "default" : "medium" }
            let pairs = data[keyPath: rows]
            if let stage { return pairs[stage][index] }
            return Set(pairs.map { $0[index] }).count == 1 ? pairs[0][index] : ""
        }, set: { value in
            guard !value.isEmpty, var data = current[selected] else { return }
            for i in data.providers.indices where stage == nil || stage == i {
                data[keyPath: rows][i][index] = value
                if index == 0 {
                    let allowed = levels(key, value)
                    if !allowed.contains(data[keyPath: rows][i][1]) {
                        data[keyPath: rows][i][1] = allowed.contains("medium") ? "medium" : allowed[0]
                    }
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
        message = ""
        var partial = false
        defer {
            if partial {
                message = tr("작업 분배만 저장되었습니다. 모델 설정을 다시 확인하세요.") + " " + tr(message)
            }
        }
        do {
            if !save || !changes.isEmpty {
                var data = Data("{}".utf8)
                if save, let teams {
                    data = try JSONSerialization.data(withJSONObject: [
                        "action": "teams", "revision": teams.revision, "changes": changes
                    ])
                }
                do {
                    let snapshot = try await CatalogReply.read(data)
                    if save && !changes.allSatisfy({ key, mode in
                        snapshot.teamModes?[key] == (mode == "inherit" ? nil : mode)
                    }) { message = "실행기의 협업 설정을 확인하세요."; return }
                    CatalogReply.recent = (Date(), snapshot)
                    teams = snapshot
                    if !snapshot.folders.contains(where: { $0.id == scope }) { scope = "" }
                    changes.removeAll()
                    partial = save
                } catch {
                    if save { message = error.localizedDescription; return }
                    teams = nil
                    changes.removeAll()
                }
            }
            if !save || current != saved {
                let packet = save ? ["before": saved, "after": current] : [:]
                let payload = try JSONEncoder().encode(packet)
                let (result, problem) = await Task.detached { fetch("models", body: payload) }.value
                guard let result else { message = problem ?? "설정을 불러오지 못했습니다."; return }
                let reply = try JSONDecoder().decode(Reply.self, from: result)
                if let error = reply.error { message = error; return }
                guard let profiles = reply.profiles, valid(profiles) else { message = "모델 설정 형식을 확인하세요."; return }
                current = profiles
                saved = profiles
            }
            partial = false
            message = save ? "새 작업부터 적용됩니다." : ""
        } catch { message = "실행 Mac의 실행기를 업데이트하고 다시 불러오세요." }
    }

    private func modelFields(_ key: String, _ label: String, _ path: Rows, _ stage: Int?) -> some View {
        let model = setting(key, path, stage, 0)
        let effort = setting(key, path, stage, 1)
        let ids = stage == nil ? current[profile]?[keyPath: path].map { $0[0] } ?? [] : [model.wrappedValue]
        let common = efforts.filter { level in ids.allSatisfy { levels(key, $0).contains(level) } }
        func hint(_ field: Int) -> String? {
            guard stage == nil, let pairs = current[profile]?[keyPath: path],
                  Set(pairs.map({ $0[field] })).count > 1 else { return nil }
            return stages.indices.map { tr(stages[$0]) + " · " + pairs[$0][field] }.joined(separator: "\n")
        }
        let mixed = [("", tr("단계별 설정"))]
        let options = models(key, path).map { ($0, $0 == "default" ? tr("CLI 기본 모델") : $0) }
        let extra = common.contains(effort.wrappedValue) ? [] :
            (effort.wrappedValue.isEmpty ? mixed : [(effort.wrappedValue, effort.wrappedValue)])
        return HStack(spacing: 12) {
            PipelinePopup(label + tr(" 모델"), model, (model.wrappedValue.isEmpty ? mixed : []) + options, hint: hint(0))
                .frame(maxWidth: .infinity)
            PipelinePopup(label + tr(" 추론 강도"), effort, extra + common.map { ($0, $0) }, hint: hint(1))
                .frame(width: 152).disabled(common.count + extra.count <= 1)
        }
    }

    private var teamChoice: Binding<String> {
        let id = scope
        let original = teams?.teamModes?[id] ?? (id.isEmpty ? "manual" : "inherit")
        return Binding(get: { changes[id] ?? original }, set: { choice in
            changes[id] = choice == original ? nil : choice
            message = ""
        })
    }

    private var effectiveMode: String {
        let mode = teamChoice.wrappedValue
        return mode == "inherit" ? (changes[""] ?? teams?.teamModes?[""] ?? "manual") : mode
    }

    private var distribution: some View {
        let scopes = [("", tr("전체 프로젝트"))] + (teams?.folders.map { ($0.id, $0.name) } ?? [])
        let options = (scope.isEmpty ? [] : [("inherit", tr("전체 설정 사용"))])
            + [("auto", tr("자동")), ("manual", tr("직접 요청")), ("off", tr("끔"))]
        let effective = effectiveMode
        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 12) {
                Text("작업 분배").fontWeight(.medium)
                Spacer()
                PipelinePopup(tr("적용 범위"), $scope, scopes).frame(width: 204)
                PipelinePopup(tr("작업 분배"), teamChoice, options).frame(width: 152)
            }.disabled(teams?.teamModes == nil)
            Text(teams?.teamModes == nil ? "작업 분배를 사용하려면 실행기를 7.1 이상으로 업데이트하세요." :
                effective == "auto" ? "AI가 분배합니다. 요청과 자료 일부를 다른 AI에 보내며 사용량이 늘 수 있습니다." :
                effective == "off" ? "추가 분석 없이 기존 실행과 검토 단계를 사용합니다." :
                "요청에 /team을 넣으면 다른 AI에도 자료 일부를 보내 분석합니다.")
                .font(.caption).foregroundStyle(.secondary).lineLimit(2)
        }
    }

    private func providerPicker(_ stage: Int) -> some View {
        PipelinePopup(tr(stages[stage]), primary(stage),
                      [("AUTO", tr("자동"))] + providers.map { ($0.0, $0.1) })
            .frame(width: 152)
    }

    private func matrix(_ stage: Int?) -> some View {
        VStack(spacing: 9) {
            HStack(spacing: 12) {
                Text("제공자").frame(width: 146, alignment: .leading)
                Text("모델").frame(maxWidth: .infinity, alignment: .leading)
                Text("추론 강도").frame(width: 152, alignment: .leading)
            }.font(.caption).foregroundStyle(.secondary)
            ForEach(providers, id: \.0) { key, label, path in
                HStack(spacing: 12) {
                    HStack(spacing: 7) {
                        BrandMark(key: key).frame(width: 16)
                        Text(label)
                    }.frame(width: 146, alignment: .leading)
                    modelFields(key, label, path, stage)
                }.frame(height: 24)
            }
        }
    }

    private var editor: some View {
        VStack(alignment: .leading, spacing: 13) {
            HStack {
                Text("모델 구성").font(.headline)
                if profile == "economy" {
                    Text("Eco에서는 추가 분석 없이 실행합니다.").font(.caption).foregroundStyle(.secondary)
                } else if teams?.teamModes != nil && effectiveMode != "off" {
                    Text(profile == "deep" ? "추가 분석 최대 2개" : "추가 분석 최대 1개")
                        .font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                Picker("프로필", selection: $profile) {
                    Text("Eco").tag("economy")
                    Text("Balance").tag("balanced")
                    Text("Deep").tag("deep")
                }.pickerStyle(.segmented).labelsHidden().fixedSize()
            }
            if advanced {
                HStack {
                    PipelinePopup(tr("단계"), phaseChoice, stages.indices.map { (String($0), tr(stages[$0])) })
                        .frame(width: 146)
                    Spacer()
                    Text("담당 AI").foregroundStyle(.secondary)
                    providerPicker(phase)
                }
            } else {
                HStack {
                    Text("독립 검토").fontWeight(.medium)
                    Spacer()
                    providerPicker(2)
                }.help("코드를 작성한 AI는 독립 검토에서 제외됩니다.")
            }
            matrix(advanced ? phase : nil)
            HStack(spacing: 12) {
                Button { advanced.toggle() } label: {
                    HStack(spacing: 5) {
                        Image(systemName: advanced ? "chevron.left" : "slider.horizontal.3")
                        Text(advanced ? "공통 설정" : "고급 설정")
                    }.contentShape(Rectangle())
                }.buttonStyle(.plain)
                Text(advanced ? "선택한 단계에만 적용됩니다." : "변경한 항목은 이 프로필의 모든 단계에 적용됩니다.")
                    .font(.caption).foregroundStyle(.secondary)
                Spacer(minLength: 0)
            }.frame(height: 21)
        }.disabled(current.isEmpty)
    }

    private var phaseChoice: Binding<String> {
        Binding(get: { String(phase) }, set: { phase = Int($0) ?? 0 })
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 11) {
            distribution
            Divider()
            editor
            Spacer(minLength: 0)
            Divider()
            HStack {
                if busy || reading { ProgressView().controlSize(.small) }
                Text(!message.isEmpty ? tr(message) : reading ? tr("모델 목록 조회 중…") :
                     (catalog["CODEX"] == nil || catalog["ANTIGRAVITY"] == nil ? tr("일부 목록을 불러오지 못해 기본값과 저장된 모델을 표시합니다.") : ""))
                    .font(.caption).foregroundStyle(.secondary).lineLimit(2)
                Spacer()
                Button("다시 불러오기") { Task { await load(); await readCatalog() } }
                Button("저장") { Task { await load(save: true) } }
                    .keyboardShortcut(.defaultAction)
                    .disabled((current == saved && changes.isEmpty) || (current != saved && !valid(current)))
            }
        }
        .padding(.horizontal, 24).padding(.vertical, 16).frame(width: 672, height: 396).disabled(busy)
        .task(id: active) {
            guard active else { return }
            if current == saved && changes.isEmpty { await load() }
            await readCatalog()
        }
    }
}
