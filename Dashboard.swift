import AppKit
import SwiftUI
import ServiceManagement

struct WindowRow: Codable {
    let window:String, remaining:Double, reset:Double?, text:String?
}
struct Group: Codable {
    let key:String, title:String, rows:[WindowRow]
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
    let f=DateFormatter();f.locale=Locale(identifier:"ko_KR");f.dateFormat=format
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

func fetch(_ mode:String, body:Data?=nil, preview:PreviewPipe?=nil, upload:((FileHandle) throws -> Void)?=nil, receive:((Data) throws -> Void)?=nil)->(Data?,String?) {
    if let data = RelaySession.shared.read(mode, body: body) { return (data,nil) }
    let p=Process(),out=Pipe(),err=Pipe()
    if let error = Endpoint.prepare(p, mode: mode) { return (nil, error) }
    let input=Pipe()
    if body != nil {p.standardInput=input} else {p.standardInput=FileHandle.nullDevice}
    p.standardOutput=out;p.standardError=err
    do {try p.run()} catch {return(nil,"실행기 시작 실패")}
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
    @MainActor func authenticateSSH(issue: String? = nil, finished: @escaping @MainActor () -> Void = {}) {
        guard !authenticating, (issue ?? problem) == Endpoint.authIssue, let host = Endpoint.host else { return }
        let alert = NSAlert()
        alert.messageText = String(format: tr("‘%@’에 SSH로 연결할까요?"), host)
        alert.informativeText = tr("터미널에서 키 암호를 입력하세요. 새로 등록되는 키는 SSH 에이전트에 1시간 동안 유지됩니다.")
        alert.addButton(withTitle: tr("터미널 열기"))
        alert.addButton(withTitle: tr("취소"))
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        authenticating = true
        Task {
            defer {
                authenticating = false
                RelaySession.shared.reset()
                refreshAfterChange()
                finished()
                if busy.contains("usage") { pendingUsage.formUnion(enabled) } else { refresh("usage") }
            }
            do { try await Endpoint.authenticate(host) }
            catch {
                let failure = NSAlert()
                failure.messageText = tr("터미널을 열지 못했습니다.")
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
            groups=Store.providerKeys.filter{enabled.contains($0)}.flatMap { k in (asked.contains(k) ? g:old).filter{$0.key==k} }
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

#if DASHBOARD_TESTS
import XCTest

final class DashboardStoreTests:XCTestCase {
    private func withDefaults(_ test:(UserDefaults) throws -> Void) rethrows {
        let suite="DashboardStoreTests."+UUID().uuidString
        let defaults=UserDefaults(suiteName:suite)!
        defer {defaults.removePersistentDomain(forName:suite)}
        try test(defaults)
    }
    private func usage(_ keys:[String]) throws -> Data {
        let groups=keys.map{Group(key:$0,title:$0,rows:[])}
        return try JSONEncoder().encode(Packet(jobs:nil,skipped:nil,groups:groups))
    }
    func testEmptySelectionPersistsAndStillRefreshesJobs() throws {
        try withDefaults { defaults in
            let data=try JSONEncoder().encode(Packet(jobs:[],skipped:2,groups:nil))
            let store=Store(defaults:defaults,fetchMode:{ _ in
                XCTFail("Unexpected fetch")
                return (nil,nil)
            })
            XCTAssertEqual(store.enabled,Set(Store.providerKeys))
            store.errors["usage"]="usage error"
            Store.providerKeys.forEach{store.setEnabled($0,false)}
            XCTAssertNil(store.problem)
            XCTAssertEqual(defaults.stringArray(forKey:"enabledProviders"),[])
            defaults.set(try usage(Store.providerKeys),forKey:"usage")
            defaults.set(Date(),forKey:"usageTime")
            let reloaded=Store(defaults:defaults,fetchMode:{ mode in
                XCTAssertEqual(mode,"jobs")
                return (data,nil)
            })
            XCTAssertTrue(reloaded.enabled.isEmpty)
            XCTAssertTrue(reloaded.groups.isEmpty)
            XCTAssertEqual(reloaded.bar,"")
            let updated=expectation(description:"jobs refreshed")
            reloaded.update={updated.fulfill()}
            reloaded.all()
            XCTAssertFalse(reloaded.busy.contains("usage"))
            wait(for:[updated],timeout:5)
            XCTAssertEqual(reloaded.skipped,2)
        }
    }
    func testInFlightResponseFiltersDisabledAndFollowsUpForAddedProvider() throws {
        try withDefaults { defaults in
            defaults.set(["CODEX","CLAUDE","INVALID"],forKey:"enabledProviders")
            let first=try usage(Store.providerKeys),second=try usage(["CODEX","ANTIGRAVITY"])
            let store=Store(defaults:defaults,fetchMode:{ mode in
                if mode=="usage CLAUDE,CODEX" {return (first,nil)}
                XCTAssertEqual(mode,"usage CODEX,ANTIGRAVITY")
                return (second,nil)
            })
            XCTAssertEqual(store.enabled,["CLAUDE","CODEX"])
            store.refresh("usage")
            store.setEnabled("CLAUDE",false)
            store.setEnabled("ANTIGRAVITY",true)
            let firstUpdate=expectation(description:"original response filtered")
            let secondUpdate=expectation(description:"added provider refreshed")
            var snapshots=[[String]]()
            store.update={[weak store] in
                guard let store=store else {return}
                snapshots.append(store.groups.map(\.key))
                if snapshots.count==1 {firstUpdate.fulfill()}
                else {secondUpdate.fulfill()}
            }
            wait(for:[firstUpdate,secondUpdate],timeout:5,enforceOrder:true)
            XCTAssertEqual(snapshots,[["CODEX"],["CODEX","ANTIGRAVITY"]])
            defaults.set(["ANTIGRAVITY"],forKey:"enabledProviders")
            XCTAssertEqual(Store(defaults:defaults).groups.map(\.key),["ANTIGRAVITY"])
        }
    }
    func testReenabledProviderGetsFollowUpEvenWhenAlreadyRequested() throws {
        try withDefaults { defaults in
            let data=try usage(Store.providerKeys)
            let store=Store(defaults:defaults,fetchMode:{ mode in
                if mode != "usage" {XCTAssertEqual(mode,"usage CODEX")}
                return (data,nil)
            })
            store.refresh("usage")
            store.setEnabled("CLAUDE",false)
            store.setEnabled("ANTIGRAVITY",false)
            store.setEnabled("CODEX",false)
            store.setEnabled("CODEX",true)
            let updated=expectation(description:"original response and follow-up completed")
            updated.expectedFulfillmentCount=2
            store.update={updated.fulfill()}
            wait(for:[updated],timeout:5)
            XCTAssertEqual(store.groups.map(\.key),["CODEX"])
        }
    }
}
#endif
