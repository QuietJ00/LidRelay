import SwiftUI

struct SoloChoice: Codable, Equatable {
    let provider: String
    let model: String
    let effort: String
    /// Codex only. Omitted when off, so records from before 16.2 stay equal.
    var fast: Bool? = nil

    var standard: Self { Self(provider: provider, model: model, effort: effort) }

    static let keys = ["CODEX", "ANTIGRAVITY", "CLAUDE"]
    static let levels = ["minimal", "low", "medium", "high", "xhigh", "max"]
    static func label(_ key: String) -> String {
        switch key {
        case "CODEX": return "GPT"
        case "ANTIGRAVITY": return "Gemini"
        case "CLAUDE": return "Claude"
        default: return key
        }
    }

    var family: String {
        if provider == "ANTIGRAVITY", model.hasSuffix("-" + effort) {
            return String(model.dropLast(effort.count + 1))
        }
        return model
    }

    static func title(_ id: String) -> String {
        if id == "default" { return tr("CLI 기본값") }
        if id.hasPrefix("claude-") {
            let parts = id.split(separator: "-")
            if parts.count >= 3, ["opus","sonnet","haiku","fable"].contains(parts[1]), parts.dropFirst(2).allSatisfy({ Int($0) != nil }) {
                let version = parts.dropFirst(2).prefix { $0.count < 8 }.joined(separator: ".")
                if !version.isEmpty { return parts[1].capitalized + " " + version }
            }
        }
        if id.hasPrefix("gemini-") || id.hasPrefix("claude-") {
            return id.replacingOccurrences(of: "-", with: " ").capitalized
        }
        if id.hasPrefix("gpt-") { return "GPT-" + id.dropFirst(4) }
        return id.capitalized
    }

    static func choices(_ provider: String, rows: [String:[String]]) -> [Self] {
        let choices = rows.keys.sorted().flatMap { id -> [Self] in
            let levels = Self.levels.filter { rows[id]?.contains($0) == true }
            return (levels.isEmpty ? ["default"] : levels).map {
                Self(provider: provider, model: id, effort: $0)
            }
        }
        return choices
    }
}

@MainActor final class SoloCatalog: ObservableObject {
    static let shared = SoloCatalog()
    private struct Reply: Decodable {
        let claudeAliases: [String:String]?
        let fastModels: [String]?
        let geminiTitles: [String:String]?
        let installed: [String]
        let catalog: [String:[String:[String]]]
    }
    @Published private var reply: Reply?
    @Published private(set) var reading = false
    @Published private(set) var failed = false
    private var fetched = Date.distantPast
    var providers: [String] {
        SoloChoice.keys.filter { reply?.installed.contains($0) == true && models[$0]?.isEmpty == false }
    }
    var known: Bool { reply != nil }
    var models: [String:[String:[String]]] { reply?.catalog ?? [:] }
    func displayName(_ provider: String, _ family: String) -> String {
        if provider == "CLAUDE" { return SoloChoice.title(reply?.claudeAliases?[family] ?? family) }
        if provider == "ANTIGRAVITY", let title = reply?.geminiTitles?[family] { return title }
        return SoloChoice.title(family)
    }
    private var key: String { "solo.v1." + Endpoint.storage }
    private func savedChoice(_ key: String) -> SoloChoice? {
        UserDefaults.standard.data(forKey:key).flatMap { try? JSONDecoder().decode(SoloChoice.self, from:$0) }
    }
    var preferred: SoloChoice? {
        get { savedChoice(key) }
        set {
            guard newValue != preferred else { return }
            objectWillChange.send()
            let data = newValue.flatMap { try? JSONEncoder().encode($0) }
            UserDefaults.standard.set(data,forKey:key)
            if let newValue { remember(newValue) }
        }
    }

    // Compose changes the current conversation only. Keep the last model
    // for each service separate from the default for new conversations.
    func remember(_ choice: SoloChoice) {
        guard let data = try? JSONEncoder().encode(choice) else { return }
        UserDefaults.standard.set(data,forKey:key + "." + choice.provider)
        UserDefaults.standard.set(choice.provider,forKey:key + ".last")
    }

    func supports(_ choice: SoloChoice) -> Bool {
        providers.contains(choice.provider) && choices(choice.provider).contains(choice.standard)
            && (choice.fast != true || offersFast(choice))
    }
    func offersFast(_ choice: SoloChoice) -> Bool {
        choice.provider == "CODEX" && reply?.fastModels?.contains(choice.model) == true
    }

    func initial(_ provider: String? = nil) -> SoloChoice? {
        let last = UserDefaults.standard.string(forKey:key + ".last")
        guard let id = provider ?? providers.first(where: { $0 == last }) ?? providers.first else { return nil }
        guard providers.contains(id) else { return nil }
        if let saved = savedChoice(key + "." + id), supports(saved) { return saved }
        return Self.fallback(choices(id))
    }

    static func fallback(_ options: [SoloChoice]) -> SoloChoice? {
        if let preferred = options.first(where: {
            $0.provider == "CLAUDE" && $0.model == "sonnet" && $0.effort == "medium"
        }) { return preferred }
        return options.last(where: { $0.effort == "medium" }) ?? options.last
    }

    func choices(_ key: String) -> [SoloChoice] {
        SoloChoice.choices(key, rows:reply?.catalog[key] ?? [:])
    }

    func load(force: Bool = false) async {
        guard !reading, force || Date().timeIntervalSince(fetched) > 300 else { return }
        reading = true
        defer { reading = false }
        let data = await Task.detached {
            fetch("models", body:Data(#"{"solo":true}"#.utf8)).0
        }.value
        guard let data, let result = try? JSONDecoder().decode(Reply.self, from:data) else {
            failed = true
            return
        }
        failed = false
        fetched = Date()
        reply = result
    }
}

// SwiftUI's macOS segmented picker hugs its labels even in a wide frame.
private struct ModeSegments: NSViewRepresentable {
    let title: String
    let items: [(String, String)]
    @Binding var selection: String
    @Environment(\.isEnabled) private var enabled

    init(_ title: String, _ selection: Binding<String>, _ items: [(String, String)]) {
        self.title = title
        self.items = items
        self._selection = selection
    }

    final class Coordinator: NSObject {
        var picker: ModeSegments
        init(_ picker: ModeSegments) { self.picker = picker }
        @MainActor @objc func changed(_ sender: NSSegmentedControl) {
            let index = sender.selectedSegment
            guard picker.items.indices.contains(index) else { return }
            let value = picker.items[index].0
            if picker.selection != value { picker.selection = value }
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }
    func makeNSView(context: Context) -> NSSegmentedControl {
        let control = NSSegmentedControl(labels: items.map(\.1), trackingMode: .selectOne,
                                          target: context.coordinator, action: #selector(Coordinator.changed(_:)))
        control.segmentDistribution = .fillEqually
        control.setContentHuggingPriority(.defaultLow, for: .horizontal)
        control.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        control.setAccessibilityLabel(title)
        return control
    }

    func updateNSView(_ control: NSSegmentedControl, context: Context) {
        context.coordinator.picker = self
        control.isEnabled = enabled
        control.selectedSegment = items.firstIndex { $0.0 == selection } ?? -1
    }
}

struct ModeSelector: View {
    @ObservedObject var catalog: SoloCatalog
    @Binding var choice: SoloChoice?

    var body: some View {
        ModeSegments(tr("실행 방식"), Binding(get:{ choice == nil ? "auto" : "solo" }, set:{ mode in
            choice = mode == "solo" ? catalog.initial() : nil
        }), [("auto", tr("오케스트레이터")), ("solo", tr("솔로"))])
        .disabled(catalog.providers.isEmpty && choice == nil)
    }
}

struct SoloFields: View {
    @ObservedObject var catalog: SoloCatalog
    @Binding var choice: SoloChoice?
    private func select(_ list: [SoloChoice]) {
        var next = list.first(where: { $0.effort == choice?.effort })
            ?? list.first(where: { $0.effort == "medium" }) ?? list.first
        if choice?.fast == true, let item = next, catalog.offersFast(item) { next?.fast = true }
        choice = next
    }
    var body: some View {
        VStack(alignment:.leading,spacing:12) {
            HStack(spacing:6) {
                ForEach(catalog.providers,id: \.self) { provider in
                    let selected = choice?.provider == provider
                    Button {
                        if !selected { choice = catalog.initial(provider) }
                    } label: {
                        HStack(spacing:6) {
                            BrandMark(key: provider == "ANTIGRAVITY" ? "GEMINI" : provider)
                            Text(SoloChoice.label(provider)).fontWeight(.medium)
                        }.frame(maxWidth:.infinity,minHeight:30)
                            .background(selected ? Color.accentColor.opacity(0.16) : Color.primary.opacity(0.045),
                                        in: RoundedRectangle(cornerRadius:7))
                            .contentShape(Rectangle())
                    }.buttonStyle(.plain).accessibilityAddTraits(selected ? .isSelected : [])
                }
            }
            if let choice, catalog.supports(choice) {
                let options = catalog.choices(choice.provider)
                let families = Array(Set(options.map(\.family))).sorted()
                let variants = options.filter { $0.family == choice.family }
                Grid(alignment:.leading, horizontalSpacing:12, verticalSpacing:9) {
                    GridRow {
                        ZStack(alignment:.leading) {
                            Text("추론 강도").hidden().accessibilityHidden(true)
                            Text("모델")
                        }
                        PipelinePopup(tr("모델"), Binding(get:{choice.family},set:{id in
                            select(options.filter { $0.family == id })
                        }), families.map { ($0,catalog.displayName(choice.provider, $0)) }).frame(maxWidth:.infinity)
                    }
                    if variants.count > 1 || choice.effort != "default" {
                        GridRow {
                            Text("추론 강도")
                            PipelinePopup(tr("추론 강도"), Binding(get:{choice.effort},set:{value in
                                if var item = variants.first(where: { $0.effort == value }) {
                                    item.fast = choice.fast
                                    self.choice = item
                                }
                            }), variants.map { ($0.effort, $0.effort == "default" ? tr("CLI 기본값") : $0.effort) })
                                .frame(maxWidth:.infinity).disabled(variants.count < 2)
                        }
                    }
                }
                if catalog.offersFast(choice) {
                    Toggle("빠른 처리 · 사용량이 더 많이 듭니다", isOn: Binding(get:{ choice.fast == true }, set:{ on in
                        var next = choice.standard
                        if on { next.fast = true }
                        self.choice = next
                    })).font(.callout)
                }
                if choice.provider == "CLAUDE" && choice.model == "fable" {
                    Text("요금제에 따라 별도 사용 크레딧이 필요할 수 있습니다.").font(.caption).foregroundStyle(.secondary)
                }
            } else if !catalog.reading, let choice {
                Text(SoloChoice.title(choice.family) + " · " + tr("사용 불가")).foregroundStyle(.secondary)
                if catalog.providers.contains(choice.provider) {
                    Button("지원되는 모델로 변경") { self.choice = catalog.initial(choice.provider) }
                }
            }
        }
    }
}

struct ExecutionPicker: View {
    @ObservedObject var draft: Studio.Draft
    let width: CGFloat
    let canPlan: Bool
    let review: () -> Void
    @ObservedObject private var catalog = SoloCatalog.shared
    @PanelState private var open = false
    private var choice: Binding<SoloChoice?> {
        Binding(get:{ draft.solo },set:{ value in
            draft.solo = value
            if let value { catalog.remember(value) }
        })
    }
    private var label: String {
        if let solo = draft.solo {
            if width < 520 { return SoloChoice.label(solo.provider) }
            let name = catalog.displayName(solo.provider, solo.family)
            return solo.effort == "default" ? name : name + " · " + solo.effort
        }
        let profile = Self.profiles.first { $0.0 == draft.profile }.map { tr($0.1) } ?? tr("균형")
        return width >= 520 ? tr("오케스트레이터") + " · " + profile : profile
    }
    static let profiles = [("smart", "자동"), ("economy", "절약"), ("balanced", "균형"), ("deep", "심층")]
    private var symbol: String {
        ["smart":"wand.and.stars","economy":"leaf","deep":"square.3.layers.3d"][draft.profile] ?? "circle.lefthalf.filled"
    }

    var body: some View {
        Button { open.toggle() } label: {
            HStack(spacing:5) {
                if let solo = draft.solo {
                    BrandMark(key:solo.provider == "ANTIGRAVITY" ? "GEMINI" : solo.provider)
                } else { Image(systemName:symbol) }
                if width >= 350 { Text(label).lineLimit(1).truncationMode(.middle) }
                if draft.solo?.fast == true { Image(systemName:"bolt.fill").accessibilityLabel(tr("빠른 처리")) }
                if draft.resume { Image(systemName:"arrow.clockwise") }
                Image(systemName:"chevron.down").font(.system(size:9,weight:.semibold))
            }.frame(maxWidth:width >= 520 ? 230 : 116, minHeight:26, alignment:.trailing).contentShape(Rectangle())
        }.buttonStyle(.plain).disabled(draft.pending != nil)
            .accessibilityLabel(tr("실행 방식") + " · " + label)
            .help(draft.solo.map { catalog.displayName($0.provider, $0.family) + " · " + $0.effort } ?? tr("AI 및 모델"))
            .task(id: draft.solo?.provider) {
                if draft.solo?.provider == "CLAUDE" { await catalog.load() }
            }
            .popover(isPresented:$open,arrowEdge:.bottom) {
                VStack(alignment:.leading,spacing:13) {
                    HStack(spacing:10) {
                        ModeSelector(catalog:catalog, choice:choice).frame(maxWidth:.infinity)
                        if catalog.reading {
                            ProgressView().controlSize(.small).frame(width:24,height:24)
                        } else {
                            Button { Task { await catalog.load(force:true) } } label: {
                                Image(systemName:"arrow.clockwise").frame(width:24,height:24).contentShape(Rectangle())
                            }.buttonStyle(.plain).named("모델 목록 새로고침")
                        }
                    }
                    if draft.solo != nil {
                        SoloFields(catalog:catalog,choice:choice)
                    } else {
                        ModeSegments(tr("프로필"), $draft.profile, Self.profiles.map { ($0.0, tr($0.1)) })
                    }
                    if catalog.failed {
                        Text("실행기의 모델 목록을 확인할 수 없습니다.").font(.caption).foregroundStyle(.secondary)
                    } else if catalog.known && catalog.providers.isEmpty && draft.solo == nil {
                        Text("실행 Mac의 CLI 설치와 로그인을 확인하세요.").font(.caption).foregroundStyle(.secondary)
                    }
                    Divider()
                    Button { open=false; DispatchQueue.main.async { review() } } label: {
                        Label("계획 먼저 검토…",systemImage:"list.number")
                    }.buttonStyle(.plain).disabled(!canPlan)
                    Toggle("사용량 초기화 후 자동 재개",isOn:$draft.resume)
                }.frame(width:312).padding(16).task { await catalog.load() }
            }
    }
}
