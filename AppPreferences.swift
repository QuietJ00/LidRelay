import ServiceManagement
import SwiftUI
import AppKit

struct DevTool: Decodable, Identifiable {
    let id, name: String
    let found: Bool
    var relevant: Bool
    let installable: Bool
}

func tr(_ key: String) -> String { NSLocalizedString(key, comment: "") }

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
    func show(run: String? = nil) {
        guard let store = (NSApp.delegate as? AppDelegate)?.store else { return }
        if let window, run == nil, window.isVisible {
            NSApp.activate(ignoringOtherApps:true)
            window.makeKeyAndOrderFront(nil)
            return
        }
        let w = window ?? NSWindow(contentRect:NSRect(x:0,y:0,width:672,height:454),
                                   styleMask:[.titled,.closable], backing:.buffered, defer:false)
        let controller=NSHostingController(rootView:EnvironmentEditor(run:run, s:store))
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

private struct EnvironmentEditor: View {
    let run: String?
    @ObservedObject var s: Store
    @PanelState private var openedModels = false
    @AppStorage("jobAlerts") private var alerts = false
    @AppStorage("showSharedPool") private var showSharedPool = true
    @PanelState private var login = SMAppService.mainApp.status == .enabled
    @PanelState private var loginError = false
    @AppStorage("installedIcons") private var installedIcons = true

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
    @PanelState private var selected: DevTool?
    @PanelState private var tab = 0
    @AppStorage("interfaceLanguage") private var language = "system"
    @AppStorage(AppAppearance.key) private var appearance = "system"
    @AppStorage("automaticUpdates") private var automatic = false
    @ObservedObject private var updater = AppUpdater.shared

    private func refresh(_ key: String = "", auto: Bool? = nil, force: Bool = false) async {
        guard installing.isEmpty else { return }
        var request = ["action":"toolchain"]
        request["run"] = run
        if let auto {
            request = ["action":"toolchain","automatic":String(auto),"confirm":String(auto)]
        } else if force {
            request = ["action":"toolchain","check":"refresh"]
        } else if ["claude","codex","agy"].contains(key) {
            request = ["action":"toolchain","update":key,"confirm":key]
        } else if !key.isEmpty {
            request["install"] = key
            request["confirm"] = key
        }
        installing = key.isEmpty ? "scan" : key
        error = ""
        defer { installing = "" }
        do {
            var reply = try await libraryCall(request)
            if run != nil, request["run"] == nil {
                let related = Set(data?.tools?.filter(\.relevant).map(\.id) ?? [])
                reply.tools = reply.tools?.map { tool in
                    var updated = tool
                    updated.relevant = related.contains(tool.id)
                    return updated
                }
            }
            data = reply
        }
        catch { self.error = error.localizedDescription }
    }

    @PanelState private var showUnavailable = false
    @PanelState private var toolSearch = ""

    private func row(_ tool: DevTool) -> some View {
        HStack(spacing: 8) {
            Image(systemName: tool.found ? "checkmark.circle.fill" : "minus.circle")
                .foregroundStyle(tool.found ? Color.green : Color.secondary)
                .frame(width: 16)
            Text(verbatim: tool.name).lineLimit(1).truncationMode(.middle).help(Text(verbatim: tool.name))
            Spacer(minLength: 8)
            if !tool.found && tool.installable {
                Button("설치") { selected = tool }.controlSize(.small).disabled(!installing.isEmpty)
            } else {
                Text(tool.found ? tr("감지됨") : tr("미감지")).foregroundStyle(.secondary)
            }
        }.frame(minHeight: 24)
    }

    private func cliRow(_ cli: CLIUpdateStatus) -> some View {
        HStack(spacing:8) {
            BrandMark(key:cli.brand).frame(width:16)
            Text(verbatim:cli.name).foregroundStyle(.primary).fontWeight(.medium).frame(width:106,alignment:.leading)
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
                    selected = DevTool(id:cli.key,name:cli.name,found:true,relevant:false,installable:false)
                }.controlSize(.small).disabled(!installing.isEmpty)
            } else if cli.state == "unknown" { Text("확인 불가") }
            else if cli.version == nil { Text("미감지") }
            else if cli.latest == nil { Text("확인 불가") }
            else if cli.latest == cli.version { Text("최신 버전") }
            else { Text("설치 버전이 더 높음") }
        }.foregroundStyle(.secondary).frame(minHeight:24)
    }

    private func developerTools(_ data: LibraryReply) -> some View {
        let query = toolSearch.trimmingCharacters(in: .whitespacesAndNewlines)
        let matches = (data.tools ?? []).filter {
            query.isEmpty || $0.name.localizedCaseInsensitiveContains(query) ||
                (!$0.id.hasPrefix("path:") && $0.id.localizedCaseInsensitiveContains(query))
        }
        let system = query.isEmpty ? [] : (data.systemCommands ?? []).filter { $0.localizedCaseInsensitiveContains(query) }
        let related = matches.filter(\.relevant)
        let detected = matches.filter { !$0.relevant && $0.found }
        let optional = matches.filter { !$0.relevant && !$0.found }
        return LazyVStack(alignment: .leading, spacing: 4) {
            if !related.isEmpty {
                Text("프로젝트 관련 도구").font(.caption).foregroundStyle(.secondary)
                ForEach(related) { row($0) }
                Divider().padding(.vertical, 6)
            }
            if !optional.isEmpty {
                if query.isEmpty {
                    Button { showUnavailable.toggle() } label: {
                        HStack(spacing: 8) {
                            Image(systemName: showUnavailable ? "chevron.down" : "chevron.right")
                                .font(.caption.weight(.medium)).frame(width: 16)
                            Text("추가 개발 도구")
                            Text(verbatim: String(optional.count)).monospacedDigit()
                        }.foregroundStyle(.secondary).frame(minHeight: 24)
                    }.buttonStyle(.plain)
                }
                if showUnavailable || !query.isEmpty {
                    ForEach(optional) { row($0) }
                }
            }
            if matches.contains(where: { !$0.found && !$0.installable && ($0.relevant || showUnavailable || !query.isEmpty) }) {
                Text(data.brew == true ? tr("설치 버튼이 없는 도구는 실행 Mac에서 직접 설정하세요.") :
                    tr("실행 Mac에서 Homebrew를 찾지 못했습니다. 일부 도구의 설치 버튼을 사용하려면 Homebrew가 필요합니다."))
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            ForEach(detected) { row($0) }
            if !system.isEmpty {
                Text("시스템 명령어").font(.caption).foregroundStyle(.secondary)
                ForEach(system, id: \.self) { name in
                    row(DevTool(id: "system:" + name, name: name, found: true, relevant: false, installable: false))
                }
            }
            if matches.isEmpty && system.isEmpty {
                Text("실행 경로에서 도구를 찾지 못했습니다.").foregroundStyle(.secondary)
            }
        }
    }

    private var tools: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 12) {
                Text(tr(Endpoint.hostLabel)).fontWeight(.semibold)
                Spacer()
                if !installing.isEmpty { ProgressView().controlSize(.small) }
                if let enabled = data?.automaticCLI {
                    Toggle("CLI 자동 업데이트", isOn: Binding(get:{ enabled }, set:{ value in
                        Task { await refresh(auto:value) }
                    })).toggleStyle(.switch).controlSize(.small).disabled(!installing.isEmpty)
                      .help("실행 Mac에서 작업이 끝나면 새 CLI 버전을 설치합니다.")
                }
                Button { Task { await refresh(force:true) } } label: {
                    Image(systemName:"arrow.clockwise").frame(width: 22, height: 22).contentShape(Rectangle())
                }.buttonStyle(.plain).disabled(!installing.isEmpty).help("새로고침").accessibilityLabel("새로고침")
            }.frame(minHeight: 24)
            if let data {
                if !data.clients.isEmpty {
                    VStack(spacing: 2) {
                        ForEach(data.clients, id: \.key) { cli in cliRow(cli) }
                    }
                    Divider()
                }
                HStack {
                    Text("개발 도구").fontWeight(.semibold)
                    Text(verbatim: String(data.tools?.filter(\.found).count ?? 0))
                        .monospacedDigit().foregroundStyle(.secondary)
                    Spacer()
                    TextField("도구 및 시스템 명령어 검색", text: $toolSearch)
                        .textFieldStyle(.roundedBorder).controlSize(.small).frame(width: 208)
                }
                ScrollView {
                    developerTools(data)
                        .padding(.trailing, NSScroller.preferredScrollerStyle == .overlay ? 18 : 0)
                }
                .id(toolSearch)
                .scrollBounceBehavior(.basedOnSize)
                .padding(.trailing, NSScroller.preferredScrollerStyle == .overlay ? -18 :
                    -NSScroller.scrollerWidth(for: .regular, scrollerStyle: .legacy))
                if let worker = data.worker {
                    Divider()
                    HStack {
                        Text("기기 검사 실행기")
                        Spacer()
                        Text(worker ? tr("연결 설정됨") : tr("미설정"))
                    }.foregroundStyle(.secondary).frame(minHeight: 22)
                }
            }
            if !error.isEmpty { Text(error).foregroundStyle(.orange).lineLimit(3) }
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
            switchRow("메뉴 막대 간략히 표시", $s.compact)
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
                Picker("화면 모드",selection:$appearance) {
                    Text("라이트 모드").tag("light")
                    Text("다크 모드").tag("dark")
                    Text("자동").tag("system")
                }.labelsHidden().pickerStyle(.segmented)
                .help("자동은 Mac의 화면 모드를 따릅니다.")
                .onChange(of:appearance) { _, value in AppAppearance.apply(value) }
            }
            GridRow(alignment: .firstTextBaseline) {
                Text("언어")
                VStack(alignment:.leading,spacing:6) {
                    Picker("언어",selection:$language) {
                        Text("시스템 설정").tag("system")
                        Text("한국어").tag("ko")
                        Text("English").tag("en")
                    }.labelsHidden().pickerStyle(.segmented).onChange(of:language) { _,code in
                        if code == "system" { UserDefaults.standard.removeObject(forKey:"AppleLanguages") }
                        else { UserDefaults.standard.set([code], forKey:"AppleLanguages") }
                    }
                    Text("언어 변경은 앱을 다시 열면 적용됩니다.")
                        .font(.caption).foregroundStyle(.secondary)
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
                VStack(alignment:.leading,spacing:6) {
                    Toggle("자동 업데이트",isOn:$automatic).toggleStyle(.checkbox)
                        .onChange(of:automatic) { _,value in
                            if value { updater.check() } else { updater.cancelAutomatic() }
                        }
                    Text("시작할 때 새 버전을 확인하고 서명 검증 후 종료할 때 설치합니다.")
                        .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal:false,vertical:true)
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
                        Button("업데이트 확인") { updater.check(manual:true) }.disabled(updater.busy)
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
                            if installing.isEmpty { await refresh() }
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
        .onAppear { if run != nil { tab = 3 } }
        .onChange(of:tab) { _, value in if value == 2 { openedModels = true } }
        .alert(item:$selected) { tool in
            if ["claude","codex","agy"].contains(tool.id) {
                return Alert(title:Text("CLI를 업데이트할까요?"),
                      message:Text(verbatim:Endpoint.hostLabel + " · " + tool.name + "\n" + tr("진행 중인 작업이 끝나면 업데이트합니다. 저장한 모델은 유지됩니다.")),
                      primaryButton:.default(Text("업데이트")) { Task { await refresh(tool.id) } },
                      secondaryButton:.cancel())
            }
            return Alert(title:Text("실행 Mac에 설치할까요?"),
                  message:Text(verbatim:"brew install --formula " + tool.id + "\n" + tr("공용 개발 도구와 의존성이 추가됩니다.")),
                  primaryButton:.default(Text("설치")) { Task { await refresh(tool.id) } },
                  secondaryButton:.cancel())
        }
    }
}
