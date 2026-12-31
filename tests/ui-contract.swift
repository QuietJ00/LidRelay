import ApplicationServices
import AppKit
import SwiftUI

// Test-only probes on real controls. Keep every occurrence to detect duplicate paths.
private struct Frames: PreferenceKey {
    static let defaultValue: [String: [CGRect]] = [:]
    static func reduce(value: inout [String: [CGRect]], nextValue: () -> [String: [CGRect]]) {
        value.merge(nextValue(), uniquingKeysWith: +)
    }
}
extension View {
    func measureControl(_ name: String) -> some View {
        background(GeometryReader { geo in
            Color.clear.preference(key: Frames.self, value: [name: [geo.frame(in: .named("fixture"))]])
        })
    }
}

@MainActor private struct Fixture {
    let directory: URL?
    let dark: Bool

    func render<V: View>(_ name: String, _ view: V, width: CGFloat, height: CGFloat,
                         keys: [String], settle: Double = 0.15) -> [String: CGRect] {
        var frames = Frames.defaultValue
        let host = NSHostingView(rootView: view.coordinateSpace(name: "fixture")
            .onPreferenceChange(Frames.self) { frames = $0 }
            .background(Color(nsColor: .windowBackgroundColor))
            .environment(\.colorScheme, dark ? .dark : .light))
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: host.fittingSize),
                              styleMask: .borderless, backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date(timeIntervalSinceNow: settle))
        host.layoutSubtreeIfNeeded()
        let bounds = host.bounds
        print(name, bounds.size, frames.count, "controls")
        if let directory {
            let image = host.bitmapImageRepForCachingDisplay(in: bounds)!
            host.cacheDisplay(in: bounds, to: image)
            let file = directory.appendingPathComponent(name + (dark ? "-dark.png" : "-light.png"))
            try! image.representation(using: .png, properties: [:])!.write(to: file)
        }
        precondition(abs(bounds.width - width) <= 1 && bounds.height > 0 && bounds.height <= height, name)
        precondition(Set(frames.keys) == Set(keys), "\(name) missing or unexpected controls \(frames.keys)")
        var checked: [String: CGRect] = [:]
        for (id, list) in frames {
            precondition(list.count == 1, "\(name) duplicate \(id)")
            let rect = list[0]
            precondition(!rect.isEmpty && bounds.insetBy(dx: -1, dy: -1).contains(rect), "\(name) clipped \(id)")
            for (other, previous) in checked {
                let area = rect.intersection(previous)
                precondition(area.width <= 1 || area.height <= 1, "\(name) overlap \(other) and \(id)")
            }
            checked[id] = rect
        }
        return checked
    }

    func check(_ store: Store, _ model: Studio) {
        let desktop = DesktopSession()
        _ = render("computer-access", DesktopPanel(session:DesktopSession()).frame(width:364,height:510),width:364,height:510,keys:[])
        desktop.trusted = true
        desktop.target = DesktopAX.Target(.current)
        let element = AXUIElementCreateApplication(getpid())
        let items = ["Open","Search","Next"].enumerated().map {
            DesktopAX.Control(id:$0.offset+1,element:element,role:"AXButton",title:$0.element,box:.zero,edit:false)
        }
        desktop.snapshot = DesktopAX.Snapshot(target:desktop.target!,window:element,controls:items,clipped:false)
        desktop.goal = "Search"
        desktop.busy = true // no live request
        desktop.beginSeries()
        precondition(desktop.mayFollow(desktop.snapshot!))
        desktop.goal = "Another goal"
        precondition(!desktop.mayFollow(desktop.snapshot!))
        desktop.cancelActions()
        precondition(!desktop.mayFollow(desktop.snapshot!) && desktop.remaining == 0)
        desktop.selected = items[1]
        desktop.actualProvider = "CLAUDE"
        desktop.goal = "Search"
        _ = render("computer", DesktopPanel(session:desktop).frame(width:364,height:510),width:364,height:510,keys:[])
        let steps = [RunEvent(title:"Claude",detail:"",state:"ok",time:""),
                     RunEvent(title:"구현",detail:"CODEX · model",state:"running",time:""),
                     RunEvent(title:"Antigravity",detail:"",state:"running",time:"")]
        _ = render("agents", AgentTrace(events:steps,live:true).padding(10).frame(width:320),width:320,height:110,keys:[])
        let work = [RunEvent(title:"명령 실행",detail:"파일 읽기 · CODEX · model",state:"ok",time:""),
                    RunEvent(title:"독립 검토",detail:"CLAUDE · model",state:"running",time:"")]
        for (name,events,phase,live) in [("network-review",work,"독립 검토",true),
                                         ("network-team",steps + work,"작업 분배",true),
                                         ("network-command",[work[0]],"격리 명령 실행",true),
                                         ("network-agents",[steps[1]],"구현",true),
                                         ("network-crowd",steps,"구현",true),
                                         ("network-talk",steps + work,"세부 작업",true)] {
            let sub = [SubAgent(id:"1",provider:"CODEX",state:"ok",name:"reader",task:"원본 표 읽기"),
                       SubAgent(id:"2",provider:"CODEX",state:"running",name:"checker",task:"합계 검산"),
                       SubAgent(id:"3",provider:"CODEX",state:"running",task:"표현 확인")]
            let more = sub + (4...8).map { SubAgent(id:"\($0)",provider:"CODEX",state:"ok") }
            let talk = name == "network-talk" ? [PeerMessage(from:"CLAUDE",to:["CODEX"],text:"내 계산으로는 합계가 41입니다. 맞나요?"),
                                                 PeerMessage(from:"CODEX",to:["CLAUDE","ANTIGRAVITY"],text:"아닙니다. 빠진 행을 더하면 42입니다."),
                                                 PeerMessage(from:"ANTIGRAVITY",to:["CLAUDE"],text:"저도 42로 확인했습니다.")] : []
            let graph = AgentGraph(events:events,agents:name == "network-agents" ? sub : name == "network-crowd" ? more : [],talk:talk,phase:phase,live:live,finished:!live,succeeded:true)
            _ = render(name, AgentNetwork(graph:graph,events:events).padding(10).frame(width:340),width:340,height:560,keys:[])
        }
        // Live activity and the final network use the same view.
        let past = [RunEvent(title:"세부 작업",detail:"CLAUDE · model",state:"ok",time:"2026-01-01T00:00:00Z",ended:"2026-01-01T00:00:30Z"),
                    RunEvent(title:"세부 작업",detail:"CODEX · model",state:"ok",time:"2026-01-01T00:00:05Z",ended:"2026-01-01T00:00:40Z"),
                    RunEvent(title:"세부 작업",detail:"ANTIGRAVITY · model",state:"ok",time:"2026-01-01T00:00:05Z",ended:"2026-01-01T00:00:20Z"),
                    RunEvent(title:"결과 정리",detail:"CODEX · model",state:"ok",time:"2026-01-01T00:00:42Z",ended:"2026-01-01T00:01:00Z")]
        let words = [PeerMessage(from:"CLAUDE",to:["CODEX","ANTIGRAVITY"],text:"제 계산은 42입니다.",time:"2026-01-01T00:00:12Z"),
                     PeerMessage(from:"CODEX",to:["CLAUDE"],text:"저도 42입니다.",time:"2026-01-01T00:00:18Z")]
        let whole = AgentGraph(events:past,talk:words,phase:"종료",live:false,finished:true,succeeded:true)
        let active = AgentGraph(events:steps + work,talk:words,phase:"세부 작업",live:true,finished:false,succeeded:false)
        _ = render("network-large", AgentNetwork(graph:active,events:steps + work,large:true).padding(10).frame(width:820),width:820,height:760,keys:[])
        // The same picture behind a conversation, while the AIs work and after they ended.
        let sample = VStack(alignment: .leading, spacing: 14) {
            Text("세 지역의 매출을 비교해 주세요.").padding(12).background(Color.primary.opacity(0.055), in: RoundedRectangle(cornerRadius: 12))
                .frame(maxWidth: .infinity, alignment: .trailing)
            ForEach(0..<9, id: \.self) { i in
                Text("\(i + 1). 서울 지역의 합계는 2,140이며 전체의 41%입니다. 취소된 주문은 계산에서 제외했고 같은 주문 번호는 한 번만 더했습니다.")
            }
            Spacer(minLength: 0)
        }.font(.system(size: 14)).frame(maxWidth: 688).padding(28)
        // Each picture has its own settings, because the checks of two languages run at the same time.
        func placed<V: View>(_ place: NetworkPlace, _ view: V) -> some View {
            let suite = "org.lidrelay.ui-check.\(getpid())"
            let own = UserDefaults(suiteName: suite)!
            own.set(place.rawValue, forKey: NetworkPlace.key)
            return view.defaultAppStorage(own)
        }
        defer { UserDefaults.standard.removePersistentDomain(forName: "org.lidrelay.ui-check.\(getpid())") }
        for (name, low, live) in [("stage-live", false, true), ("stage-low", true, true), ("stage-ended", false, false)] {
            _ = render(name, placed(.stage, VStack(spacing: 0) { NetworkStage(graph: live ? active : whole, events: live ? steps + work : past, low: low); sample }
                .frame(width: 748, height: 760).background(WindowCanvas())), width: 748, height: 760, keys: live ? ["network-toggle"] : [], settle: 0.6)
        }
        let blank = Studio(), draft = blank.draft
        let kept = (draft.text, draft.files, draft.reference, draft.forkID, draft.pending)
        (draft.text, draft.files, draft.reference, draft.forkID, draft.pending) = ("", [], nil, nil, nil)
        defer { (draft.text, draft.files, draft.reference, draft.forkID, draft.pending) = kept }
        let home = VStack(spacing: 22) {
            Text("어떤 작업을 맡길까요?").font(.system(size: 28, weight: .semibold)).foregroundStyle(
                LinearGradient(colors: [.primary, Look.accent], startPoint: .leading, endPoint: .trailing))
            RunProgress(phase: "세부 작업", provider: "CLAUDE", start: Date(), events: past, waiting: false, open: false)
            StarterRequests(draft: draft)
        }.padding(30).frame(width: 748, height: 330).background(WindowCanvas())
        _ = render("home", home, width: 748, height: 330, keys: [], settle: 1.2)
        for (name, graph) in [("backdrop-live", active), ("backdrop-ended", whole)] {
            _ = render(name, placed(.behind, sample.frame(width: 748, height: 620).background { NetworkBackdrop(graph: graph) }.background(WindowCanvas())), width: 748, height: 620, keys: [])
        }
        let progress = InstallProgress(package:"very-long-package-name-for-testing",stage:"cache",done:107,total:128)
        _ = render("install-progress", InstallProgressRow(progress: progress).frame(width:246).padding(12),
                   width:270,height:56,keys:["stage","package","count"])
        let general = render("settings", settingsFixture(store), width: 672, height: 480,
                             keys: ["appearance-label", "language-label", "appearance", "language", "update"])
        for pair in [("appearance", "language"), ("appearance-label", "language-label")] {
            precondition(abs(general[pair.0]!.minX - general[pair.1]!.minX) <= 1, "Settings columns")
        }
        let settings = ["refresh", "settings", "new"]
        let windows = ["5시간", "주간"]
        let columns = ["remaining", "reset"] + windows.flatMap { ["value-"+$0, "time-"+$0, "gauge-"+$0] }
        store.errors = [:]
        store.groups = []
        _ = render("empty", Panel(s: store), width: 356, height: 360, keys: settings + ["remaining", "reset"])
        store.groups = [Group(key: "CODEX", title: "Codex", rows: [
            WindowRow(window: windows[0], remaining: 9.5, reset: nil, text: "12/31 23:59"),
            WindowRow(window: windows[1], remaining: 100, reset: nil, text: nil)])]
        store.groups[0].stale = true
        _ = render("usage-stale", Panel(s: store), width: 356, height: 360, keys: settings + columns)
        store.groups[0].stale = nil
        let rows = [("CLAUDE", "example-model-with-a-long-name-for-narrow-columns", 0), ("CODEX", "", 3)].map {
            ModelHistory.Row(provider: $0.0, model: $0.1, stages: 1200, failed: $0.2, measured: $0.2 == 0 ? 0 : 900,
                             input: 12_345_678, cached: 1000, output: 4000, seconds: 754)
        }
        _ = render("history", ModelHistoryView(history: ModelHistory(days: 30, runs: 40, skipped: 1, truncated: false, models: rows))
            .frame(width: 624), width: 624, height: 220, keys: [])
        let solo = [SoloChoice(provider: "CLAUDE", model: "opus", effort: "high"), SoloChoice(provider: "CODEX", model: "gpt-6-sol", effort: "medium"),
                    SoloChoice(provider: "ANTIGRAVITY", model: "gemini-4-neon-high", effort: "high")]
        let long = "Summarize yesterday's changes in every project and list the open questions that need a decision"
        for rhythm in ["days", "hours", "once"] {
            var rule = ScheduleRule()
            rule.text = long
            rule.rhythm = rhythm
            let editor = ScheduleEditor(rule: rule, folders: [ProjectFolder(id: "f", name: "Project with a rather long name for a menu")],
                                        thread: "t", threadTitle: long, otherZone: true, busy: false, error: "Example error", cancel: {}, save: { _ in })
            _ = render("schedule-\(rhythm)", editor.padding(20).frame(width: 580), width: 580, height: 520, keys: [])
        }
        let stopped = Schedule.Last(at: 1798417800, state: "skipped", detail: "세 번 연속 실패해 예약을 멈췄습니다. 원인을 확인한 뒤 다시 켜세요.", run: "r")
        let planned = [Schedule(id: "a", text: long, profile: "deep", kind: "days", time: "09:30", days: [1, 3, 5], next: 1798504200, enabled: true,
                                folder: "", solo: solo[0], last: .init(at: 1798417800, state: "sent", detail: nil, run: "r")),
                       Schedule(id: "b", text: "Short", profile: "smart", kind: "hours", every: 6, enabled: false, folder: "f", last: stopped)]
        _ = render("schedules", ScheduleList(items: planned, offset: 32400, busy: false, folderName: { $0.isEmpty ? tr("일반") : "Project" }, act: { _, _ in })
            .frame(width: 540, height: 240), width: 540, height: 240, keys: [])
        let decision = Studio()
        let job = Conversation(id: "choice", thread: "choice", folder: "", title: "Test",
            status: "needs_user", label: "", profile: "balanced", pinned: false, archived: false, finished: true, time: 1)
        decision.jobs = [job]
        decision.open(job, refreshNow: false)
        decision.turns = [Turn(issue: "사용자 결정 또는 환경 확인 필요", id: job.id, request: "", answer: "Test", attachments: [], files: [])]
        for blocked in [false, true] {
            let row = render(blocked ? "decision-recheck" : "decision",
                ResultDecision(model: decision, item: decision.draft, store: store, job: job, blocked: blocked)
                    .padding(8).frame(width: 340, alignment: .leading),
                width: 340, height: 48, keys: ["approve", "continue"])
            precondition(abs(row["approve"]!.midY - row["continue"]!.midY) <= 1)
        }
        _ = render("compare-pick", ComparePicker(providers: solo.map(\.provider), initial: Dictionary(uniqueKeysWithValues: solo.map { ($0.provider, $0) }),
                                                 choices: { p in solo.filter { $0.provider == p } }, title: { SoloChoice.title($0.family) + " · " + $0.effort },
                                                 files: 2, listing: .ready, retry: {}, cancel: {}, send: { _ in }), width: 460, height: 360, keys: [])
        // A picker opened before the first reply has no saved selection yet.
        let alternate = SoloChoice(provider: solo[0].provider, model: "alternate", effort: "medium")
        let available = [solo[0], alternate]
        precondition(ComparePicker.selection(nil, initial: alternate, available: available) == alternate)
        precondition(ComparePicker.selection(solo[0], initial: alternate, available: available) == solo[0])
        precondition(ComparePicker.selection(alternate, initial: nil, available: [solo[0]]) == solo[0])
        precondition(ComparePicker.selection(nil, initial: nil, available: []) == nil)
        // Before the first list arrives, an empty list is not a missing AI.
        precondition(ComparePicker.Listing(known: false, failed: false, reading: false) == .loading)
        precondition(ComparePicker.Listing(known: false, failed: true, reading: false) == .failed)
        precondition(ComparePicker.Listing(known: false, failed: true, reading: true) == .loading)
        precondition(ComparePicker.Listing(known: true, failed: true, reading: false) == .ready)
        let listings: [(String, ComparePicker.Listing, Int)] = [("loading", .loading, 0), ("failed", .failed, 0), ("single", .ready, 1)]
        for (name, listing, count) in listings {
            let some = Array(solo.prefix(count))
            let picker = ComparePicker(providers: some.map(\.provider), initial: Dictionary(uniqueKeysWithValues: some.map { ($0.provider, $0) }),
                                       choices: { p in some.filter { $0.provider == p } }, title: { SoloChoice.title($0.family) + " · " + $0.effort },
                                       files: 0, listing: listing, retry: {}, cancel: {}, send: { _ in })
            _ = render("compare-pick-\(name)", picker, width: 460, height: 360, keys: [])
        }
        for width in [340, 530] {
            let desc = #"{"tool":"download","name":"model.safetensors","url":"https://huggingface.co/owner/example/resolve/main/model.safetensors","limit":536870912,"sha256":""}"#
            let summary = RequestSummary(desc)
            precondition(summary.onceOnly && summary.isDownload && !summary.canAuto && summary.context.contains("huggingface.co"))
            let card = PermissionCard(id:"r",request:PendingRequest(description:desc,nonce:"n"),completed:{})
            _ = render("download-" + String(width),card.frame(width:CGFloat(width)),width:CGFloat(width),height:460,keys:["deny","allow"])
        }
        for mode in ["install", "compat", "build"] {
            let raw = try! JSONSerialization.data(withJSONObject: ["tool":"android","mode":mode,"sdk":mode == "compat" ? 36 : 35,"buildTools":mode == "compat" ? "36.0.0" : "34.0.0"])
            let desc = String(decoding:raw,as:UTF8.self)
            let summary = RequestSummary(desc)
            precondition(summary.onceOnly && !summary.canAuto && summary.isInstall == (mode == "install"))
            let card = PermissionCard(id:"r",request:PendingRequest(description:desc,nonce:"n"),completed:{})
            _ = render("android-" + mode,card.frame(width:340),width:340,height:460,keys:["deny","allow"])
        }
        // One approval covers the commands of a job, so the card shows the whole first command.
        let command = "python - <<'PY'\nfrom demo import evaluate\nprint('RMSE before and after with a long line that wraps', evaluate())\nPY\npython -m unittest -v"
        let raw = try! JSONSerialization.data(withJSONObject: ["tool": "shell", "command": command, "seconds": 120, "summary": long])
        let summary = RequestSummary(String(decoding: raw, as: UTF8.self))
        precondition(summary.isCommand && summary.onceOnly && !summary.canAuto && !summary.isRead && summary.fields.first == command)
        for width in [340, 530] {
            let card = PermissionCard(id: "r", request: PendingRequest(description: String(decoding: raw, as: UTF8.self), nonce: "n"), completed: {})
            let row = render("approval-\(width)", card.frame(width: CGFloat(width)), width: CGFloat(width), height: 420, keys: ["deny", "allow"])
            precondition(abs(row["deny"]!.midY - row["allow"]!.midY) <= 1)
        }
        precondition(ServerForm.names("read, look read\n write,") == ["read", "look", "write"])
        precondition(ServerForm.request(web: true, address: " https://a.example/mcp ", arguments: "--x")["args"] == nil)
        precondition(ServerForm.request(web: false, address: "/bin/a", arguments: "--x\n\n--name=a b")["args"] as? [String] == ["--x", "--name=a b"])
        let offered = (1...6).map { ServerForm.Tool(name: "example-tool-with-a-long-name-\($0)", readOnly: $0 < 4) }
        for (name, web, tools, issue) in [("web", true, offered, ""), ("program", false, [], tr("서버에서 도구 목록을 받지 못했습니다. 실행 Mac에서 로그인했는지 확인하거나 도구 이름을 직접 입력하세요."))] {
            let form = ServerForm(web: web, found: tools, issue: issue, cancel: {}, add: { _ in })
            let row = render("mcp-\(name)", form, width: 460, height: 480, keys: ["cancel", "add"])
            precondition(abs(row["cancel"]!.midY - row["add"]!.midY) <= 1)
        }
        let answers = zip(solo, ["A plain first answer that wraps over several lines in a narrow column.", "", ""]).enumerated().map { i, pair in
            CompareColumns.Column(entry: .init(id: "\(i)", solo: pair.0, run: i == 2 ? nil : "r\(i)", issue: i == 2 ? "접수 상태를 확인하세요." : nil),
                job: i == 2 ? nil : Conversation(id: "r\(i)", thread: "r\(i)", folder: "", title: long, status: i == 0 ? "agent_done" : "running",
                    label: i == 0 ? "답변 완료" : "실행 중", profile: "deep", pinned: false, archived: false, finished: i == 0, time: 1),
                turn: i == 0 ? Turn(tokens: 12000, id: "r0", request: "", answer: pair.1, attachments: [], files: []) : nil)
        }
        _ = render("compare", CompareColumns(request: long, columns: answers, title: { SoloChoice.title($0.family) + " · " + $0.effort },
                                             board: PreviewBoard(), open: { _ in }).padding(18).frame(width: 980, height: 420), width: 980, height: 420, keys: [])
        let panel = render("usage", Panel(s: store), width: 356, height: 360, keys: settings + columns)
        precondition(abs(panel["refresh"]!.midY - panel["settings"]!.midY) <= 1, "Menu toolbar alignment")
        for window in windows {
            let value = panel["value-"+window]!, reset = panel["time-"+window]!, bar = panel["gauge-"+window]!
            precondition(abs(value.maxX - panel["remaining"]!.maxX) <= 1 && abs(reset.maxX - panel["reset"]!.maxX) <= 1)
            precondition(bar.width >= 36 && abs(bar.midY - value.midY) <= 1 && abs(value.midY - reset.midY) <= 1)
        }
        #if !LOCAL_ONLY
        for (action, reason) in [("auth", Endpoint.authIssue), ("retry", "연결 안 됨 · SSH 연결 확인"),
                                 ("host-key", Endpoint.hostKeyIssue)] {
            store.errors = ["jobs": reason]
            _ = render(action, Panel(s: store), width: 356, height: 360,
                       keys: settings + columns + (action == "host-key" ? [] : [action]))
        }
        store.errors = [:]
        #endif
        let board = PreviewBoard()
        let run = model.current!.id
        let snap = WorkFrame(attempt:"one",cycle:1,pages:[.init(key:"slides-1",name:"First",body:"A")],proofs:[],writing:nil)
        precondition(board.feed.receive(snap,run:run))
        let next = WorkFrame(attempt:"one",cycle:2,pages:[.init(key:"slides-1",name:"Second",body:"B"),
            .init(key:"slides-2",name:"Research and evidence",body:"Source review\nExample of a long line in a narrow window with natural wrapping.")],proofs:[],writing:true)
        precondition(!board.feed.receive(next,run:run) && board.feed.previous == snap)
        board.workspace(run)
        board.workspace(run)
        precondition(board.tabs.count==1 && board.current.liveRun==run)
        let original = model.turns
        let jobs = model.jobs
        model.jobs = [Conversation(id:run,thread:run,folder:"",title:"Example",status:"running",
            label:"",profile:"deep",pinned:false,archived:false,finished:false,time:1)]
        model.turns = [Turn(events:[RunEvent(title:"구현",detail:"Codex",state:"running",time:"")],id:run,request:"",answer:"",attachments:[],files:[])]
        for w in [340,620] {
            let panel = WorkPanel(run:run,model:model,feed:board.feed,board:board).frame(width:CGFloat(w),height:450)
            _ = render("workspace-\(w)",panel,width:CGFloat(w),height:450,keys:[])
        }
        var slide = next
        slide.slide = Data([1,2,3])
        _ = board.feed.receive(slide,run:run)
        precondition(board.feed.latestImageIndex(in:next.pages) == 1)
        precondition(board.feed.latestImageIndex(in:snap.pages) == nil)
        for key in ["sections-1","sheets-1"] {
            let unit = WorkFrame.Page(key:key,name:"Example",body:"Text",fingerprint:"A")
            let frame = WorkFrame(attempt:"one",cycle:2,pages:[unit],proofs:[],writing:true,slide:Data([1]))
            _ = board.feed.receive(frame,run:run)
            precondition(board.feed.latestImageIndex(in:[unit])==0)
            var changed = unit
            changed.fingerprint = "B"
            precondition(board.feed.latestImageIndex(in:[changed])==nil)
        }
        var preview = next
        let canvas = NSImage(size:NSSize(width:320,height:180), flipped:false) { rect in
            NSColor.systemIndigo.setFill()
            rect.fill()
            return true
        }
        preview.slide = canvas.tiffRepresentation
        _ = board.feed.receive(preview,run:run)
        precondition(board.feed.image(for:preview.pages[1]) != nil)
        for w in [340,620] {
            let panel = WorkPanel(run:run,model:model,feed:board.feed,board:board).frame(width:CGFloat(w),height:450)
            _ = render("proof-\(w)",panel,width:CGFloat(w),height:450,keys:[])
        }
        // The last screens after the job ended, from the frame that a finished job sends.
        let ended = WorkFrame.final(Data("{\"replace\":\"\"}\n{\"workspace\":{\"attempt\":\"one\",\"cycle\":2,\"pages\":[],\"proofs\":[\"a\"],\"stale\":true}}\n".utf8))!
        _ = board.feed.receive(ended,run:run)
        let last = board.feed.lastScreens(run:run,attempt:"one")
        precondition(last?.proofs == ["a"] && last?.stale == true)
        precondition(board.feed.lastScreens(run:"other",attempt:"one") == nil)
        precondition(board.feed.lastScreens(run:run,attempt:"two") == nil, "A retry never shows old screens")
        precondition(WorkFrame.final(Data()) == nil)
        // The reason for a missing web screen.
        let page = WorkFrame.Page(key:"index.html",name:"index.html",body:"496 B")
        for reason in ["off","missing"] {
            _ = board.feed.receive(WorkFrame(attempt:"one",cycle:2,pages:[page],proofs:[],writing:nil,screens:reason),run:run)
            let panel = WorkPanel(run:run,model:model,feed:board.feed,board:board).frame(width:340,height:450)
            _ = render("screens-\(reason)",panel,width:340,height:450,keys:[])
        }
        precondition(ended.screensTitle(ended:true) == "전달본과 다른 버전" && ended.screensTitle(ended:false) == "이전 버전 화면")
        precondition(WorkFrame(attempt:"one",cycle:1,pages:[],proofs:["a"],writing:nil).screensTitle(ended:true) == "검사 화면")
        let decoded = try! JSONDecoder().decode(WorkFrame.self,from:Data(#"{"attempt":"one","cycle":1,"pages":[],"proofs":["a"]}"#.utf8))
        precondition(decoded.stale == nil && decoded.screens == nil)
        let retired = WorkFrame(attempt:"one",cycle:2,pages:[],proofs:[],writing:nil)
        _ = board.feed.receive(retired,run:run)
        precondition(board.feed.latest == nil && board.feed.latestImageIndex(in:next.pages) == nil)
        let empty = WorkFrame(attempt:"two",cycle:1,pages:[],proofs:[],writing:nil)
        precondition(!board.feed.receive(empty,run:run) && board.feed.latest == nil && board.feed.previous == nil)
        model.jobs = jobs
        model.turns = original
        board.closeResults()
        precondition(!board.visible)
        for width in [360, 680] {
            let input = ComposeView(store: store, model: model, draft: model.draft).frame(width: CGFloat(width))
            let row = render("stopped-\(width)", input, width: CGFloat(width), height: 360, keys: ["stopped", "move"])
            precondition(abs(row["stopped"]!.midY - row["move"]!.midY) <= 1)
        }
    }
}

@MainActor func checkLayout() {
    let language = CommandLine.arguments[2]
    precondition(tr("취소") == (language == "en" ? "Cancel" : "취소"), "Missing localized bundle")
    #if LOCAL_ONLY
    let edition = "local"
    #else
    let edition = "remote"
    #endif
    let directory = ProcessInfo.processInfo.environment["LIDRELAY_UI_REPORT"].map {
        URL(fileURLWithPath: $0).appendingPathComponent(edition).appendingPathComponent(language)
    }
    if let directory { try! FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true) }
    let fixtureRoot = try! isolatedDraftRoot()
    let suite = "LidRelay.Fixture." + UUID().uuidString
    let defaults = UserDefaults(suiteName: suite)!
    defer {
        defaults.removePersistentDomain(forName: suite)
        try? FileManager.default.removeItem(at: fixtureRoot)
    }
    let store = Store(defaults: defaults, fetchMode: { _ in fatalError("Unexpected live request") })
    let studio = Studio()
    let task = Conversation(id: "sample", thread: "sample", folder: "", title: "Sample", status: "interrupted",
                            label: "", profile: "deep", pinned: false, archived: false, finished: false, time: 1)
    studio.jobs = [task]
    studio.open(task, refreshNow: false)
    studio.draft.text = "Sample"
    let files = (1...6).map { DraftShelf.root.appendingPathComponent("example-\($0).pdf") }
    for file in files { try! Data().write(to: file) }
    studio.draft.files = files
    for dark in [true, false] {
        NSApp.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        Fixture(directory: directory, dark: dark).check(store, studio)
        #if !LOCAL_ONLY
        let auth = Store.authenticationAlert("test-host", defaults: defaults)
        auth.layout()
        let content = auth.window.contentView!
        content.layoutSubtreeIfNeeded()
        let option = auth.suppressionButton!
        precondition(option.state == .on && !option.isHiddenOrHasHiddenAncestor)
        precondition(option.title == tr("이 Mac의 키체인에 저장"))
        let box = content.convert(option.alignmentRect(forFrame: option.frame), from: option.superview)
        precondition(!box.isEmpty && content.bounds.insetBy(dx: -1, dy: -1).contains(box))
        precondition(option.fittingSize.width <= option.frame.width + 2, "Clipped Keychain option")
        for button in auth.buttons {
            let rect = content.convert(button.alignmentRect(forFrame: button.frame), from: button.superview)
            precondition(box.intersection(rect).isEmpty, "SSH action overlaps Keychain option")
        }
        if let directory {
            let image = content.bitmapImageRepForCachingDisplay(in: content.bounds)!
            content.cacheDisplay(in: content.bounds, to: image)
            let file = directory.appendingPathComponent(dark ? "keychain-dark.png" : "keychain-light.png")
            try! image.representation(using: .png, properties: [:])!.write(to: file)
        }
        #endif
        for (draft, blocked) in [(false, false), (true, false), (true, true)] {
            let alert = Studio.trashAlert(title: task.title, hasDraft: draft, blocker: blocked ? "Conflict" : nil)
            alert.layout()
            let content = alert.window.contentView!
            content.layoutSubtreeIfNeeded()
            let buttons = alert.buttons
            precondition(buttons.count == (draft ? 3 : 2) && buttons[0].title == tr("취소"))
            precondition(buttons[0].keyEquivalent == "\r" && buttons.last!.hasDestructiveAction)
            precondition(buttons[1].isEnabled == !blocked)
            // AppKit frames include shadows and focus rings. Measure the layout
            // rectangles in a common space even when buttons have different parents.
            var placed = [(String, CGRect)]()
            for button in buttons {
                precondition(button.window === alert.window && !button.isHiddenOrHasHiddenAncestor)
                let frame = button.alignmentRect(forFrame: button.frame)
                let rect = content.convert(frame, from: button.superview)
                let description = "\(button.title) frame=\(button.frame) alignment=\(rect)"
                print(description)
                precondition(!rect.isEmpty && content.bounds.insetBy(dx: -1, dy: -1).contains(rect), description)
                precondition(!button.title.isEmpty && button.fittingSize.width <= button.frame.width + 2, description)
                for (title, other) in placed {
                    let overlap = rect.intersection(other)
                    precondition(overlap.isEmpty, "\(description) overlaps \(title) \(other) by \(overlap)")
                }
                placed.append((button.title, rect))
            }
        }
    }
    checkNetworkOpening(store)
    print("PASS layout", edition, language, "light and dark")
}

/// Opening the network in the main window moves the conversation at most once. It must not
/// slide or tremble while the picture appears.
@MainActor func checkNetworkOpening(_ store: Store) {
    func find<V: NSView>(_ type: V.Type, in view: NSView) -> V? {
        (view as? V) ?? view.subviews.lazy.compactMap { find(type, in: $0) }.first
    }
    let events = [RunEvent(title: "세부 작업", detail: "CLAUDE · model", state: "ok", time: "2026-01-01T00:00:00Z", ended: "2026-01-01T00:00:30Z"),
                  RunEvent(title: "세부 작업", detail: "CODEX · model", state: "ok", time: "2026-01-01T00:00:05Z", ended: "2026-01-01T00:00:40Z")]
    for lines in [3, 60] {
        let studio = Studio()
        let done = Conversation(id: "network", thread: "network", folder: "", title: "Sample", status: "agent_done",
                                label: "완료", profile: "balanced", pinned: false, archived: false, finished: true, time: 1)
        studio.jobs = [done]
        studio.open(done, refreshNow: false)
        var turn = Turn(id: "network", request: "Sample", answer: (1...lines).map { "Line \($0) of the answer" }.joined(separator: "\n"), attachments: [], files: [])
        turn.events = events
        studio.turns = [turn]
        let host = NSHostingView(rootView: StudioView(model: studio, store: store))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1000, height: 760), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.orderBack(nil)
        func wait(_ seconds: Double) { RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds)) }
        wait(0.8)
        let text = find(TranscriptScrollView.self, in: host)!, scroll = text.enclosingScrollView!
        func place() -> CGRect { scroll.convert(scroll.bounds, to: nil) }
        func top() -> CGFloat { text.convert(text.bounds, to: nil).maxY }
        // A completed run leaves no toggle. Start a live run to test folding.
        let idle = place()
        studio.jobs = [Conversation(id: "network", thread: "network", folder: "", title: "Sample", status: "running",
                                   label: "", profile: "balanced", pinned: false, archived: false, finished: false, time: 1)]
        wait(0.8)
        let header = CGPoint(x: idle.midX - 200, y: idle.maxY - 14)
        for opening in [false, true, false] {
            let before = place()
            for kind in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                window.sendEvent(NSEvent.mouseEvent(with: kind, location: header, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                    windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!)
            }
            var tops = [top()], heights = [before.height]
            for _ in 0..<90 {
                wait(0.008)
                if abs(top() - tops.last!) > 0.5 { tops.append(top()) }
                if abs(place().height - heights.last!) > 0.5 { heights.append(place().height) }
            }
            let moves = "\(lines) lines, \(opening ? "open" : "fold"): text \(tops.map { Int($0) }), area \(heights.map { Int($0) })"
            print("network", moves)
            precondition(abs(heights.last! - before.height) > 100, "The network did not \(opening ? "open" : "fold")")
            // A long conversation is read at its end, and that text stays where it is.
            precondition(heights.count == 2 && tops.count <= (lines > 30 ? 1 : 2), "The conversation moves while the network opens: " + moves)
        }
        let collapsedHeight = place().height
        // The text stays under the network and over the input. A wide scroller would push it aside.
        scroll.scrollerStyle = .legacy
        NotificationCenter.default.post(name: NSScroller.preferredScrollerStyleDidChangeNotification, object: nil)
        wait(0.2)
        precondition(scroll.scrollerStyle == .overlay)
        precondition(abs(text.convert(text.bounds, to: nil).midX - place().midX) <= 1, "The conversation is off center")

        // While a job goes on, a new tool must not move the conversation. This is the next job,
        // because the network of the one above was folded by hand.
        func now(_ status: String, _ events: [RunEvent]) {
            studio.jobs = [Conversation(id: "next", thread: "network", folder: "", title: "Sample", status: status, label: "", profile: "balanced",
                                        pinned: false, archived: false, finished: status != "running", time: 1)]
            var next = Turn(id: "next", request: turn.request, answer: turn.answer, attachments: [], files: [])
            next.events = events
            next.streamText = next.answer
            studio.turns = [next]
            wait(0.8)
        }
        now("running", events)
        let area = place().height, end = text.convert(text.bounds, to: nil).minY
        let command = events + [RunEvent(title: "명령 실행", detail: "파일 읽기 · CODEX · model", state: "ok", time: "2026-01-01T00:00:41Z", ended: "2026-01-01T00:00:42Z")]
        precondition(AgentGraph(events: command, phase: nil, live: true, finished: false, succeeded: false).nodes.contains { $0.kind == .tool })
        now("running", command)
        precondition(place().height == area && abs(text.convert(text.bounds, to: nil).minY - end) <= 0.5, "A tool moves the conversation")
        now("agent_done", events)
        precondition(place().height > collapsedHeight + 20, "A folded network row remains after completion")
        window.close()
    }
}
