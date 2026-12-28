import AppKit
import SwiftUI
import ServiceManagement

extension View {
    /// An icon-only control: the tooltip is also what VoiceOver reads.
    func named(_ name: LocalizedStringKey) -> some View { help(name).accessibilityLabel(name) }
}
/// Asks before edits are thrown away. Nothing is asked when nothing changed.
@MainActor func discardConfirmed(_ changed: Bool) -> Bool {
    guard changed else { return true }
    let alert = NSAlert()
    alert.messageText = tr("저장하지 않은 변경 내용을 버릴까요?")
    alert.addButton(withTitle: tr("계속 편집"))
    alert.addButton(withTitle: tr("버리기")).hasDestructiveAction = true
    return alert.runModal() == .alertSecondButtonReturn
}
struct WindowRow: Codable {
    let window:String, remaining:Double, reset:Double?, text:String?
}
struct Group: Codable {
    let key:String, title:String, rows:[WindowRow]
    /// The last lookup failed: `rows` holds the previous reading, or nothing.
    var stale:Bool? = nil
    /// Known windows first, then any other limit the provider reports.
    var ordered:[WindowRow] {
        let known=["5시간","주간"]
        return known.compactMap(row)+rows.filter{!known.contains($0.window)}
    }
    func row(_ w:String)->WindowRow? { rows.first{$0.window==w} }
}
struct Job: Equatable, Codable, Identifiable {
    let id:String, name:String, status:String, label:String, phase:String, cycle:Int, max:Int, wake:Double?, provider:String?, start:Double
    let archived:Bool?, parent:String?
    var active:Bool { ["running","waiting_reset","queued"].contains(status) }
}
struct Packet: Codable { let jobs:[Job]?, skipped:Int?, groups:[Group]? }
func stamp(_ date:Date?,_ format:String="HH:mm")->String {
    guard let date=date else {return "—"}
    let f=DateFormatter();f.locale=Locale(identifier:"en_US_POSIX");f.dateFormat=format
    return f.string(from:date)
}
func pct(_ p:Double)->String {
    if p>0 && p<0.1 {return "<0.1%"}
    if p<100 && p>99.9 {return ">99.9%"}
    return String(format:"%.1f",p).replacingOccurrences(of:".0",with:"")+"%"
}
private final class ProcessStreams {
    // Each field has one writer. The caller reads them only after group.wait().
    var diagnostics = Data()
    var uploadFailed = false
}

/// A worker that ends early must fail the upload, not terminate the app with SIGPIPE.
func uploadPipe() -> Pipe {
    let pipe = Pipe()
    _ = fcntl(pipe.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
    return pipe
}

/// Lets the person stop one long upload. The receipt check later decides whether it arrived.
final class UploadControl: @unchecked Sendable {
    static let shared = UploadControl()
    private let lock = NSLock()
    private var processes: [String: Process] = [:]
    private var stopped = Set<String>()
    func isStopped(_ key: String) -> Bool { lock.withLock { stopped.contains(key) } }
    /// The stop can arrive before the process starts.
    func begin(_ process: Process, key: String) {
        lock.withLock {
            processes[key] = process
            if stopped.contains(key) { process.terminate() }
        }
    }
    func end(_ key: String) { lock.withLock { processes[key] = nil } }
    func cancel(_ key: String) {
        lock.withLock {
            stopped.insert(key)
            if let process = processes[key], process.isRunning { process.terminate() }
        }
    }
}

/// Reasons the runner gives for a download. Any other diagnostics stay out of the interface.
func runnerIssue(_ mode: String, _ diagnostics: String) -> String? {
    guard mode == "download" else { return nil }
    let known = ["프로젝트 ZIP을 만들 수 없습니다. 결과 파일과 원본 기록을 확인하세요.",
                 "프로젝트가 1GB를 넘어 ZIP으로 만들 수 없습니다."]
    let lines = diagnostics.split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) }
    return known.first { lines.contains($0) }
}
func fetch(_ mode:String, body:Data?=nil, uploadKey:String?=nil, preview:PreviewPipe?=nil, upload:((FileHandle) throws -> Void)?=nil, receive:((Data) throws -> Void)?=nil)->(Data?,String?) {
    if let data = RelaySession.shared.read(mode, body: body) { return (data,nil) }
    if let uploadKey, UploadControl.shared.isStopped(uploadKey) { return (nil, tr("전송을 중지했습니다.")) }
    let p=Process(),out=Pipe(),err=Pipe()
    if let error = Endpoint.prepare(p, mode: mode) { return (nil, error) }
    let input=uploadPipe()
    if body != nil {p.standardInput=input} else {p.standardInput=FileHandle.nullDevice}
    p.standardOutput=out;p.standardError=err
    do {try p.run()} catch {return(nil,"실행기 시작 실패")}
    if let uploadKey { UploadControl.shared.begin(p, key: uploadKey) }
    defer { if let uploadKey { UploadControl.shared.end(uploadKey) } }
    let timeout = ["submit", "download", "upgrade zip"].contains(mode) ? 1800 : (mode == "plan" ? 1850 : (mode == "toolchain" && body.flatMap { try? JSONSerialization.jsonObject(with:$0) as? [String:Any] }?["install"] != nil ? 930 : (mode == "jobs" ? 18 : 42)))
    DispatchQueue.global().asyncAfter(deadline: .now() + .seconds(timeout)) { [weak p] in
        if let p, p.isRunning { p.terminate() }
    }
    // Drain diagnostics even when a worker is blocked reading a large attachment.
    let streams = ProcessStreams()
    let group = DispatchGroup()
    DispatchQueue.global(qos: .utility).async(group: group) {
        let reader = err.fileHandleForReading
        while let block = try? reader.read(upToCount: 16384), !block.isEmpty {
            streams.diagnostics.append(block.prefix(16384 - streams.diagnostics.count))
        }
    }
    if let body {
        DispatchQueue.global(qos: .utility).async(group: group) {
            let writer = input.fileHandleForWriting
            defer { if let preview { preview.hold(writer) } else { try? writer.close() } }
            do {
                try writer.write(contentsOf: body)
                if preview != nil { try writer.write(contentsOf: Data([10])) }
                try upload?(writer)
            } catch {
                streams.uploadFailed = true
            }
        }
    }
    var data=Data()
    if let receive {
        do {
            while let block=try out.fileHandleForReading.read(upToCount:1024*1024), !block.isEmpty {
                try receive(block)
            }
        } catch {
            try? out.fileHandleForReading.close()
            if p.isRunning { p.terminate() }
            p.waitUntilExit()
            group.wait()
            return (nil,"결과 파일의 크기와 저장 공간을 확인하세요.")
        }
    } else {
        data=out.fileHandleForReading.readDataToEndOfFile()
    }
    p.waitUntilExit()
    group.wait()
    #if !LOCAL_ONLY
    if p.terminationStatus == 255 {
        return (nil, Endpoint.issue(255, String(decoding: streams.diagnostics, as: UTF8.self)))
    }
    #endif
    if streams.uploadFailed {
        return (nil, "전송이 중단됐습니다. 작업 목록과 첨부 파일을 확인하세요.")
    }
    if p.terminationStatus==0 {return(data,nil)}
    if let reason = runnerIssue(mode, String(decoding: streams.diagnostics, as: UTF8.self)) { return (nil, reason) }
    #if LOCAL_ONLY
    return (nil, "로컬 실행기 응답 오류")
    #else
    let error = String(decoding: streams.diagnostics, as: UTF8.self)
    return (nil, Endpoint.issue(p.terminationStatus, error))
    #endif
}
final class Store:ObservableObject {
    static let providerKeys=["CLAUDE","CODEX","ANTIGRAVITY"]
    private let defaults:UserDefaults
    private let fetchMode:(String)->(Data?,String?)
    private var pendingUsage=Set<String>()
    @Published var jobs:[Job]=[]
    @Published var groups:[Group]=[]
    @Published var last=[String:Date]()
    @Published var errors=[String:String]()
    @Published var busy=Set<String>()
    @Published var skipped=0
    @Published private(set) var enabled:Set<String>
    @Published var compact=UserDefaults.standard.bool(forKey:"compact") {didSet{UserDefaults.standard.set(compact,forKey:"compact");update()}}
    var update:()->Void={}
    var count:Int {jobs.filter{$0.active}.count}
    var problem:String? {errors["jobs"] ?? errors["usage"]}
    #if !LOCAL_ONLY
    @Published private(set) var authenticating = false
    @MainActor static func authenticationAlert(_ host: String, defaults: UserDefaults = .standard) -> NSAlert {
        let alert = NSAlert()
        alert.messageText = String(format: tr("‘%@’에 SSH로 연결할까요?"), host)
        alert.informativeText = tr("터미널에서 키 암호를 입력하세요. 저장하지 않으면 새 키는 1시간만 등록됩니다.")
        alert.showsSuppressionButton = true
        alert.suppressionButton?.title = tr("이 Mac의 키체인에 저장")
        alert.suppressionButton?.state = (Endpoint.remembers(host, defaults: defaults) ?? true) ? .on : .off
        alert.addButton(withTitle: tr("터미널 열기"))
        alert.addButton(withTitle: tr("취소"))
        return alert
    }

    @MainActor func authenticateSSH(issue: String? = nil, finished: @escaping @MainActor () -> Void = {}) {
        guard !authenticating, (issue ?? problem) == Endpoint.authIssue, let host = Endpoint.host else { return }
        let alert = Self.authenticationAlert(host)
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        let remember = alert.suppressionButton?.state == .on
        authenticating = true
        Task {
            defer {
                authenticating = false
                RelaySession.shared.reset()
                refreshAfterChange()
                finished()
                if busy.contains("usage") { pendingUsage.formUnion(enabled) } else { refresh("usage") }
            }
            do { try await Endpoint.authenticate(host, remember: remember) }
            catch {
                let failure = NSAlert()
                switch error {
                case Endpoint.AuthenticationError.failed:
                    failure.messageText = tr("SSH 인증을 확인하지 못했습니다. 터미널에서 결과를 확인하세요.")
                case Endpoint.AuthenticationError.timedOut:
                    failure.messageText = tr("SSH 인증 시간이 지났습니다. 다시 시도하세요.")
                default: failure.messageText = tr("터미널을 열지 못했습니다.")
                }
                failure.addButton(withTitle: tr("확인"))
                failure.runModal()
            }
        }
    }
    #endif
    var sshDisconnected:Bool {
        #if LOCAL_ONLY
        return false
        #else
        return errors.values.contains("연결 안 됨 · SSH 연결 확인")
        #endif
    }
    init(defaults:UserDefaults = UserDefaults(suiteName: "org.lidrelay.cache." + Endpoint.storage.replacingOccurrences(of: "/", with: ".")) ?? .standard,fetchMode:@escaping (String)->(Data?,String?) = {fetch($0)}){
        self.defaults=defaults
        self.fetchMode=fetchMode
        let saved=defaults.stringArray(forKey:"enabledProviders") ?? Store.providerKeys
        enabled=Set(saved).intersection(Store.providerKeys)
        for m in ["jobs","usage"] {
            if let d=defaults.data(forKey:m),let t=defaults.object(forKey:m+"Time") as? Date { _=accept(m,d,t) }
        }
    }
    func setEnabled(_ key:String,_ on:Bool){
        guard Store.providerKeys.contains(key),enabled.contains(key) != on else {return}
        if on {
            enabled.insert(key)
            if busy.contains("usage") {pendingUsage.insert(key)}
        } else {
            enabled.remove(key)
            pendingUsage.remove(key)
        }
        defaults.set(Store.providerKeys.filter{enabled.contains($0)},forKey:"enabledProviders")
        groups=groups.filter{enabled.contains($0.key)}
        if enabled.isEmpty {errors["usage"]=nil}
        update()
        if on {refresh("usage")}
    }
    func accept(_ m:String,_ d:Data,_ t:Date,_ asked:Set<String>?=nil)->Bool {
        guard let packet=try? JSONDecoder().decode(Packet.self,from:d) else {return false}
        if m=="jobs",let j=packet.jobs {
            if jobs != j { jobs = j }
            if skipped != (packet.skipped ?? 0) { skipped = packet.skipped ?? 0 }
        }
        else if m=="usage",let g=packet.groups {
            let asked=asked ?? Set(Store.providerKeys),old=groups
            groups=Store.providerKeys.filter{enabled.contains($0)}.flatMap { k -> [Group] in
                let previous=old.filter{$0.key==k}
                guard asked.contains(k) else {return previous}
                let fresh=g.filter{$0.key==k}
                guard fresh.allSatisfy({$0.stale==true}),previous.contains(where:{!$0.rows.isEmpty}) else {return fresh}
                return previous.map{Group(key:$0.key,title:$0.title,rows:$0.rows,stale:true)}
            }
        }
        else {return false}
        last[m]=t;return true
    }
    func refresh(_ m:String){
        if m=="usage" && enabled.isEmpty {
            if errors[m] != nil {errors[m]=nil;update()}
            return
        }
        guard !busy.contains(m) else {return}
        busy.insert(m)
        let asked:Set<String>?=m=="usage" ? enabled:nil
        let mode:String
        if let a=asked {
            pendingUsage.removeAll()
            mode=a.count==Store.providerKeys.count ? m : "usage "+Store.providerKeys.filter{a.contains($0)}.joined(separator:",")
        } else {mode=m}
        let request=fetchMode
        DispatchQueue.global(qos:.utility).async {
            let (d,e)=request(mode)
            DispatchQueue.main.async {
                self.busy.remove(m)
                let now=Date()
                if let a=asked,self.enabled.isDisjoint(with:a) {self.errors[m]=nil}
                else if let data=d,self.accept(m,data,now,asked) {
                    self.errors[m]=nil
                    if m=="usage" {
                        if let c=try? JSONEncoder().encode(Packet(jobs:nil,skipped:nil,groups:self.groups)) {self.defaults.set(c,forKey:m)}
                    } else {self.defaults.set(data,forKey:m)}
                    self.defaults.set(now,forKey:m+"Time")
                } else {self.errors[m]=e ?? "응답 형식 확인 필요"}
                self.update()
                if m == "jobs", self.jobsPending {
                    self.jobsPending = false
                    self.refresh("jobs")
                }
                if asked != nil && !self.pendingUsage.isEmpty {self.refresh(m)}
            }
        }
    }
    private var jobsPending = false
    func refreshAfterChange(){
        if busy.contains("jobs") { jobsPending = true }
        else { refresh("jobs") }
    }
    func all(){refresh("jobs");refresh("usage")}
    var bar:String {
        if problem != nil {return " 오프라인"}
        if compact || groups.isEmpty {return count>0 ? " \(count)" : ""}
        let text=[("CLAUDE","C"),("CODEX","X"),("ANTIGRAVITY","G")].filter{enabled.contains($0.0)}.map { key,short -> String in
            let g=groups.first{$0.key==key && (key != "ANTIGRAVITY" || $0.title.contains("Gemini"))}
            guard let r=g?.row("5시간") ?? g?.row("주간") else {return short+" –"}
            return short+(r.window=="주간" ? "주":"")+" "+pct(r.remaining)
        }.joined(separator:"  ")
        return " "+text+(count>0 ? "  • \(count)" : "")
    }
}

// Select the property wrapper explicitly when the CLI SDK lacks SwiftUIMacros.
typealias PanelState<Value> = SwiftUI.State<Value>
