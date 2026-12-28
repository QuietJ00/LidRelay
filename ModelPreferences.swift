import AppKit
import SwiftUI

private struct PipelineProfile: Codable, Equatable {
    var providers: [String]
    var CLAUDE, CODEX, ANTIGRAVITY: [[String]]
}

// Keep every popup flush with its column even when selected titles have different lengths.
struct PipelinePopup: NSViewRepresentable {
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
        button.toolTip = button.titleOfSelectedItem
    }
}

struct ModelEditor: View {
    let active: Bool
    private typealias Profiles = [String: PipelineProfile]
    private typealias Rows = WritableKeyPath<PipelineProfile, [[String]]>
    private struct Reply: Decodable {
        let profiles: Profiles?
        let error: String?
        let adaptiveModels: Bool?
        let installed: [String]?
    }
    @PanelState private var current: Profiles = [:]
    @PanelState private var saved: Profiles = [:]
    @PanelState private var profile = "balanced"
    typealias Catalog = [String: [String: [String]]]
    @PanelState private var catalog: Catalog = [:]
    @PanelState private var reading = false
    @PanelState private var compatible = false
    @PanelState private var busy = false
    @PanelState private var message = ""
    @PanelState private var teams: CatalogReply?
    @PanelState private var changes: [String: String] = [:]
    @PanelState private var scope = ""
    @PanelState private var installed: [String]?
    @ObservedObject private var solo = SoloCatalog.shared
    private var visibleProviders: [(String,String,Rows)] {
        providers.filter { (solo.known ? solo.providers : installed)?.contains($0.0) ?? true }
    }
    private let providers: [(String, String, Rows)] = [
        ("CLAUDE", "Claude Code", \.CLAUDE), ("CODEX", "Codex", \.CODEX),
        ("ANTIGRAVITY", "Antigravity", \.ANTIGRAVITY)
    ]
    private let efforts = ["minimal", "low", "medium", "high", "xhigh", "max"]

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

    // The implementation pair is the base for new requests. Keep older
    // records intact until this provider is explicitly edited.
    private func setting(_ key: String, _ rows: Rows, _ index: Int) -> Binding<String> {
        let selected = profile
        return Binding(get: {
            current[selected]?[keyPath: rows][1][index] ?? (index == 0 ? "default" : "medium")
        }, set: { value in
            guard !value.isEmpty, var data = current[selected] else { return }
            var pair = data[keyPath: rows][1]
            pair[index] = value
            let allowed = levels(key, pair[0])
            if index == 0 && !allowed.contains(pair[1]) {
                pair[1] = allowed.contains("medium") ? "medium" : allowed[0]
            }
            data[keyPath: rows] = Array(repeating: pair, count: data.providers.count)
            current[selected] = data
            message = ""
        })
    }

    private func reload(force: Bool) async {
        await load()
        guard installed != nil else { await readCatalog(); return }
        await solo.load(force:force)
        catalog = solo.models
    }

    private func readCatalog() async {
        guard !reading else { return }
        reading = true
        defer { reading = false }
        let data = await Task.detached { fetch("models", body: Data(#"{"catalog":true}"#.utf8)).0 }.value
        if let data, let result = try? JSONDecoder().decode([String: Catalog].self, from: data),
           let rows = result["catalog"] {
            catalog = rows.filter { !$0.value.isEmpty }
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
                installed = reply.installed
                compatible = reply.adaptiveModels == true
                current = profiles
                saved = profiles
            }
            partial = false
            message = save ? "새 작업부터 적용됩니다." : ""
        } catch { message = "모델 설정 형식을 확인하세요." }
    }

    private func modelFields(_ key: String, _ label: String, _ path: Rows) -> some View {
        let model = setting(key, path, 0)
        let effort = setting(key, path, 1)
        let options = models(key, path).map { id in
            let title = (key == "ANTIGRAVITY" || key == "CLAUDE") ? solo.displayName(key, id) : id
            return (id, id == "default" ? tr("CLI 기본 모델") : title)
        }
        let allowed = levels(key, model.wrappedValue)
        let values = allowed.contains(effort.wrappedValue) ? allowed : [effort.wrappedValue] + allowed
        return HStack(spacing: 12) {
            PipelinePopup(label + tr(" 모델"), model, options).frame(maxWidth: .infinity)
            if key == "ANTIGRAVITY", catalog[key]?[model.wrappedValue]?.isEmpty == true {
                Text("—").foregroundStyle(.secondary).frame(width: 152)
            } else {
                PipelinePopup(label + tr(" 추론 강도"), effort, values.map { ($0, $0) })
                    .frame(width: 152).disabled(values.count <= 1)
            }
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
        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 12) {
                Text("작업 분배").fontWeight(.medium)
                Spacer()
                PipelinePopup(tr("적용 범위"), $scope, scopes).frame(width: 204)
                PipelinePopup(tr("작업 분배"), teamChoice, options).frame(width: 152)
            }.disabled(teams?.teamModes == nil)
            if teams == nil {
                if !current.isEmpty && !busy { Text("작업 분배 설정을 불러오지 못했습니다.").font(.caption).foregroundStyle(.secondary) }
            } else if teams?.teamModes == nil {
                Text("작업 분배를 사용하려면 실행기를 7.1 이상으로 업데이트하세요.")
                    .font(.caption).foregroundStyle(.secondary)
            } else if effectiveMode != "off" {
                Text(effectiveMode == "auto" ? "다른 AI와 자료 일부 공유 · 추가 사용량 발생 가능" : "/team 요청 시 다른 AI와 자료 일부 공유")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    private var matrix: some View {
        VStack(spacing: 9) {
            HStack(spacing: 12) {
                Text("제공자").frame(width: 146, alignment: .leading)
                Text("기본 모델").frame(maxWidth: .infinity, alignment: .leading)
                Text("기본 추론 강도").frame(width: 152, alignment: .leading)
            }.font(.caption).foregroundStyle(.secondary)
            ForEach(visibleProviders, id: \.0) { key, label, path in
                HStack(spacing: 12) {
                    HStack(spacing: 7) {
                        BrandMark(key: key).frame(width: 16)
                        Text(label)
                    }.frame(width: 146, alignment: .leading)
                    modelFields(key, label, path)
                }.frame(height: 24)
            }
        }
    }

    private var legacyDetails: String {
        guard let data = current[profile] else { return "" }
        var lines: [String] = []
        for (_, name, path) in visibleProviders {
            let pairs = data[keyPath: path]
            for i in [2, 3] where pairs[i] != pairs[1] {
                lines.append([name, tr(i == 2 ? "독립 검토" : "최종 판단"), pairs[i].joined(separator: " ")].joined(separator: " · "))
            }
        }
        return lines.joined(separator: "\n")
    }

    private var editor: some View {
        VStack(alignment: .leading, spacing: 13) {
            HStack {
                Text("모델 구성").font(.headline)
                if compatible && !legacyDetails.isEmpty {
                    let note = tr("이전 검토 설정을 유지합니다. 해당 AI의 기본값을 바꾸면 검토에도 적용됩니다.") + "\n" + legacyDetails
                    Image(systemName:"info.circle").foregroundStyle(.secondary)
                        .help(note).accessibilityLabel(note)
                }
                Spacer()
                Picker("프로필", selection: $profile) {
                    Text("Eco").tag("economy")
                    Text("Balance").tag("balanced")
                    Text("Deep").tag("deep")
                }.pickerStyle(.segmented).labelsHidden().fixedSize()
            }
            .help(profile == "economy" ? tr("추가 분석 없이 진행합니다.") :
                  effectiveMode == "off" ? tr("현재 범위에서는 추가 분석을 사용하지 않습니다.") :
                  profile == "deep" ? tr("필요하면 다른 AI 최대 2개가 분석을 돕습니다.") :
                  tr("필요하면 다른 AI 1개가 분석을 돕습니다."))
            matrix.disabled(!compatible)
                .help("간단한 작업은 더 가벼운 모델이나 낮은 추론 강도로 처리합니다.")
            if !current.isEmpty && !compatible {
                Text("모델 자동 조절을 사용하려면 실행기를 7.2 이상으로 업데이트하세요.")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }.disabled(current.isEmpty)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 9) {
            HStack {
                Text("새 작업 기본값").font(.headline)
                Spacer()
                ModeSelector(catalog:solo, choice:$solo.preferred).frame(width: 280,alignment:.trailing)
                    .disabled(current != saved || !changes.isEmpty)
            }
            Divider()
            if solo.preferred != nil {
                SoloFields(catalog:solo,choice:$solo.preferred)
            } else if visibleProviders.isEmpty {
                Text("실행 Mac의 CLI 설치와 로그인을 확인하세요.").foregroundStyle(.secondary)
            } else {
                if visibleProviders.count > 1 { distribution; Divider() }
                editor
            }
            Spacer(minLength: 0)
            Divider()
            HStack {
                if busy || reading || solo.reading { ProgressView().controlSize(.small) }
                Text(solo.failed ? tr("실행기의 모델 목록을 확인할 수 없습니다.") : solo.preferred != nil ? "" : !message.isEmpty ? tr(message) : (reading || busy || current.isEmpty) ? "" :
                     ((installed ?? ["CODEX","ANTIGRAVITY"]).contains { $0 != "CLAUDE" && catalog[$0] == nil } ? tr("일부 목록을 불러오지 못해 기본값과 저장된 모델을 표시합니다.") : ""))
                    .font(.caption).foregroundStyle(.secondary).lineLimit(2)
                Spacer()
                Button("다시 불러오기") { Task { await reload(force:true) } }
                if solo.preferred == nil {
                    Button("저장") { Task { await load(save: true) } }
                    .keyboardShortcut(.defaultAction)
                    .disabled((current == saved && changes.isEmpty) || (current != saved && !valid(current)))
                }
            }
        }
        .padding(.horizontal, 24).padding(.vertical, 16).frame(width: 672, height: 396).disabled(busy)
        .task(id: active) {
            guard active else { return }
            if current == saved && changes.isEmpty { await reload(force:false) }
        }
    }
}
