import SwiftUI
import AppKit

struct DevTool: Decodable, Identifiable {
    let id, name: String
    let found, relevant, installable: Bool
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
        let w = window ?? NSWindow(contentRect:NSRect(x:0,y:0,width:470,height:450),
                                   styleMask:[.titled,.closable], backing:.buffered, defer:false)
        let controller=NSHostingController(rootView:EnvironmentEditor(run:run))
        controller.sizingOptions = [.preferredContentSize]
        w.contentViewController = controller
        w.title = tr("환경 및 앱 설정")
        w.isReleasedWhenClosed = false
        if window == nil { w.center() }
        window = w
        NSApp.activate(ignoringOtherApps:true)
        w.makeKeyAndOrderFront(nil)
    }
}

private struct EnvironmentEditor: View {
    let run: String?
    @PanelState private var data: LibraryReply?
    @PanelState private var error = ""
    @PanelState private var installing = ""
    @PanelState private var selected: DevTool?
    @PanelState private var tab = 0
    @AppStorage("interfaceLanguage") private var language = "system"
    @AppStorage(AppAppearance.key) private var appearance = "system"
    @AppStorage("automaticUpdates") private var automatic = false
    @ObservedObject private var updater = AppUpdater.shared

    private func refresh(_ key: String = "") async {
        var request = ["action":"toolchain"]
        request["run"] = run
        if !key.isEmpty { request["install"] = key; request["confirm"] = key }
        installing = key.isEmpty ? "scan" : key
        error = ""
        defer { installing = "" }
        do { data = try await libraryCall(request) }
        catch { self.error = error.localizedDescription }
    }

    private func row(_ tool: DevTool) -> some View {
        HStack(spacing: 9) {
            Image(systemName:tool.found ? "checkmark.circle.fill" : "circle").frame(width:16)
                .foregroundStyle(tool.found ? Color.green : Color.secondary)
            Text(tool.name)
            Spacer()
            if !tool.found && tool.installable {
                Button("설치") { selected = tool }.controlSize(.small).disabled(!installing.isEmpty)
            } else { Text(tool.found ? tr("감지됨") : tr("직접 설정")).foregroundStyle(.secondary).font(.caption) }
        }.frame(height:25)
    }
    private var tools: some View {
        VStack(alignment:.leading, spacing:10) {
            HStack {
                Text(Endpoint.hostLabel).fontWeight(.medium)
                Spacer()
                if !installing.isEmpty { ProgressView().controlSize(.small) }
                Button { Task { await refresh() } } label: { Image(systemName:"arrow.clockwise") }
                    .buttonStyle(.plain).disabled(!installing.isEmpty).help("새로고침")
            }
            if let data {
                let all = data.tools ?? []
                ScrollView {
                    VStack(alignment:.leading, spacing:4) {
                        if all.contains(where: \.relevant) {
                            Text("프로젝트 관련 도구").font(.caption).foregroundStyle(.secondary)
                            ForEach(all.filter(\.relevant)) { row($0) }
                            Divider().padding(.vertical,4)
                        }
                        ForEach(all.filter { !$0.relevant }) { row($0) }
                    }.padding(.trailing,16)
                }
                Divider()
                Text(data.worker == true ? tr("격리 실행기 연결 설정됨") : tr("격리 실행기 미설정 · 기기 검사는 별도 환경 필요"))
                if data.brew != true { Text("자동 설치에는 실행 Mac의 Homebrew가 필요합니다.") }
            }
            if !error.isEmpty { Text(error).foregroundStyle(.orange).lineLimit(3) }
            Spacer(minLength:0)
        }.font(.callout)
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
            GridRow {
                Text("언어").padding(.top,3)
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
            GridRow {
                Text("업데이트").padding(.top,1)
                VStack(alignment:.leading,spacing:6) {
                    Toggle("자동 업데이트",isOn:$automatic).toggleStyle(.checkbox)
                        .onChange(of:automatic) { _,value in
                            if value { updater.check() } else { updater.cancelAutomatic() }
                        }
                    Text("시작할 때 새 버전을 확인하고 서명 검증 후 종료할 때 설치합니다.")
                        .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal:false,vertical:true)
                }
            }
            GridRow {
                Text("버전").padding(.top,3)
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
        VStack(spacing:18) {
            Picker("",selection:$tab) {
                Text("개발 환경").tag(0)
                Text("앱 설정").tag(1)
            }.labelsHidden().pickerStyle(.segmented).fixedSize()
            if tab == 0 { tools.frame(height:364) } else { application }
        }.padding(20).frame(width:470).fixedSize(horizontal:false,vertical:true)
        .task { await refresh() }
        .alert(item:$selected) { tool in
            Alert(title:Text("실행 Mac에 설치할까요?"),
                  message:Text(verbatim:"brew install --formula " + tool.id + "\n" + tr("공용 개발 도구와 의존성이 추가됩니다.")),
                  primaryButton:.default(Text("설치")) { Task { await refresh(tool.id) } },
                  secondaryButton:.cancel())
        }
    }
}
