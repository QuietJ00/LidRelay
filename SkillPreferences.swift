import AppKit
import SwiftUI

@MainActor
final class SkillPreferences {
    static let shared = SkillPreferences()
    private var window: NSWindow?

    func show() {
        if window == nil {
            let panel = NSWindow(contentViewController: NSHostingController(rootView: SkillEditor().tint(Look.control)))
            panel.title = tr("스킬 및 도구")
            panel.styleMask = [.titled, .closable]
            panel.isReleasedWhenClosed = false
            panel.center()
            window = panel
        }
        NSApp.activate(ignoringOtherApps: true)
        window?.makeKeyAndOrderFront(nil)
    }
}

struct SkillPolicy: Codable, Equatable {
    var enabled: [String] = []
    var automatic = true
    var team = "manual"
    var browser = false
    var servers: [String] = []
}

struct CatalogReply: Decodable {
    struct Skill: Decodable, Identifiable { let id, name, provider, description: String }
    struct Server: Decodable, Identifiable { let id, name: String, tools: [String] }
    let revision: String
    let policies: [String: SkillPolicy]
    let folders: [ProjectFolder]
    let skills: [Skill]
    let servers: [Server]
    let teamModes: [String: String]?
    let browserReady: Bool
    var serverEditing: Bool? = nil
    var webServers: Bool? = nil

    func policy(_ scope: String) -> SkillPolicy {
        var value = policies[scope] ?? policies[""] ?? SkillPolicy()
        if let teamModes { value.team = teamModes[scope] ?? teamModes[""] ?? "manual" }
        let known = Set(skills.map(\.id)), connected = Set(servers.map(\.id))
        value.enabled.removeAll { !known.contains($0) }
        value.servers.removeAll { !connected.contains($0) }
        return value
    }

    @MainActor static var recent: (Date, CatalogReply)?
    @MainActor static func commands() async throws -> CatalogReply {
        if let recent, Date().timeIntervalSince(recent.0) < 30 { return recent.1 }
        let snapshot = try await read()
        recent = (Date(), snapshot)
        return snapshot
    }

    static func read(_ data: Data = Data("{}".utf8)) async throws -> CatalogReply {
        let (result, issue) = await Task.detached { fetch("capabilities", body: data) }.value
        if let result, let decoded = try? JSONDecoder().decode(Self.self, from: result) { return decoded }
        let error = result.flatMap { try? JSONDecoder().decode([String: String].self, from: $0) }?["error"]
        throw NSError(domain: "Skills", code: 1, userInfo: [
            NSLocalizedDescriptionKey: error ?? issue ?? "실행기 버전과 연결을 확인하세요."
        ])
    }
}

private struct CommandItem: Identifiable {
    let id, name, command, provider, detail: String
    let enabled: Bool

    var providerLabel: String {
        switch provider {
        case "CODEX": return "Codex"
        case "CLAUDE": return "Claude"
        case "ANTIGRAVITY": return "Antigravity"
        case "SHARED": return tr("공용")
        default: return ""
        }
    }

    static func catalog(_ data: CatalogReply, scope: String, query: String) -> [Self] {
        let policy = data.policy(scope)
        let enabled = Set(policy.enabled)
        let names = Dictionary(grouping: data.skills) { $0.name.lowercased() }
        let team = Self(id: "team", name: "team", command: "team", provider: "",
                        detail: tr("여러 AI에 병렬 분석 요청"), enabled: policy.team != "off")
        let research = Self(id: "builtin-research", name: "research", command: "research", provider: "SHARED",
                            detail: tr("웹 자료 교차 확인 및 출처 대조"), enabled: true)
        let rows = data.skills.map { skill in
            let duplicates = names[skill.name.lowercased()] ?? []
            var command = skill.name
            if duplicates.count > 1 || skill.name.lowercased() == "research" {
                command = skill.provider.lowercased() + ":" + command
                if duplicates.filter({ $0.provider == skill.provider }).count > 1 {
                    command += "@" + skill.id.prefix(12)
                }
            }
            return Self(id: skill.id, name: skill.name, command: command, provider: skill.provider,
                        detail: skill.description, enabled: enabled.contains(skill.id))
        }
        return ((team.enabled ? [team] : []) + [research] + rows).filter { item in
            query.isEmpty || item.command.lowercased().hasPrefix(query) || item.name.lowercased().contains(query)
                || (item.provider + ":" + item.name).lowercased().hasPrefix(query)
                || item.provider.lowercased().hasPrefix(query) || (query == "gpt" && item.provider == "CODEX")
                || (query == "gemini" && item.provider == "ANTIGRAVITY")
        }
    }
}

private struct CommandRows: View {
    let rows: [CommandItem], index: Int, saving: Bool, issue: String?
    let retry: () -> Void, pick: (String) -> Void, toggle: (String) -> Void

    var body: some View {
        VStack(spacing: 0) {
            if let issue {
                HStack {
                    Text(tr(issue)).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                    Spacer(minLength: 4)
                    if rows.isEmpty { Button(tr("다시 시도"), action: retry).controlSize(.small) }
                }.padding(8)
            }
            ScrollViewReader { reader in
                ScrollView {
                    LazyVStack(spacing: 1) {
                        ForEach(Array(rows.enumerated()), id: \.element.id) { i, item in
                            HStack(spacing: 4) {
                                Button { pick(item.id) } label: {
                                    HStack(spacing: 8) {
                                        Image(systemName: item.id == "team" ? "person.2" : item.id == "builtin-research" ? "globe" : "sparkle")
                                            .frame(width: 18).foregroundStyle(.secondary)
                                        Text("/" + item.name).fontWeight(.medium).lineLimit(1)
                                            .layoutPriority(1)
                                        Text(item.detail).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                                        Spacer(minLength: 0)
                                        Text(item.providerLabel).font(.caption).foregroundStyle(.secondary)
                                    }.frame(maxWidth: .infinity).contentShape(Rectangle())
                                }.help(item.command + " · " + item.detail)
                                if item.id != "team" && item.id != "builtin-research" {
                                    Button { toggle(item.id) } label: {
                                        Image(systemName: item.enabled ? "checkmark.circle.fill" : "circle")
                                            .foregroundStyle(item.enabled ? Look.accent : .secondary)
                                            .frame(width: 24, height: 28).contentShape(Rectangle())
                                    }.accessibilityLabel(Text(item.name + " · " + tr(item.enabled ? "끄기" : "켜기")))
                                        .help(tr(item.enabled ? "끄기" : "켜기"))
                                }
                            }
                            .buttonStyle(.plain).disabled(saving)
                            .padding(.horizontal, 8).frame(height: 32)
                            .background(RoundedRectangle(cornerRadius: 6).fill(i == index ? Color.primary.opacity(0.11) : .clear))
                            .id(item.id)
                        }
                    }.padding(5)
                }.onChange(of: index, initial: true) { _, i in
                    if rows.indices.contains(i) { reader.scrollTo(rows[i].id) }
                }
            }
        }.background(.regularMaterial, in: RoundedRectangle(cornerRadius: 11))
        .overlay(RoundedRectangle(cornerRadius: 11).strokeBorder(.primary.opacity(0.14)))
    }
}

@MainActor final class ComposerCommands {
    private weak var editor:RequestTextView?
    var solo: String? { didSet { if oldValue != solo { reset();schedule() } } }
    var scope="" {didSet {if oldValue != scope {reset();catalog=nil;schedule()}}}
    private var catalog:CatalogReply?, task:Task<Void,Never>?
    private var scheduled=false, index=0
    private var saving = false, generation = 0
    private var issue: String?
    private var token:SlashToken?, items:[CommandItem]=[]
    private var panel:NSPanel?, host:NSHostingView<CommandRows>?
    private var observation:[NSObjectProtocol]=[]
    init(_ editor:RequestTextView){self.editor=editor}
    func reset(){
        generation += 1; issue = nil
        task?.cancel(); task=nil;dismissRows()
    }
    private func dismissRows(){
        token=nil; index=0; items=[]
        if let panel {panel.parent?.removeChildWindow(panel)};panel?.orderOut(nil);panel=nil;host=nil
        observation.forEach(NotificationCenter.default.removeObserver);observation=[]
    }
    func schedule(){
        guard !scheduled else {return}; scheduled=true
        DispatchQueue.main.async {[weak self] in self?.scheduled=false;self?.refresh()}
    }
    private func current()->SlashToken? {
        guard let v=editor, v.window?.isKeyWindow==true, v.window?.firstResponder===v,
              v.isEditable, !v.hasMarkedText() else {return nil}
        return .at(v.string,v.selectedRange())
    }
    private func refresh(){
        guard let now=current() else {reset();return}
        if token != now {index=0}; token=now
        guard let data=catalog, let recent=CatalogReply.recent,
              recent.1.revision==data.revision, Date().timeIntervalSince(recent.0)<30 else {
            dismissRows()
            guard task==nil else {return}
            task=Task { [weak self] in
                do {
                    let result = try await CatalogReply.commands()
                    guard let self, !Task.isCancelled else { return }
                    self.task = nil
                    self.catalog = result
                    self.refresh()
                } catch {
                    guard let self, !Task.isCancelled, let current = self.current() else { return }
                    self.task = nil
                    self.token = current
                    self.issue = error.localizedDescription
                    self.draw()
                }
            };return
        }
        items = CommandItem.catalog(data, scope: scope, query: now.query)
        if let solo { items.removeAll { $0.provider != solo && $0.provider != "SHARED" } }
        guard !items.isEmpty else {reset();return}
        index=min(index,items.count-1);draw()
    }
    private func draw(){
        guard let v=editor,let scroll=v.enclosingScrollView,let w=v.window,let screen=w.screen else {reset();return}
        let anchor=w.convertToScreen(scroll.convert(scroll.bounds,to:nil)), usable=w.convertToScreen(w.contentLayoutRect).intersection(screen.visibleFrame).insetBy(dx:8,dy:8)
        let above=usable.maxY-anchor.maxY-5,below=anchor.minY-usable.minY-5
        let full=CGFloat(min(items.count,6))*33+10+(issue == nil ? 0 : 40), useAbove=above>=full || above>=below
        let height=min(full,useAbove ? above:below), width=min(anchor.width,usable.width)
        guard height>=40,width>80 else {reset();return}
        let rect=NSRect(x:min(max(anchor.minX,usable.minX),usable.maxX-width),y:useAbove ? anchor.maxY+5 : anchor.minY-5-height,width:width,height:height)
        let view = CommandRows(rows: items, index: index, saving: saving, issue: issue,
                               retry: { [weak self] in self?.issue = nil; self?.schedule() },
                               pick: { [weak self] in self?.choose($0) },
                               toggle: { [weak self] in self?.choose($0, toggleOnly: true) })
        if let h=host {h.rootView=view} else {
            let p=NSPanel(contentRect:rect,styleMask:[.borderless,.nonactivatingPanel],backing:.buffered,defer:false)
            p.isOpaque=false;p.backgroundColor = .clear;p.hasShadow=true;p.becomesKeyOnlyIfNeeded=true
            p.isReleasedWhenClosed=false
            let h=NSHostingView(rootView:view);p.contentView=h;host=h;panel=p
            w.addChildWindow(p,ordered:.above)
            for event in [NSWindow.willCloseNotification,NSWindow.didResignKeyNotification,NSWindow.willMiniaturizeNotification] {
                observation.append(NotificationCenter.default.addObserver(forName:event,object:w,queue:.main){[weak self] _ in MainActor.assumeIsolated{self?.reset()}})
            }
            observation.append(NotificationCenter.default.addObserver(forName:NSWindow.didResizeNotification,object:w,queue:.main){[weak self] _ in MainActor.assumeIsolated{self?.schedule()}})
        }
        panel?.setFrame(rect,display:true)
    }
    private func choose(_ id: String, toggleOnly: Bool = false) {
        guard !saving, let v = editor, let token = current(), token == self.token,
              let item = items.first(where: { $0.id == id }), let catalog else { return }
        if item.enabled && !toggleOnly {
            insert(item.command, token: token, editor: v)
            return
        }
        let selectedScope = scope, draft = v.string, epoch = generation
        var policy = catalog.policy(selectedScope)
        guard item.id != "team", item.id != "builtin-research" else { return }
        if item.enabled { policy.enabled.removeAll { $0 == id } }
        else { policy.enabled.append(id) }
        saving = true
        issue = nil
        draw()
        Task { [weak self, weak v] in
            do {
                let payload: [String: Any] = ["action": "save", "skillsOnly": true, "revision": catalog.revision,
                    "scope": selectedScope, "policy": try JSONSerialization.jsonObject(with: JSONEncoder().encode(policy))]
                let snapshot = try await CatalogReply.read(JSONSerialization.data(withJSONObject: payload))
                CatalogReply.recent = (Date(), snapshot)
                guard let self else { return }
                self.catalog = snapshot
                self.saving = false
                if !toggleOnly, let v, self.generation == epoch, self.scope == selectedScope,
                   self.current() == token, v.string == draft {
                    self.insert(item.command, token: token, editor: v)
                } else if self.token != nil { self.schedule() }
            } catch {
                guard let self else { return }
                self.saving = false
                self.catalog = nil
                CatalogReply.recent = nil
                if self.generation == epoch { self.issue = error.localizedDescription }
                if self.token != nil { self.schedule() }
            }
        }
    }

    private func insert(_ command: String, token: SlashToken, editor: RequestTextView) {
        let (word, caret) = token.insertion(command, in: editor.string)
        reset()
        editor.insertText(word, replacementRange: token.range)
        editor.setSelectedRange(NSRange(location: caret, length: 0))
    }
    func handle(_ event:NSEvent)->Bool{
        guard event.modifierFlags.intersection([.command,.control,.option,.shift]).isEmpty,
              panel != nil,token==current() else {return false}
        if event.keyCode == 53 { reset(); return true }
        guard !items.isEmpty else {return false}
        switch event.keyCode {
        case 125:index=min(index+1,items.count-1);draw()
        case 126:index=max(index-1,0);draw()
        case 36,76,48:choose(items[index].id)
        default:return false
        }
        return true
    }
}


private struct SkillEditor: View {
    @PanelState private var catalog: CatalogReply?
    @PanelState private var scope = ""
    @PanelState private var selection = 0
    @PanelState private var query = ""
    @PanelState private var provider = ""
    @PanelState private var value = SkillPolicy()
    @PanelState private var inherit = false
    @PanelState private var busy = false
    @PanelState private var message = ""
    @PanelState private var adding = false
    private let providers = ["CLAUDE": "Claude Code", "CODEX": "Codex", "ANTIGRAVITY": "Antigravity", "SHARED": "공용"]

    private var dirty: Bool {
        guard let catalog else { return false }
        let inherited = !scope.isEmpty && catalog.policies[scope] == nil
        return inherited != inherit || (!inherit && value != catalog.policy(scope))
    }

    private func restore() {
        inherit = !scope.isEmpty && catalog?.policies[scope] == nil
        value = catalog?.policy(scope) ?? SkillPolicy()
        message = ""
    }

    private func sync(_ action: String = "", body: String = "") async {
        guard !busy else { return }
        busy = true
        defer { busy = false }
        do {
            var payload: [String: Any] = ["action": action, "revision": catalog?.revision ?? ""]
            if action == "import" { payload["body"] = body }
            if action == "save" {
                payload["skillsOnly"] = true
                payload["scope"] = scope
                if !inherit { payload["policy"] = try JSONSerialization.jsonObject(with: JSONEncoder().encode(value)) }
            }
            let snapshot = try await CatalogReply.read(JSONSerialization.data(withJSONObject: payload))
            CatalogReply.recent = (Date(), snapshot)
            catalog = snapshot
            if !snapshot.folders.contains(where: { $0.id == scope }) { scope = "" }
            restore()
            if action == "save" { message = "저장됨 · 다음 작업부터 적용" }
            if action == "import" {
                provider = "SHARED"
                query = ""
                message = "가져왔습니다. 사용할 스킬을 켜세요."
            }
        } catch { message = error.localizedDescription }
    }

    private func change(_ request: [String: Any]) async throws {
        var payload = request
        payload["revision"] = catalog?.revision ?? ""
        let snapshot = try await CatalogReply.read(JSONSerialization.data(withJSONObject: payload))
        CatalogReply.recent = (Date(), snapshot)
        catalog = snapshot
        restore()
    }

    private func remove(_ server: CatalogReply.Server) {
        let alert = NSAlert()
        alert.messageText = String(format: tr("‘%@’ 연결을 제거할까요?"), server.name)
        alert.informativeText = tr("모든 프로젝트에서 사용할 수 없게 됩니다. 서비스 로그인과 프로그램은 지우지 않습니다.")
        alert.addButton(withTitle: tr("취소"))
        alert.addButton(withTitle: tr("제거")).hasDestructiveAction = true
        guard alert.runModal() == .alertSecondButtonReturn, !busy else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                try await change(["action": "mcpRemove", "name": server.name])
                message = "제거했습니다."
            } catch { message = error.localizedDescription }
        }
    }

    private func loadFile() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.message = tr("신뢰하는 SKILL.md 파일만 선택하세요. 같은 이름의 공용 스킬은 교체됩니다.")
        guard panel.runModal() == .OK, let url = panel.url else { return }
        guard let info = try? url.resourceValues(forKeys: [.fileSizeKey, .isRegularFileKey]),
              info.isRegularFile == true, let size = info.fileSize, size <= 98304,
              let body = try? String(contentsOf: url, encoding: .utf8) else {
            message = "96KB 이하의 UTF-8 파일을 선택하세요."
            return
        }
        let alert = NSAlert()
        alert.messageText = String(format: tr("‘%@’ 스킬을 실행기에 저장할까요?"), url.lastPathComponent)
        alert.informativeText = tr("같은 이름의 공용 스킬은 모든 프로젝트에서 교체됩니다. 변경된 내용은 다시 켜야 적용됩니다.")
        alert.addButton(withTitle: tr("가져오기"))
        alert.addButton(withTitle: tr("취소"))
        if alert.runModal() == .alertFirstButtonReturn { Task { await sync("import", body: body) } }
    }

    private func toggle(_ key: WritableKeyPath<SkillPolicy, [String]>, _ id: String) -> some View {
        Toggle("", isOn: Binding(get: { value[keyPath: key].contains(id) }, set: { enabled in
            value[keyPath: key].removeAll { $0 == id }
            if enabled { value[keyPath: key].append(id) }
        })).labelsHidden().toggleStyle(.switch).controlSize(.small)
    }

    private var skills: some View {
        let items = (catalog?.skills ?? []).filter {
            (provider.isEmpty || $0.provider == provider) &&
            (query.isEmpty || ($0.name + " " + $0.description).localizedCaseInsensitiveContains(query))
        }
        return VStack(spacing: 12) {
            HStack(spacing: 10) {
                TextField("스킬 검색", text: $query).textFieldStyle(.roundedBorder)
                Picker("제공자", selection: $provider) {
                    Text("전체").tag("")
                    ForEach(providers.keys.sorted(), id: \.self) { key in Text(providers[key] ?? key).tag(key) }
                }.labelsHidden().frame(width: 132)
                Button(action: loadFile) { Label("가져오기", systemImage: "square.and.arrow.down") }
                    .disabled(dirty).help("SKILL.md 추가 또는 업데이트")
            }
            Divider()
            if items.isEmpty {
                Spacer()
                Text(catalog == nil ? "목록을 불러오는 중" : "표시할 스킬이 없습니다").foregroundStyle(.secondary)
                Spacer()
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(items) { item in
                            HStack(spacing: 10) {
                                SwiftUI.Group {
                                    if item.provider == "SHARED" { Image(systemName: "doc.text") }
                                    else { BrandMark(key: item.provider) }
                                }.frame(width: 20)
                                VStack(alignment: .leading, spacing: 3) {
                                    Text(verbatim: item.name).fontWeight(.medium).lineLimit(1)
                                    Text(verbatim: item.description.isEmpty ? (providers[item.provider] ?? "") : item.description)
                                        .font(.caption).lineLimit(1).foregroundStyle(.secondary)
                                }.frame(maxWidth: .infinity, alignment: .leading)
                                toggle(\.enabled, item.id).accessibilityLabel(item.name)
                            }.padding(.vertical, 8).help(item.description)
                        }
                    }.padding(.trailing, 16)
                }
            }
            Divider()
            HStack {
                Toggle("요청과 일치하는 스킬 자동 적용", isOn: $value.automatic)
                Spacer()
                Text("선택 \(value.enabled.count)개 · /이름으로 직접 지정").foregroundStyle(.secondary).font(.caption)
            }
        }
    }

    private var tools: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                HStack {
                    Label("격리 브라우저", systemImage: "globe")
                    Spacer()
                    if catalog?.browserReady != true { Text("실행기에 설치 필요").font(.caption).foregroundStyle(.secondary) }
                    Toggle("격리 브라우저", isOn: $value.browser).labelsHidden().toggleStyle(.switch)
                        .controlSize(.small).disabled(catalog?.browserReady != true)
                }.help("HTML 또는 공개 웹페이지의 클릭, 입력, 화면 캡처를 확인합니다. 추가 네트워크 요청은 차단합니다.")
                Divider()
                HStack {
                    Text("MCP 연결").fontWeight(.medium)
                    Spacer()
                    if catalog?.serverEditing == true {
                        Button { adding = true } label: { Label("추가", systemImage: "plus") }
                            .disabled(dirty).named("MCP 연결 추가")
                    }
                }
                if catalog?.servers.isEmpty != false {
                    Text(catalog?.serverEditing == true ? "Figma, Notion 같은 서비스나 직접 만든 도구를 연결합니다."
                         : "실행기의 mcp-servers.json에 등록한 도구가 여기에 표시됩니다.")
                        .foregroundStyle(.secondary)
                }
                ForEach(catalog?.servers ?? []) { server in
                    HStack {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(verbatim: server.name)
                            Text(verbatim: server.tools.joined(separator: " · ")).font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        if catalog?.serverEditing == true {
                            Button { remove(server) } label: { Image(systemName: "trash") }
                                .buttonStyle(.plain).foregroundStyle(.secondary).disabled(dirty).named("연결 제거")
                        }
                        toggle(\.servers, server.id).accessibilityLabel(server.name)
                    }
                }
                if catalog?.servers.isEmpty == false {
                    Text("외부 도구는 호출할 때마다 승인을 요청합니다.").font(.caption).foregroundStyle(.secondary)
                }
            }.padding(.trailing, 16)
        }
    }

    var body: some View {
        VStack(spacing: 16) {
            HStack {
                Picker("적용 범위", selection: $scope) {
                    Text("전체 프로젝트").tag("")
                    ForEach(catalog?.folders ?? []) { item in Text(verbatim: item.name).tag(item.id) }
                }.frame(width: 258, alignment: .leading).disabled(dirty || busy)
                Spacer()
                if !scope.isEmpty {
                    Toggle("전체 설정 사용", isOn: $inherit).disabled(busy)
                        .onChange(of: inherit) { _, flag in if flag { value = catalog?.policy("") ?? SkillPolicy() } }
                }
            }
            Picker("설정", selection: $selection) {
                Text("스킬").tag(0)
                Text("도구").tag(1)
            }.labelsHidden().pickerStyle(.segmented)
            SwiftUI.Group {
                switch selection {
                case 1: tools
                default: skills
                }
            }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .disabled(inherit || busy || catalog == nil)
            Divider()
            HStack {
                Button { Task { await sync() } } label: { Image(systemName: "arrow.clockwise") }
                    .buttonStyle(.plain).named(dirty ? "변경 취소 및 다시 불러오기" : "다시 불러오기")
                if busy { ProgressView().controlSize(.small) }
                Text(tr(message.isEmpty && dirty ? "저장하지 않은 변경 사항" : message)).font(.caption).foregroundStyle(.secondary)
                    .lineLimit(1).help(tr(message))
                Spacer()
                Button("저장") { Task { await sync("save") } }.keyboardShortcut(.defaultAction).disabled(!dirty)
            }.disabled(busy)
        }.padding(20).frame(width: 560, height: 456)
        .onChange(of: value) { _, _ in if dirty { message = "" } }
        .onChange(of: scope) { _, _ in restore() }
        .task { if catalog == nil { await sync() } }
        .sheet(isPresented: $adding) {
            ServerForm(web: catalog?.webServers == true, cancel: { adding = false }) { request in
                try await change(request)
                let name = request["name"] as? String
                guard catalog?.servers.contains(where: { $0.name == name }) == true else {
                    throw NSError(domain: "Skills", code: 2, userInfo: [NSLocalizedDescriptionKey: tr("추가되지 않았습니다. 다시 불러와 확인하세요.")])
                }
                adding = false
                message = "추가했습니다. 스위치를 켜고 저장하세요."
            }
        }
    }
}

/// One MCP server. The execution Mac checks every value again.
struct ServerForm: View {
    struct Tool: Decodable { let name: String, readOnly: Bool }
    private struct Found: Decodable { let tools: [Tool] }
    let web: Bool
    let cancel: () -> Void
    let add: ([String: Any]) async throws -> Void
    @PanelState private var isWeb: Bool
    @PanelState private var name = ""
    @PanelState private var address = ""
    @PanelState private var arguments = ""
    @PanelState private var tools = ""
    @PanelState private var found: [Tool]
    @PanelState private var busy = false
    @PanelState private var issue: String

    init(web: Bool, found: [Tool] = [], issue: String = "", cancel: @escaping () -> Void, add: @escaping ([String: Any]) async throws -> Void) {
        self.web = web
        self.cancel = cancel
        self.add = add
        _isWeb = PanelState(wrappedValue: web)
        _found = PanelState(wrappedValue: found)
        _issue = PanelState(wrappedValue: issue)
        _tools = PanelState(wrappedValue: found.filter(\.readOnly).map(\.name).joined(separator: ", "))
    }

    private var chosen: [String] { Self.names(tools) }

    static func names(_ text: String) -> [String] {
        var seen = Set<String>()
        return text.split(whereSeparator: { $0 == "," || $0.isWhitespace }).map(String.init).filter { seen.insert($0).inserted }
    }

    static func request(web: Bool, address: String, arguments: String) -> [String: Any] {
        let place = address.trimmingCharacters(in: .whitespacesAndNewlines)
        if web { return ["url": place] }
        return ["command": place, "args": arguments.split(whereSeparator: \.isNewline).map(String.init)]
    }

    private func run(_ work: @escaping () async throws -> Void) {
        guard !busy else { return }
        busy = true
        issue = ""
        Task {
            defer { busy = false }
            do { try await work() } catch { issue = error.localizedDescription }
        }
    }

    private func resetDiscovery() {
        found = []
        tools = ""
        issue = ""
    }

    private func discover() {
        var payload = Self.request(web: isWeb, address: address, arguments: arguments)
        payload["action"] = "mcpTools"
        run {
            let body = try JSONSerialization.data(withJSONObject: payload)
            let (data, problem) = await Task.detached { fetch("capabilities", body: body) }.value
            guard let data, let reply = try? JSONDecoder().decode(Found.self, from: data) else {
                let error = data.flatMap { try? JSONDecoder().decode([String: String].self, from: $0) }?["error"]
                throw NSError(domain: "Skills", code: 3, userInfo: [NSLocalizedDescriptionKey: tr(error ?? problem ?? "실행기 버전과 연결을 확인하세요.")])
            }
            found = reply.tools
            tools = reply.tools.filter(\.readOnly).map(\.name).joined(separator: ", ")
        }
    }

    private func pick(_ tool: Tool) -> Binding<Bool> {
        Binding(get: { chosen.contains(tool.name) }, set: { on in
            var list = chosen.filter { $0 != tool.name }
            if on { list.append(tool.name) }
            tools = list.joined(separator: ", ")
        })
    }

    private func field<V: View>(_ title: LocalizedStringKey, @ViewBuilder _ input: () -> V) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title).font(.caption).foregroundStyle(.secondary).accessibilityHidden(true)
            input()
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("MCP 연결 추가").font(.headline)
            Picker("연결 방식", selection: $isWeb) {
                Text("웹 주소").tag(true)
                Text("실행 파일").tag(false)
            }.labelsHidden().pickerStyle(.segmented).onChange(of: isWeb) { _, _ in resetDiscovery() }
                .onChange(of: address) { _, _ in resetDiscovery() }
                .onChange(of: arguments) { _, _ in resetDiscovery() }
            if isWeb && !web {
                Text("웹 주소로 연결하려면 실행 Mac에서 setup-tools.sh의 mcp 설치를 먼저 실행하세요.")
                    .font(.caption).foregroundStyle(.orange).fixedSize(horizontal: false, vertical: true)
            }
            field("이름") { TextField("이름", text: $name, prompt: Text(verbatim: "notion")) }
            field(isWeb ? "주소" : "실행 파일 경로") { TextField(isWeb ? "주소" : "실행 파일 경로", text: $address,
                      prompt: Text(verbatim: isWeb ? "https://mcp.example.com/mcp" : "/opt/homebrew/bin/example-mcp")) }
            if !isWeb {
                field("인수 (한 줄에 하나)") {
                    TextField("인수 (한 줄에 하나)", text: $arguments, prompt: Text(verbatim: "--stdio"), axis: .vertical).lineLimit(2...4)
                }
            }
            field("사용할 도구 (쉼표로 구분)") {
                HStack {
                    TextField("사용할 도구 (쉼표로 구분)", text: $tools, prompt: Text(verbatim: "search, fetch"))
                    Button("도구 불러오기", action: discover)
                        .disabled(address.isEmpty || (isWeb && !web)).help("서버를 한 번 실행해 도구 이름만 읽습니다.")
                }
            }
            if !found.isEmpty {
                ScrollView {
                    VStack(alignment: .leading, spacing: 5) {
                        ForEach(found, id: \.name) { tool in
                            HStack {
                                Toggle(isOn: pick(tool)) { Text(verbatim: tool.name).lineLimit(1) }.toggleStyle(.checkbox)
                                Spacer(minLength: 4)
                                Text(tool.readOnly ? "읽기 전용" : "변경 가능").font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }.padding(.trailing, 12)
                }.frame(height: 104)
            }
            Text("실행 Mac에서 내 계정 권한으로 실행됩니다. 신뢰하는 서버만 추가하고 암호나 토큰은 입력하지 마세요.")
                .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            if !issue.isEmpty {
                Text(verbatim: tr(issue)).font(.caption).foregroundStyle(.orange).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                if busy { ProgressView().controlSize(.small) }
                Spacer()
                Button("취소", action: cancel).keyboardShortcut(.cancelAction)
                    #if ENVIRONMENT_CONTRACT
                    .measureControl("cancel")
                    #endif
                Button("추가") {
                    var payload = Self.request(web: isWeb, address: address, arguments: arguments)
                    payload["action"] = "mcpAdd"
                    payload["name"] = name.trimmingCharacters(in: .whitespacesAndNewlines)
                    payload["tools"] = chosen
                    run { try await add(payload) }
                }.keyboardShortcut(.defaultAction).disabled(name.isEmpty || address.isEmpty || chosen.isEmpty || (isWeb && !web))
                    #if ENVIRONMENT_CONTRACT
                    .measureControl("add")
                    #endif
            }
        }.textFieldStyle(.roundedBorder).disabled(busy).padding(20).frame(width: 460)
    }
}
