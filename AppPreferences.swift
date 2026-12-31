import ServiceManagement
import SwiftUI
import AppKit

struct DevTool: Decodable, Identifiable {
    let id, name: String
    let found: Bool
    private enum CodingKeys: String, CodingKey { case id, name, found, version, latest }
    var version: String? = nil, latest: String? = nil
    // Local confirmation state must never be populated by a tool scan.
    var pendingUpgrades: [String:String] = [:]
    var confirmedVersions: [String:String] {
        var versions = pendingUpgrades
        if found, id.hasPrefix("formula:"), let latest, versions[name] == nil {
            versions[name] = latest
        }
        return versions
    }
    var installable: Bool { id.hasPrefix("formula:") && (!found || latest != nil) }
    var operation: String { found ? "upgrade" : "install" }
    var channel: String { id.hasPrefix("cask:") ? "Cask" : (id.hasPrefix("formula:") ? "Formula" : "") }
    var packageName: String {
        if id.hasPrefix("path:") { return name }
        return ["adb":"android-platform-tools","dotnet":"dotnet-sdk","python":"python","simctl":"xcode","swift":"xcode"][id] ?? id
    }
}

func tr(_ key: String) -> String { NSLocalizedString(key, comment: "") }
/// Translates a message from the runner that may contain one count.
func trReply(_ text: String, using translate: (String) -> String = tr) -> String {
    let exact = translate(text)
    guard exact == text, let range = text.range(of: "[0-9]+", options: .regularExpression) else { return exact }
    let key = text.replacingCharacters(in: range, with: "%@"), format = translate(key)
    return format == key ? text : String(format: format, String(text[range]))
}

/// A runner text of several sentences has one per line, and each has its own translation.
func trLines(_ text: String, using translate: (String) -> String = tr) -> String {
    let whole = translate(text)
    guard whole == text else { return whole }
    return text.components(separatedBy: "\n").map { trReply($0, using: translate) }.joined(separator: "\n")
}

enum AppAppearance {
    static let key = "interfaceAppearance"
    @MainActor static func apply(_ value:String) {
        switch value {
        case "light": NSApp.appearance = NSAppearance(named:.aqua)
        case "dark": NSApp.appearance = NSAppearance(named:.darkAqua)
        default: NSApp.appearance = nil
        }
    }
}

@MainActor final class AppPreferences {
    static let shared = AppPreferences()
    private var window: NSWindow?
    func show(run: String? = nil, folder: String? = nil) {
        guard let store = (NSApp.delegate as? AppDelegate)?.store else { return }
        if let window, run == nil, folder == nil, window.isVisible {
            NSApp.activate(ignoringOtherApps:true)
            window.makeKeyAndOrderFront(nil)
            return
        }
        let w = window ?? NSWindow(contentRect:NSRect(x:0,y:0,width:672,height:454),
                                   styleMask:[.titled,.closable], backing:.buffered, defer:false)
        let controller=NSHostingController(rootView:EnvironmentEditor(run:run, s:store, folder:folder).tint(Look.control))
        controller.sizingOptions = [.preferredContentSize]
        w.contentViewController = controller
        w.title = tr("설정")
        w.isReleasedWhenClosed = false
        if window == nil { w.center() }
        window = w
        NSApp.activate(ignoringOtherApps:true)
        w.makeKeyAndOrderFront(nil)
    }
}

#if ENVIRONMENT_CONTRACT
@MainActor func settingsFixture(_ store: Store) -> some View {
    EnvironmentEditor(run: nil, s: store)
}
#endif

struct InstallProgressRow: View {
    let progress: InstallProgress
    var body: some View {
        HStack(spacing: 6) {
            Text(progress.label).fixedSize()
                #if ENVIRONMENT_CONTRACT
                .measureControl("stage")
                #endif
            Text(verbatim: progress.package).lineLimit(1).truncationMode(.middle)
                .help(progress.package)
                #if ENVIRONMENT_CONTRACT
                .measureControl("package")
                #endif
            Text(verbatim: "\(progress.done)/\(progress.total)").monospacedDigit().fixedSize()
                #if ENVIRONMENT_CONTRACT
                .measureControl("count")
                #endif
        }.font(.callout).foregroundStyle(.secondary)
         .accessibilityElement(children: .combine)
    }
}

private struct EnvironmentEditor: View {
    let run: String?
    @ObservedObject var s: Store
    var folder: String? = nil
    @PanelState private var openedModels = false
    @AppStorage("jobAlerts") private var alerts = false
    @AppStorage("showSharedPool") private var showSharedPool = true
    @PanelState private var login = SMAppService.mainApp.status == .enabled
    @PanelState private var loginError = false
    @AppStorage("installedIcons") private var installedIcons = true
    @AppStorage(NetworkPlace.key) private var network = NetworkPlace.stage

    private func switchRow(_ title:String, _ value:Binding<Bool>) -> some View {
        HStack {
            Text(tr(title))
            Spacer()
            Toggle(tr(title), isOn:value).labelsHidden()
        }.frame(height:24)
    }
    private func providerToggle(_ key: String, _ name: String) -> some View {
        switchRow(name, Binding(get: { s.enabled.contains(key) }, set: { s.setEnabled(key, $0) }))
    }
    @PanelState private var data: LibraryReply?
    @PanelState private var error = ""
    @PanelState private var installing = ""
    @PanelState private var packageProgress: InstallProgress?
    @PanelState private var selected: DevTool?
    @PanelState private var tab = 0
    static let initialLanguage = UserDefaults.standard.string(forKey:"interfaceLanguage") ?? "system"
    @AppStorage("interfaceLanguage") private var language = "system"
    @AppStorage(AppAppearance.key) private var appearance = "system"
    @AppStorage("automaticUpdates") private var automatic = false
    @ObservedObject private var updater = AppUpdater.shared

    private func environmentError(_ error: Error) -> String {
        if error is DecodingError { return tr("개발 환경 응답 형식을 확인할 수 없습니다.") }
        return error.localizedDescription
    }

    private func refresh(_ key: String = "", auto: Bool? = nil, force: Bool = false) async {
        guard installing.isEmpty else { return }
        var request = ["action":"toolchain"]
        if let auto {
            request = ["action":"toolchain","automatic":String(auto),"confirm":String(auto)]
        } else if force {
            request = ["action":"toolchain","check":"refresh"]
        } else if ["claude","codex","agy"].contains(key) {
            request = ["action":"toolchain","update":key,"confirm":key]
        }
        installing = key.isEmpty ? "scan" : key
        error = ""
        defer { installing = "" }
        do {
            data = try await libraryCall(request)
        }
        catch { self.error = environmentError(error) }
    }

    @PanelState private var section = 0
    @PanelState private var toolSearch = ""
    @PanelState private var packages: LibraryReply?
    @PanelState private var scope = ""
    @PanelState private var suggestions: LibraryReply?
    @PanelState private var loadingPackages = false
    @PanelState private var scopedError = ""

    private func loadPackages() async {
        guard data?.brew == true else { packages = nil; return }
        guard !loadingPackages else { return }
        loadingPackages = true
        defer { loadingPackages = false }
        do {
            packages = nil
            let catalog = try await libraryCall(["action":"toolchain","packages":"list"])
            guard catalog.formulae != nil else {
                error = tr("실행기의 개발 도구 기능을 업데이트하세요.")
                return
            }
            packages = catalog
        } catch { self.error = environmentError(error) }
    }

    private func apply(_ tool: DevTool) async {
        guard installing.isEmpty else { return }
        installing = tool.id
        let monitor = Task { @MainActor in
            let token = String(tool.id.dropFirst("formula:".count))
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 1_000_000_000)
                guard !Task.isCancelled else { return }
                let reply = try? await libraryCall(["action":"toolchain", "installProgress":token])
                guard !Task.isCancelled else { return }
                packageProgress = reply?.installProgress
            }
        }
        defer { monitor.cancel(); packageProgress = nil }
        error = ""
        do {
            var request = ["action":"toolchain","install":tool.id,
                           "operation":tool.operation,"confirm":tool.operation + ":" + tool.id]
            if !tool.confirmedVersions.isEmpty {
                request["upgrades"] = String(decoding:try JSONEncoder().encode(tool.confirmedVersions),as:UTF8.self)
            }
            let reply = try await libraryCall(request)
            if let needed = reply.upgradeNeeded, !needed.isEmpty {
                var revised = tool
                revised.pendingUpgrades = needed
                installing = ""
                selected = revised
                return
            }
        } catch {
            self.error = environmentError(error)
            installing = ""
            return
        }
        installing = ""
        await refresh()
        await loadPackages()
    }

    private func package(_ key: String) -> DevTool {
        let name = String(key.split(separator: ":").last ?? "")
        let version = packages?.versions?[key]
        let latest = packages?.upgrades?[key]
        return DevTool(id:key, name:name, found:version != nil, version:version, latest:latest)
    }

    private func row(_ tool: DevTool, source: String = "") -> some View {
        HStack(spacing:8) {
            Image(systemName:tool.found ? "checkmark.circle.fill" : "shippingbox")
                .foregroundStyle(tool.found ? Look.done : Color.secondary).frame(width:16)
            Text(verbatim:tool.name).lineLimit(1).truncationMode(.middle)
                .frame(width:208,alignment:.leading).help(Text(verbatim:tool.name))
            Text(verbatim:tool.version ?? tool.channel).foregroundStyle(.secondary).monospacedDigit()
                .lineLimit(1).truncationMode(.middle)
            Spacer(minLength:4)
            if !source.isEmpty { Text(source).font(.caption).foregroundStyle(.secondary) }
            if tool.installable, let latest = tool.latest { Text(verbatim:"→ " + latest).lineLimit(1) }
            if tool.installable {
                Button(tool.found ? tr("업데이트") : tr("설치")) { selected = tool }
                    .controlSize(.small).disabled(!installing.isEmpty || loadingPackages)
            } else {
                Text(tr(tool.found ? (tool.channel.isEmpty ? "감지됨" : "설치됨") : "직접 설정")).foregroundStyle(.secondary)
            }
        }.frame(minHeight:24)
    }

    private func installed(_ data: LibraryReply, query: String) -> some View {
        let managed = (packages?.versions ?? [:]).keys.sorted().map(package)
        let names = Set(managed.map(\.name))
        let commands = (data.tools ?? []).filter { $0.found && !names.contains($0.packageName) }
        let system = query.isEmpty ? [] : (data.systemCommands ?? []).filter { $0.lowercased().contains(query) }
        let results = (managed + commands).filter { query.isEmpty || $0.name.lowercased().contains(query) }
        return LazyVStack(alignment:.leading,spacing:4) {
            if packages != nil && packages?.upgrades == nil {
                Text("업데이트 확인 불가").foregroundStyle(.secondary)
            }
            ForEach(results) { row($0) }
            if !system.isEmpty {
                Text("시스템 명령어").font(.caption).foregroundStyle(.secondary)
                ForEach(system,id:\.self) { name in
                    row(DevTool(id:"system:"+name,name:name,found:true))
                }
            }
            if !loadingPackages && results.isEmpty && system.isEmpty && !query.isEmpty { Text("검색 결과 없음").foregroundStyle(.secondary) }
        }
    }

    private func search(_ query: String) -> some View {
        let matches = query.isEmpty ? [] : (packages?.formulae ?? []).filter { $0.contains(query) }.map { "formula:" + $0 }
            + (packages?.casks ?? []).filter { $0.contains(query) }.map { "cask:" + $0 }
        let exact = matches.filter { $0.hasSuffix(":" + query) }
        return LazyVStack(alignment:.leading,spacing:4) {
            if !query.isEmpty && matches.isEmpty && !loadingPackages && packages != nil {
                Text("검색 결과 없음").foregroundStyle(.secondary)
            } else {
                ForEach(exact + matches.filter { !exact.contains($0) },id:\.self) { row(package($0)) }
            }
        }
    }

    private func suggested(_ data: LibraryReply) -> some View {
        let ai = suggestions?.requestedTools ?? []
        let items = ai + (suggestions?.recommendations ?? []).filter { !ai.contains($0) }
        return VStack(alignment:.leading,spacing:6) {
            if !scopedError.isEmpty { Text(tr(scopedError)).foregroundStyle(.orange) }
            else if suggestions == nil { ProgressView().controlSize(.small) }
            else if items.isEmpty { Text("추천할 도구가 없습니다.").foregroundStyle(.secondary) }
            ForEach(items,id:\.self) { name in
                let tool = data.tools?.first { $0.id == name || $0.packageName == name }
                let token = tool?.packageName ?? name
                let source = ai.contains(name) ? tr("AI 제안") : tr("프로젝트")
                if ["swift","simctl"].contains(name), let tool { row(tool,source:source) }
                else if packages?.formulae?.contains(token) == true {
                    row(recommended(tool, key:"formula:" + token),source:source)
                } else if packages?.casks?.contains(token) == true {
                    row(recommended(tool, key:"cask:" + token),source:source)
                } else {
                    row(tool ?? DevTool(id:"manual:"+name,name:name,found:false),source:source)
                }
            }
        }.frame(maxWidth:.infinity,alignment:.leading)
        .task(id:scope) {
            suggestions = nil
            scopedError = ""
            var request = ["action":"toolchain","packages":"suggest"]
            if scope == "run" { request["run"] = run } else { request["folder"] = scope }
            do {
                let reply = try await libraryCall(request)
                if !Task.isCancelled { suggestions = reply }
            } catch { if !Task.isCancelled { scopedError = environmentError(error) } }
        }
    }

    private func recommended(_ tool: DevTool?, key: String) -> DevTool {
        let managed = package(key)
        if !managed.found, let tool, tool.found { return tool }
        return managed
    }

    @MainActor private func installCLI(_ tool: CLIInstaller) async {
        guard installing.isEmpty else { return }
        installing = "install-" + tool.rawValue
        error = ""
        var failure: String?
        do {
            try await tool.launch()
        } catch CLIInstaller.Failure.timeout {
            failure = tr("터미널에서 설치 상태를 확인하고 새로고침하세요.")
        } catch {
            failure = tr("설치하지 못했습니다. 터미널에서 오류를 확인하세요.")
        }
        installing = ""
        await refresh()
        if let failure { error = failure }
        else if error.isEmpty && data?.clients.first(where: { $0.key == tool.rawValue })?.version == nil {
            error = tr("설치 후 버전을 확인할 수 없습니다. 실행 경로를 확인하세요.")
        }
    }

    private func cliRow(_ cli: CLIUpdateStatus) -> some View {
        HStack(spacing:8) {
            BrandMark(key:cli.brand).frame(width:16)
            Text(verbatim:cli.name).foregroundStyle(.primary).fontWeight(.medium).frame(width:208,alignment:.leading)
            if let version = cli.version {
                Text(verbatim:version).monospacedDigit().foregroundStyle(.secondary)
            }
            Spacer(minLength:4)
            if cli.pending {
                Text(cli.state == "waiting" ? tr("작업 종료 후 업데이트") : tr("업데이트 중…"))
            } else if cli.available == true, let latest = cli.latest {
                if cli.state == "failed" { Image(systemName:"exclamationmark.triangle").foregroundStyle(.orange).help("업데이트 실패") }
                Text(verbatim:"→ " + latest).monospacedDigit()
                Button("업데이트") {
                    selected = DevTool(id:cli.key,name:cli.name,found:true)
                }.controlSize(.small).disabled(!installing.isEmpty)
            } else if cli.state == "unknown" { Text("확인 불가") }
            else if cli.version == nil, let installer = CLIInstaller(rawValue: cli.key) {
                if installing == "install-" + cli.key { Text(tr("설치 중")) }
                else {
                    Button("설치") { selected = DevTool(id: cli.key, name: cli.name, found: false) }
                        .controlSize(.small).disabled(!installing.isEmpty).help(installer.source)
                }
            }
            else if cli.latest == nil { Text("확인 불가") }
            else if cli.latest == cli.version { Text("최신 버전") }
            else { Text("설치 버전이 더 높음") }
        }.foregroundStyle(.secondary).frame(minHeight:24)
    }

    private var tools: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 12) {
                Text(tr(Endpoint.hostLabel)).fontWeight(.semibold)
                Spacer()
                if let progress = packageProgress, installing.hasPrefix("formula:") {
                    InstallProgressRow(progress: progress).frame(maxWidth: 246)
                }
                if !installing.isEmpty { ProgressView().controlSize(.small) }
                if section == 0, let enabled = data?.automaticCLI {
                    Toggle("CLI 자동 업데이트", isOn: Binding(get:{ enabled }, set:{ value in
                        Task { await refresh(auto:value) }
                    })).toggleStyle(.switch).controlSize(.small).disabled(!installing.isEmpty)
                      .help("실행 Mac에서 작업이 끝나면 새 CLI 버전을 설치합니다.")
                }
                Button { Task { await refresh(force:true); await loadPackages() } } label: {
                    Image(systemName:"arrow.clockwise").frame(width: 22, height: 22).contentShape(Rectangle())
                }.buttonStyle(.plain).disabled(!installing.isEmpty).help("새로고침").accessibilityLabel("새로고침")
            }.frame(minHeight: 24)
            if let data {
                HStack(spacing:12) {
                    Picker("개발 도구",selection:$section) {
                        Text("설치됨").tag(0)
                        Text("추천").tag(1)
                        Text("Homebrew").tag(2)
                    }.labelsHidden().pickerStyle(.segmented).frame(width:300,alignment:.leading)
                    Spacer()
                    if loadingPackages { ProgressView().controlSize(.small) }
                    if section == 1 {
                        Picker("프로젝트",selection:$scope) {
                            if run != nil { Text("현재 작업").tag("run") }
                            Text("일반").tag("")
                            ForEach(data.folders ?? []) { Text(verbatim:$0.name).tag($0.id) }
                        }.controlSize(.small).frame(width:208,alignment:.trailing)
                    } else {
                        TextField(section == 0 ? tr("도구 및 시스템 명령어 검색") : tr("패키지 검색"),text:$toolSearch)
                            .textFieldStyle(.roundedBorder).controlSize(.small).frame(width:208)
                    }
                }.frame(height:26).onChange(of:section) { _,_ in toolSearch = "" }
                Divider()
                if !data.clients.isEmpty && section == 0 && toolSearch.isEmpty {
                    VStack(spacing: 2) {
                        ForEach(data.clients, id: \.key) { cli in cliRow(cli) }
                    }
                    Divider()
                }
                let query = toolSearch.trimmingCharacters(in:.whitespacesAndNewlines).lowercased()
                ScrollView {
                    VStack(alignment:.leading,spacing:6) {
                        if data.brew != true {
                            Text("실행 Mac에 Homebrew가 필요합니다.").font(.caption).foregroundStyle(.secondary)
                        }
                        if section == 0 { installed(data,query:query) }
                        else if section == 1 { suggested(data) }
                        else if data.brew == true { search(query) }
                    }.frame(maxWidth:.infinity,alignment:.leading)
                        .padding(.trailing, NSScroller.preferredScrollerStyle == .overlay ? 18 : 0)
                }
                .id(String(section) + toolSearch)
                .scrollBounceBehavior(.basedOnSize)
                .padding(.trailing, NSScroller.preferredScrollerStyle == .overlay ? -18 :
                    -NSScroller.scrollerWidth(for: .regular, scrollerStyle: .legacy))
                if section == 0, let worker = data.worker {
                    Divider()
                    HStack {
                        Text("기기 검사 실행기")
                        Spacer()
                        Text(worker ? tr("연결 설정됨") : tr("미설정"))
                    }.foregroundStyle(.secondary).frame(minHeight: 22)
                }
            }
            if !error.isEmpty { Text(tr(error)).foregroundStyle(.orange).lineLimit(3) }
            if data == nil { Spacer(minLength: 0) }
        }.font(.callout)
    }
    private var display: some View {
        VStack(alignment:.leading, spacing:16) {
            SwiftUI.Group {
                providerToggle("CLAUDE", "Claude Code")
                providerToggle("CODEX", "Codex")
                providerToggle("ANTIGRAVITY", "Antigravity · Gemini")
                switchRow("Antigravity · Claude / GPT 추가 표시", $showSharedPool)
                    .disabled(!s.enabled.contains("ANTIGRAVITY"))
            }
            Divider()
            switchRow("서비스 로고 표시", $installedIcons)
                .onChange(of:installedIcons) { _, _ in s.update() }
            HStack {
                Text("작업 연결망 위치")
                Spacer()
                Picker("작업 연결망 위치", selection: $network) {
                    Text("대화 위").tag(NetworkPlace.stage)
                    Text("대화 뒤 배경").tag(NetworkPlace.behind)
                    Text("표시 안 함").tag(NetworkPlace.hidden)
                }.labelsHidden().fixedSize()
            }.frame(height: 24)
            switchRow("메뉴 막대 간략히 표시", $s.compact)
            Divider()
            ModelHistoryView()
        }.toggleStyle(.switch).controlSize(.small)
    }
    private var launchAtLogin: Binding<Bool> {
        Binding(get:{ login }, set:{ on in
            do {
                if on { try SMAppService.mainApp.register() }
                else { try SMAppService.mainApp.unregister() }
                login = SMAppService.mainApp.status == .enabled
                loginError = login != on
            } catch { loginError = true }
        })
    }
    private var application: some View {
        Grid(alignment:.topLeading,horizontalSpacing:18,verticalSpacing:14) {
            GridRow(alignment:.center) {
                Text("화면 모드")
                    #if ENVIRONMENT_CONTRACT
                    .measureControl("appearance-label")
                    #endif
                Picker("화면 모드",selection:$appearance) {
                    Text("라이트 모드").tag("light")
                    Text("다크 모드").tag("dark")
                    Text("자동").tag("system")
                }.labelsHidden().pickerStyle(.segmented)
                .help("자동은 Mac의 화면 모드를 따릅니다.")
                #if ENVIRONMENT_CONTRACT
                .measureControl("appearance")
                #endif
                .onChange(of:appearance) { _, value in AppAppearance.apply(value) }
            }
            GridRow(alignment: .firstTextBaseline) {
                Text("언어")
                    #if ENVIRONMENT_CONTRACT
                    .measureControl("language-label")
                    #endif
                VStack(alignment:.leading,spacing:6) {
                    Picker("언어",selection:$language) {
                        Text("시스템 설정").tag("system")
                        Text("한국어").tag("ko")
                        Text("English").tag("en")
                    }.labelsHidden().pickerStyle(.segmented).onChange(of:language) { _,code in
                        if code == "system" { UserDefaults.standard.removeObject(forKey:"AppleLanguages") }
                        else { UserDefaults.standard.set([code], forKey:"AppleLanguages") }
                    }
                    #if ENVIRONMENT_CONTRACT
                    .measureControl("language")
                    #endif
                    if language != Self.initialLanguage {
                        Text("다시 열면 적용됩니다.").font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
            Divider().gridCellColumns(2)
            GridRow(alignment: .firstTextBaseline) {
                Text("시스템")
                VStack(alignment:.leading,spacing:10) {
                    Toggle("작업 및 사용량 알림", isOn:Binding(get:{ alerts }, set:{ JobAlerts.shared.enable($0) }))
                    Toggle("로그인 시 실행", isOn:launchAtLogin)
                    if loginError {
                        Text("시스템 설정에서 로그인 항목을 확인하세요.").font(.caption).foregroundStyle(.orange)
                    }
                }.toggleStyle(.checkbox)
            }
            Divider().gridCellColumns(2)
            GridRow(alignment: .firstTextBaseline) {
                Text("업데이트")
                Toggle("자동 업데이트",isOn:$automatic).toggleStyle(.checkbox)
                    .help("시작할 때 새 버전을 확인하고 서명 검증 후 종료할 때 설치합니다.")
                    .onChange(of:automatic) { _,value in
                        if value { updater.check() } else { updater.cancelAutomatic() }
                    }
            }
            GridRow(alignment: .firstTextBaseline) {
                Text("버전")
                VStack(alignment:.leading,spacing:6) {
                    HStack {
                        Text(Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "—")
                            .monospacedDigit()
                        Spacer()
                        if updater.busy { ProgressView().controlSize(.small) }
                        if !updater.ready {
                            Button("업데이트 확인") { updater.check(manual:true) }.disabled(updater.busy)
                                #if ENVIRONMENT_CONTRACT
                                .measureControl("update")
                                #endif
                        }
                    }
                    if !updater.status.isEmpty {
                        Text(updater.status).font(.caption).foregroundStyle(.secondary)
                            .fixedSize(horizontal:false,vertical:true)
                    }
                }
            }
        }
    }
    var body: some View {
        VStack(spacing:0) {
            Picker("설정",selection:$tab) {
                Text("일반").tag(0)
                Text("사용량").tag(1)
                Text("AI 및 모델").tag(2)
                Text("개발 환경").tag(3)
            }.labelsHidden().pickerStyle(.segmented).frame(width:490).padding(.vertical,16)
            Divider()
            ZStack(alignment:.top) {
                if tab == 0 {
                    application.frame(width: 624).padding(.top, 16)
                        .onAppear { login = SMAppService.mainApp.status == .enabled }
                } else if tab == 1 {
                    display.frame(width: 624).padding(.top, 16)
                } else if tab == 3 {
                    tools.frame(width: 624, height: 364).padding(.top,16)
                        .task {
                            if installing.isEmpty { await refresh(); await loadPackages() }
                        }
                        .task(id:data?.pendingCLI) {
                            while !Task.isCancelled && data?.pendingCLI == true {
                                try? await Task.sleep(for:.seconds(6))
                                if Task.isCancelled { break }
                                if data?.pendingCLI == true && installing.isEmpty { await refresh() }
                            }
                        }
                }
                // Retain edits when switching tabs without fetching models on window open.
                if openedModels {
                    ModelEditor(active:tab == 2).opacity(tab == 2 ? 1 : 0)
                        .disabled(tab != 2).allowsHitTesting(tab == 2).accessibilityHidden(tab != 2)
                }
            }.frame(width:672,height:396,alignment:.top)
        }.frame(width:672)
        .onAppear {
            if run != nil || folder != nil {
                scope = folder ?? "run"
                section = 1
                tab = 3
            }
        }
        .onChange(of:tab) { _, value in if value == 2 { openedModels = true } }
        .alert(item:$selected) { tool in
            if ["claude","codex","agy"].contains(tool.id) {
                if !tool.found, let installer = CLIInstaller(rawValue: tool.id) {
                    return Alert(title:Text(tr("설치") + " · " + tool.name),
                        message:Text(verbatim:installer.target + "\n" + tr("터미널에서 공식 설치 프로그램을 실행합니다.") + "\n" + installer.source),
                        primaryButton:.default(Text("설치")) { Task { await installCLI(installer) } },
                        secondaryButton:.cancel())
                }
                return Alert(title:Text("CLI를 업데이트할까요?"),
                      message:Text(verbatim:Endpoint.hostLabel + " · " + tool.name + "\n" + tr("진행 중인 작업이 끝나면 업데이트합니다. 저장한 모델은 유지됩니다.")),
                      primaryButton:.default(Text("업데이트")) { Task { await refresh(tool.id) } },
                      secondaryButton:.cancel())
            }
            let action = tr(tool.found ? "업데이트" : "설치")
            var target = tr(Endpoint.hostLabel) + " · " + tool.channel + " · " + tool.name
            for key in tool.confirmedVersions.keys.sorted() {
                target += "\n" + tr("업데이트") + " · " + key + " → " + (tool.confirmedVersions[key] ?? "")
            }
            return Alert(title:Text(action + " · " + tool.name),
                message:Text(target + "\n" + tr("패키지와 의존성이 변경됩니다. 설치 스크립트가 실행될 수 있습니다.")),
                primaryButton:.default(Text(action)) { Task { await apply(tool) } },secondaryButton:.cancel())
        }
    }
}
