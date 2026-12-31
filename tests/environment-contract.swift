import ApplicationServices
import Foundation

// Exercise the same payload boundary as libraryCall, including older runners.
/// A streaming answer never shows half of a formula or mark.
func checkSteadyAnswer() {
    for (arrived, shown) in [
        ("사과는 1개에 **\\(\\frac{15{", "사과는 1개에 "),
        ("사과는 1개에 **\\(\\frac{1}{2}\\)원", "사과는 1개에 \\(\\frac{1}{2}\\)원"),
        ("사과는 **\\(x\\)원**입니다.", "사과는 **\\(x\\)원**입니다."),
        ("식은 \\", "식은 "),
        ("앞 줄 **그대로\n다음 **굵게", "앞 줄 **그대로\n다음 굵게"),
        ("코드 `a ** b", "코드 `a ** b"),
        ("```\nx \\( ** y", "```\nx \\( ** y"),
        ("\\(" + String(repeating: "가", count: 500), "\\(" + String(repeating: "가", count: 500)),
    ] { precondition(LiveAnswer.steady(arrived) == shown, arrived) }
}
func checkEnvironmentContract() throws {
    checkSteadyAnswer()
    precondition(CLIInstaller(rawValue: "codex;bad") == nil)
    for item in CLIInstaller.allCases {
        precondition(item.digest.count == 64 && item.source.hasPrefix("https://"))
        precondition(item.script(host:"-oProxyCommand=bad") == nil)
        #if LOCAL_ONLY
        let script = item.script(host:nil)!
        precondition(!script.contains("/usr/bin/ssh") && item.script(host:"studio") == nil)
        #else
        let script = item.script(host:"studio")!
        precondition(script.contains("-oStrictHostKeyChecking=yes") && script.contains("-oForwardAgent=no"))
        precondition(item.script(host:nil) == nil && item.script(host:"a;bad") == nil)
        #endif
        precondition(script.contains(item.digest) && script.contains(item.source))
        let shell = Process()
        shell.executableURL = URL(fileURLWithPath:"/bin/sh")
        shell.arguments = ["-n", "-c", script]
        try shell.run(); shell.waitUntilExit()
        precondition(shell.terminationStatus == 0)
    }
    #if !LOCAL_ONLY
    let testVideoFrame = Data([0,1,103,0,1,104,0,0,0,1,101])
    precondition(VideoPacket(testVideoFrame) != nil)
    for length in 0..<testVideoFrame.count { precondition(VideoPacket(testVideoFrame.prefix(length)) == nil) }
    precondition(VideoPacket(testVideoFrame + Data([255,255,255,255])) == nil)
    #endif
    do {
        let allowed: Set<Int> = [1,2,3]
        for v in ["2"," 2\n",#"{"summary":"2"}"#] {
            precondition(DesktopAX.selection(v,allowed:allowed) == 2)
        }
        for v in ["", "0", "-1", "02", "12", "1;2", "press 2", #"{"summary":"2","other":true}"#] {
            precondition(DesktopAX.selection(v,allowed:allowed) == nil)
        }
        let request = try DesktopAX.request(QuickQuestion(),goal:"search",labels:["1 AXButton Search"],previous:[])
        precondition(request.context == #"["1 AXButton Search"]"#)
        let el = AXUIElementCreateApplication(getpid())
        let c = DesktopAX.Control(id:1,element:el,role:"AXButton",title:"Search",box:.zero,edit:false)
        let changed = DesktopAX.Control(id:1,element:el,role:"AXButton",title:"Remove",box:.zero,edit:false)
        precondition(DesktopAX.unchanged(c,c) && !DesktopAX.unchanged(c,changed))
        let events = [RunEvent(title:"작업 분배",detail:"Claude → Codex",state:"running",time:""),
                      RunEvent(title:"Claude",detail:"",state:"ok",time:""),
                      RunEvent(title:"구현",detail:"CODEX · model",state:"running",time:""),
                      RunEvent(title:"재검토",detail:"CLAUDE · model",state:"running",time:"")]
        precondition(AgentTrace.lanes(events) == ["CLAUDE","CODEX"])
        // Light only on links that the runner reports as working.
        let done = RunEvent(title:"명령 실행",detail:"합계 · CODEX · model",state:"ok",time:"")
        let review = RunEvent(title:"독립 검토",detail:"CLAUDE · model",state:"running",time:"")
        func lit(_ events:[RunEvent],_ phase:String,_ live:Bool) -> [String] {
            AgentGraph(events:events,phase:phase,live:live,finished:!live,succeeded:false).links
                .filter { $0.state == .active }.map(\.to)
        }
        precondition(lit([done,review],"독립 검토",true) == ["CLAUDE"])
        precondition(lit([done],"격리 명령 실행",true) == ["shell"])
        precondition(lit([done],"외부 요청 확인",true).isEmpty)
        precondition(lit([done,review],"독립 검토",false).isEmpty)
        let choosing = RunEvent(title:"명령 실행",detail:"CODEX · model",state:"running",time:"")
        precondition(!AgentGraph(events:[choosing],phase:"도구 선택",live:true,finished:false,succeeded:false).nodes.contains { $0.id == "shell" })
        let agents = (1...8).map { SubAgent(id:"\($0)",provider:$0 == 8 ? "ANTIGRAVITY" : "CODEX",state:$0 == 1 ? "running" : "ok") }
        let both = AgentGraph(events:[choosing,choosing],phase:"세부 작업",live:true,finished:false,succeeded:false)
        precondition(both.nodes.contains { $0.kind == .ai && $0.note.contains("2") }, "parts at the same time are counted")
        let nested = AgentGraph(events:[choosing],agents:agents,phase:"도구 선택",live:true,finished:false,succeeded:false)
        let inner = nested.links.filter { $0.to.hasPrefix("agent-") }
        precondition(inner.count == 6 && nested.hidden == 1 && inner.allSatisfy { $0.from == "CODEX" })
        precondition(inner.filter { $0.state == .active }.map(\.to) == ["agent-1"])
        precondition(!AgentGraph(events:[done],agents:agents,phase:"종료",live:false,finished:true,succeeded:true).moving)
        let pair = [RunEvent(title:"세부 작업",detail:"CLAUDE · model",state:"running",time:""),
                    RunEvent(title:"세부 작업",detail:"CODEX · model",state:"running",time:""),
                    RunEvent(title:"세부 작업",detail:"ANTIGRAVITY · model",state:"ok",time:"")]
        let said = [PeerMessage(from:"CLAUDE",to:["CODEX","ANTIGRAVITY"],text:"합계는 42"),PeerMessage(from:"CODEX",to:["CLAUDE"],text:"같음")]
        func talking(_ talk:[PeerMessage],_ live:Bool) -> [AgentGraph.Peers] {
            AgentGraph(events:pair,talk:talk,phase:"세부 작업",live:live,finished:!live,succeeded:true).peers
        }
        precondition(talking([],true).isEmpty, "AIs that work without messages are not connected")
        precondition(talking(said,true) == [.init(a:"CLAUDE",b:"CODEX",out:true,back:true,state:.active),
                                            .init(a:"CLAUDE",b:"ANTIGRAVITY",out:true,back:false,state:.done)])
        precondition(talking(said,false).allSatisfy { $0.state == .done }, "no light after the run")
        let networkTurn = Turn(id:"demo", request:"", answer:"", attachments:[], files:[])
        func showsNetwork(_ status: String, finished: Bool = false) -> Bool {
            let run = Conversation(id:"demo", thread:"demo", folder:"", title:"", status:status, label:"", profile:"",
                                   pinned:false, archived:false, finished:finished, time:0)
            return AgentGraph.running(run, turn: networkTurn)
        }
        precondition(showsNetwork("running") && !showsNetwork("running", finished:true))
        for state in ["queued","paused_quota","awaiting_action","interrupted","failed","agent_done","verified"] {
            precondition(!showsNetwork(state), "Network outlived execution")
        }
        let failed = AgentGraph(events:[done],phase:"종료",live:false,finished:true,succeeded:false)
        precondition(failed.nodes.last?.state == .warning && !failed.moving)
        print("PASS desktop selection, malformed responses, stale targets and agent attribution")
    }
    do {
        let row = #"{"id":"demo","request":"","answer":"","status":"failed","label":"기록 손상","issue":"기록 손상","attachments":[],"files":[],"events":[],"steering":[],"permission":"manual"}"#
        let decoded = try JSONDecoder().decode(Turn.self,from:Data(row.utf8))
        precondition(decoded.issue=="기록 손상")
        let dir=URL(fileURLWithPath:"/tmp/"+UUID().uuidString)
        try FileManager.default.createDirectory(at:dir,withIntermediateDirectories:false)
        defer { try? FileManager.default.removeItem(at:dir) }
        try Data("<svg/>".utf8).write(to:dir.appendingPathComponent("logo.svg"))
        try Data("task-list-item-checkbox-wrapper-large".utf8).write(to:dir.appendingPathComponent("index.html"))
        try FileManager.default.createSymbolicLink(at:dir.appendingPathComponent("alias.js"),withDestinationURL:dir.appendingPathComponent("index.html"))
        let source=try SourceFolder(dir)
        precondition(source.excluded == ["alias.js — " + tr("링크")])
        precondition(source.names==["index.html","logo.svg"])
        let key="\\u003d"+"sk-"+String(repeating:"a",count:32)
        try Data(key.utf8).write(to:dir.appendingPathComponent("api.js"))
        precondition((try? SourceFolder(dir)) == nil)
    }
    let english = NSDictionary(contentsOfFile: "Resources/en.lproj/Localizable.strings") as! [String: String]
    for text in ["결과 폴더를 읽을 수 없습니다. 실행 Mac에서 이동 또는 삭제됐는지 확인하세요.",
                 "결과 파일 12개를 찾을 수 없습니다. 실행 Mac에서 이동 또는 삭제됐는지 확인하세요.",
                 "프로젝트 ZIP을 만들 수 없습니다. 결과 파일과 원본 기록을 확인하세요.",
                 "프로젝트가 1GB를 넘어 ZIP으로 만들 수 없습니다."] {
        let shown = trReply(text) { english[$0] ?? $0 }
        precondition(shown.range(of: "[가-힣]", options: .regularExpression) == nil, text)
        precondition(!text.contains("12") || shown.contains("12"))
    }
    precondition(runnerIssue("download", "프로젝트가 1GB를 넘어 ZIP으로 만들 수 없습니다.\n") == "프로젝트가 1GB를 넘어 ZIP으로 만들 수 없습니다.")
    precondition(runnerIssue("download", "/private/path: failure") == nil)
    precondition(runnerIssue("library", "프로젝트가 1GB를 넘어 ZIP으로 만들 수 없습니다.") == nil)
    // New comparison messages must also exist in the Korean application bundle.
    let korean = NSDictionary(contentsOfFile: "Resources/ko.lproj/Localizable.strings") as! [String: String]
    for text in ["비교 기록이 없거나 손상되어 AI가 요청을 받았는지 확인할 수 없습니다.",
                 "비교 기록이 없거나 손상되어 답변을 함께 볼 수 없습니다. 접수된 대화는 작업 목록에서 열 수 있습니다.",
                 "접수 여부를 확인하지 못해 기록을 남겼습니다. 실행 Mac 연결과 실행기 버전을 확인하세요. 확인 없이 삭제하면 늦게 도착한 요청이 실행될 수 있습니다.",
                 "확인 없이 삭제",
                 "비교 기록을 지우지 못했습니다. 이 Mac의 저장 공간과 권한을 확인하세요.",
                 "비교 기록이 없거나 손상되었습니다. 이 초안을 계속 사용하기 전에 저장된 요청 ID로 접수 여부를 확인합니다.",
                 "접수 여부를 확인하지 못했습니다. 실행 Mac에 연결한 뒤 다시 시도하세요.",
                 "비교 기록은 지웠지만 초안을 저장하지 못했습니다. 저장 공간과 권한을 확인한 뒤 해당 초안에서 ‘이 초안 계속 사용’을 다시 누르세요."] {
        precondition(korean[text] == text, text)
    }
    // Every text of the comparison screens needs an English translation.
    for text in ["비교 기록이 없거나 손상되어 AI가 요청을 받았는지 확인할 수 없습니다.",
                 "비교 기록이 없거나 손상되어 답변을 함께 볼 수 없습니다. 접수된 대화는 작업 목록에서 열 수 있습니다.",
                 "접수 여부를 확인하지 못해 기록을 남겼습니다. 실행 Mac 연결과 실행기 버전을 확인하세요. 확인 없이 삭제하면 늦게 도착한 요청이 실행될 수 있습니다.",
                 "확인 없이 삭제",
                 "비교 기록을 지우지 못했습니다. 이 Mac의 저장 공간과 권한을 확인하세요.",
                 "비교 기록이 없거나 손상되었습니다. 이 초안을 계속 사용하기 전에 저장된 요청 ID로 접수 여부를 확인합니다.",
                 "접수 여부를 확인하지 못했습니다. 실행 Mac에 연결한 뒤 다시 시도하세요.",
                 "비교 기록은 지웠지만 초안을 저장하지 못했습니다. 저장 공간과 권한을 확인한 뒤 해당 초안에서 ‘이 초안 계속 사용’을 다시 누르세요.",
                 "실행기의 모델 목록을 확인할 수 없습니다.",
                 "여러 AI 답변 비교"] {
        let shown = english[text] ?? ""
        precondition(!shown.isEmpty && shown.range(of: "[가-힣]", options: .regularExpression) == nil, text)
    }
    precondition(GitHubRepo.name("깃허브에 비공개 레포 my-test 만들어줘") == "my-test")
    precondition(GitHubRepo.name("깃허브에 공개 레포 my-test 만들어줘") == nil)
    precondition(GitHubRepo.name("깃허브에 비공개 레포 ../foo 생성") == nil)
    precondition(GitHubRepo.name("깃허브에 비공개 레포 repo.git 생성") == nil)
    precondition(Endpoint.prepare(Process(), mode: "stream fake; ls") != nil)
    let frame = try JSONDecoder().decode(Turn.self, from: Data("""
        {"id":"test","request":"Hello","answer":"","files":[],"attachments":[],"streamText":"한글 😄"}
        """.utf8))
    precondition(frame.streamText == "한글 😄")
    let update = RowPatch(base:"v1",order:["test"],changed:[frame])
    precondition(update.applying(to:[],token:"old") == nil)
    precondition(update.applying(to:[],token:"v1") == [frame])
    precondition(RowPatch<Turn>(base:"a",order:["unknown"],changed:[]).applying(to:[frame],token:"a") == nil)
    let models = SoloChoice.choices("ANTIGRAVITY", rows:["gemini-sample-high":["high"],"gemini-sample-low":["low"]])
    precondition(Set(models.map(\.family)) == ["gemini-sample"])
    precondition(Set(models.map(\.effort)) == ["low","high"])
    precondition(SoloChoice.choices("CODEX",rows:[:]).isEmpty)
    precondition(SoloChoice.choices("CLAUDE",rows:["haiku":[]]).first?.effort == "default")
    precondition(SoloChoice.title("claude-opus-5-6") == "Opus 5.6")
    precondition(SoloChoice.title("claude-haiku-4-5-20251001") == "Haiku 4.5")
    precondition(SoloChoice.title("sonnet") == "Sonnet")
    // Choices saved before 16.2 have no speed. Reading and writing them must not change them.
    let old = #"{"provider":"CODEX","model":"gpt-6-sol","effort":"low"}"#
    var speed = try JSONDecoder().decode(SoloChoice.self, from: Data(old.utf8))
    precondition(speed.fast == nil && speed == speed.standard)
    let written = String(decoding: try JSONEncoder().encode(speed), as: UTF8.self)
    precondition(!written.contains("fast"))
    speed.fast = true
    precondition(speed != speed.standard && speed.standard.fast == nil)
    // Every status that raises a notification also has a mark in the sidebar.
    for status in ["verified", "agent_done", "ai_reviewed", "awaiting_action", "needs_user", "review_incomplete",
                   "review_required", "tests_failed", "needs_fix", "failed", "interrupted", "agent_denied",
                   "paused_quota", "waiting_reset"] {
        precondition(JobAlerts.notice(status) != nil && ConversationState.mark(status) != nil, status)
    }
    precondition(ConversationState.mark("review_required")!.needsLook && !ConversationState.mark("verified")!.needsLook)
    precondition(ConversationState.mark("unknown") == nil)
    precondition(RunProgress.clock(-5) == "0:00" && RunProgress.clock(95) == "1:35" && RunProgress.clock(3661) == "1:01:01")
    func decode(_ json: String) throws -> LibraryReply {
        try JSONDecoder().decode(LibraryReply.self, from: Data(json.utf8))
    }
    let step = try decode(#"{"installProgress":{"package":"tree","done":1,"total":2,"stage":"check"}}"#)
    precondition(step.installProgress?.done == 1 && step.installProgress?.package == "tree")
    let legacy = try decode("{}")
    precondition(legacy.installProgress == nil)
    var patch = FilePatch("test", Data("처음\n같음\n끝\n".utf8), Data("시작\n같음\n완료\n".utf8))
    precondition(patch.sections.count == 2)
    patch.selected = [1]
    precondition(patch.output() == Data("처음\n같음\n완료\n".utf8))
    patch.selected = []
    precondition(patch.output() == patch.before)
    // Neither file ends with a line break. The line added below must stay a line of its own.
    var tail = FilePatch("test", Data("처음\n같음\n끝".utf8), Data("시작\n같음\n끝\n추가".utf8))
    precondition(tail.sections.count == 2)
    tail.selected = [1]
    precondition(tail.output() == Data("처음\n같음\n끝\n추가".utf8))
    try checkPartialRestore()
    let active = try JSONDecoder().decode(Conversation.self, from: Data("""
        {"id":"job","thread":"t","folder":"","title":"Test","status":"running","label":"running",
         "profile":"balanced","pinned":false,"archived":false,"finished":false,"time":1,
         "attemptID":"test","resumable":false}
        """.utf8))
    precondition(active.isActive && active.attemptID == "test" && active.resumable == false)
    let scan = try decode("""
        {"tools":[{"id":"node","name":"Node.js","found":true,"version":"24.21.0","installable":true,"relevant":false},
                  {"id":"go","name":"Go","found":false}],
         "cliUpdates":[{"id":"codex","state":"waiting"}],"automaticCLI":true}
        """)
    precondition(scan.tools?.count == 2 && scan.tools?.first?.version == "24.21.0")
    precondition(scan.pendingCLI && scan.automaticCLI == true)
    let list = try decode("""
        {"upgrades":{"formula:node":"25"},"tools":[{"id":"cask:test","name":"Test","found":false,
          "pendingUpgrades":{"node":"25"},"upgrades":{"node":"25"},"installable":true}]}
        """)
    precondition(list.upgrades?["formula:node"] == "25")
    precondition(list.tools?.first?.pendingUpgrades.isEmpty == true && list.tools?.first?.installable == false)
    var upgrade = DevTool(id:"formula:node",name:"node",found:true,version:"24",latest:"25")
    precondition(upgrade.confirmedVersions == ["node":"25"])
    upgrade.pendingUpgrades = ["node":"26", "icu4c":"78"]
    precondition(upgrade.confirmedVersions == upgrade.pendingUpgrades)
    let approval = try decode(#"{"upgradeNeeded":{"node":"25"}}"#)
    precondition(approval.upgradeNeeded?["node"] == "25")
    do {
        _ = try decode(#"{"tools":[{"id":"node","name":"Node.js"}]}"#)
        preconditionFailure("Missing detection state accepted")
    } catch DecodingError.keyNotFound(let key, _) {
        precondition(key.stringValue == "found")
    }
    print("Environment response checks passed")
}

import AppKit
import WebKit

@MainActor func checkSeenResults() {
    let keys = [Studio.seenKey, Studio.oldSeenKey], saved = keys.map { UserDefaults.standard.object(forKey: $0) }
    defer { for (key, value) in zip(keys, saved) { UserDefaults.standard.set(value, forKey: key) } }
    keys.forEach { UserDefaults.standard.removeObject(forKey: $0) }
    func job(_ id: String, _ status: String, _ attempt: String = "one") -> Conversation {
        Conversation(id: id, thread: id, folder: "", title: id, status: status, label: "", profile: "balanced",
                     pinned: false, archived: false, finished: status != "awaiting_action", time: 1, attemptID: attempt)
    }
    let model = Studio()
    model.selected = nil
    // Results from before the update stay quiet. An open approval always asks.
    model.jobs = [job("old", "review_required"), job("ask", "awaiting_action")]
    precondition(!model.needsLook(model.jobs[0]) && model.needsLook(model.jobs[1]))
    model.jobs = [job("new", "failed"), job("old", "review_required"), job("ask", "awaiting_action")]
    precondition(model.needsLook(model.jobs[0]))
    model.open(model.jobs[0], refreshNow: false)
    precondition(!model.needsLook(model.jobs[0]), "Opening a result marks it as seen")
    precondition(!Studio().needsLook(model.jobs[0]), "Seen results survive a restart")
    model.selected = nil
    model.jobs[0] = job("new", "tests_failed")
    precondition(model.needsLook(model.jobs[0]), "A new outcome of the same run is new again")
    model.open(model.jobs[0], refreshNow: false)
    precondition(!model.needsLook(model.jobs[0]))
    model.selected = nil
    model.jobs[0] = job("new", "tests_failed", "two")
    precondition(model.needsLook(model.jobs[0]), "The same failure after a retry is new again")
    // The list saved by 16.2.0 has no attempts. Seen results stay seen and unseen ones stay new.
    UserDefaults.standard.removeObject(forKey: Studio.seenKey)
    UserDefaults.standard.set(["old:review_required"], forKey: Studio.oldSeenKey)
    let updated = Studio()
    updated.selected = nil
    updated.jobs = [job("old", "review_required"), job("new", "failed")]
    precondition(!updated.needsLook(updated.jobs[0]) && updated.needsLook(updated.jobs[1]))
}

@MainActor func checkOfflineArtifact() async throws {
    for draft in [false, true] { try await checkPreview(draft) }
}

@MainActor private func checkPreview(_ draft: Bool) async throws {
    let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".html")
    let html = """
    <button onclick="this.textContent='done'">Start</button>
    <script>
    addEventListener('message', async () => {
      document.querySelector('button').click();
      let blocked = false;
      try { await fetch('data:text/plain,blocked'); } catch { blocked = true; }
      parent.postMessage(document.querySelector('button').textContent + ':' + blocked, '*')
    })
    </script>
    """
    try Data(html.utf8).write(to: url)
    let tab = PreviewTab()
    defer { tab.dispose(); try? FileManager.default.removeItem(at: url) }
    let edited = html.replacingOccurrences(of: "done", with: "edited")
    if draft {
        await tab.previewDraft(edited, file: url)
        let saved = try String(contentsOf: url, encoding: .utf8)
        precondition(saved == html && tab.source == edited && !tab.interactiveHTML)
    } else { tab.read(url) }
    for _ in 0..<150 {
        if tab.browser != nil && !tab.loading { break }
        try await Task.sleep(nanoseconds: 100_000_000)
    }
    guard let web = tab.browser else { throw CocoaError(.fileReadUnknown) }
    for mode in [false, true, false] {
        tab.displayHTML(interactive: mode)
        try await Task.sleep(nanoseconds: 300_000_000)
        let value: String = try await withCheckedThrowingContinuation { continuation in
        web.callAsyncJavaScript("""
        return await new Promise(resolve => {
            addEventListener("message", e=>resolve(e.data), {once:true});
            document.querySelector("iframe").contentWindow.postMessage("test","*");
            setTimeout(()=>resolve("stopped"), 900)
        })
        """, arguments: [:], in: nil, in: .page) { result in
            continuation.resume(with: result.map { $0 as? String ?? "" })
        }
        }
        guard value == (mode ? (draft ? "edited:true" : "done:true") : "stopped") else {
            print("Unexpected artifact state", mode, String(describing: value))
            throw CocoaError(.fileReadCorruptFile)
        }
    }
    print("PASS offline artifact start, button, connection policy, stop")
}

private func checkPartialRestore() throws {
    let manager = FileManager.default
    let root = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString).resolvingSymlinksInPath()
    try manager.createDirectory(at: root, withIntermediateDirectories: false)
    defer { try? manager.removeItem(at: root) }
    let dir = root.appendingPathComponent("backup")
    try manager.createDirectory(at: dir, withIntermediateDirectories: false)
    let old = Data("old".utf8), new = Data("new".utf8)
    let first = root.appendingPathComponent("file1"), second = root.appendingPathComponent("file2")
    try old.write(to: dir.appendingPathComponent("0"))
    try new.write(to: first)
    try new.write(to: second)
    let record = ApplyChanges.Record(root: root, entries: [
        .init(name: "file1", old: ApplyChanges.digest(old), new: ApplyChanges.digest(new), mode: 420),
        .init(name: "file2", old: nil, new: ApplyChanges.digest(new), mode: 420)])
    let path = dir.appendingPathComponent("record")
    try JSONEncoder().encode(record).write(to: path)
    try ApplyChanges.restore(dir, record, selected: [0])
    let remaining = try JSONDecoder().decode(ApplyChanges.Record.self, from: Data(contentsOf: path))
    let read1 = try Data(contentsOf: first), read2 = try Data(contentsOf: second)
    precondition(remaining.pending == [1] && read1 == old && read2 == new)
    try old.write(to: second)
    do {
        try ApplyChanges.restore(dir, remaining)
        preconditionFailure("changed file must block restoration")
    } catch is ApplyChanges.Conflict {}
    try new.write(to: second)
    try ApplyChanges.restore(dir, remaining)
    precondition(!manager.fileExists(atPath: second.path))
}

#if ENVIRONMENT_CONTRACT
// Check isolation before Studio can read persisted state or a fixture can own cleanup.
func isolatedDraftRoot() throws -> URL {
    let manager = FileManager.default
    let root = DraftShelf.root
    let resolved = root.resolvingSymlinksInPath()
    let temporary = manager.temporaryDirectory.resolvingSymlinksInPath()
    let contents = try manager.contentsOfDirectory(atPath: root.path)
    guard UUID(uuidString: root.lastPathComponent) != nil,
          resolved.deletingLastPathComponent().path == temporary.path,
          resolved.lastPathComponent == root.lastPathComponent,
          DraftNavigation.url.deletingLastPathComponent().path == root.path,
          contents.isEmpty else { fatalError("Refusing a non-isolated draft fixture") }
    return root
}

@MainActor func checkTrashContract() async throws {
    #if !LOCAL_ONLY
    precondition(Endpoint.issue(255, "Permission denied (publickey).") == Endpoint.authIssue)
    precondition(Endpoint.issue(255, "Host key verification failed. Permission denied") == Endpoint.hostKeyIssue)
    precondition(Endpoint.issue(1, "Permission denied") != Endpoint.authIssue)
    precondition(Endpoint.issue(255, "No route to host") == "연결 안 됨 · SSH 연결 확인")
    for alias in ["-V", "name;echo", "name\n", "name other", "$(date)", "user@host"] {
        for remember in [true, false] {
            precondition(Endpoint.authenticationScript(for: alias, remember: remember) == nil)
        }
    }
    let suite = "SSH.fixture." + UUID().uuidString
    let defaults = UserDefaults(suiteName: suite)!
    defer { defaults.removePersistentDomain(forName: suite) }
    let initial = Endpoint.connectionArguments("test-host", defaults: defaults)
    precondition(!initial.joined().contains("UseKeychain") && initial.contains("-oBatchMode=yes"))
    for remember in [true, false] {
        let script = Endpoint.authenticationScript(for: "test-host", remember: remember)!
        let commands = script.split(separator: "\n").filter { $0.hasPrefix("/usr/bin/ssh ") }
        precondition(commands.count == 2)
        precondition(commands[0].contains("-oBatchMode=no"))
        for line in commands {
            for argument in ["StrictHostKeyChecking=yes", "ForwardAgent=no", "ClearAllForwardings=yes",
                             "PreferredAuthentications=publickey", "ControlPath=none", "-- test-host true"] {
                precondition(line.contains(argument))
            }
            if remember {
                precondition(line.contains("UseKeychain=yes") && line.contains("IdentityAgent=none"))
                precondition(line.contains("AddKeysToAgent=no") && !line.contains("1h"))
            } else {
                precondition(line.contains("UseKeychain=no") && line.contains("AddKeysToAgent=1h"))
            }
        }
        precondition(commands[1].contains("-oBatchMode=yes"))
        let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let ok = file.appendingPathExtension("ok"), done = file.appendingPathExtension("done")
        defer { try? FileManager.default.removeItem(at: ok); try? FileManager.default.removeItem(at: done) }
        let pid = file.appendingPathExtension("pid")
        defer { try? FileManager.default.removeItem(at: pid) }
        let expired = ContinuousClock.now - .seconds(1)
        precondition(!Endpoint.shouldWait(file, deadline: expired))
        precondition(Endpoint.shouldWait(file, deadline: ContinuousClock.now + .seconds(60)))
        try Data("-1".utf8).write(to: pid)
        precondition(!Endpoint.promptIsOpen(file))
        try Data(String(ProcessInfo.processInfo.processIdentifier).utf8).write(to: pid)
        precondition(Endpoint.shouldWait(file, deadline: expired))
        let before = Endpoint.remembers("test-host", defaults: defaults)
        let waiting = try Endpoint.finishAuthentication(file, alias: "test-host", remember: remember, defaults: defaults)
        precondition(!waiting)
        try Data().write(to: done)
        do {
            _ = try Endpoint.finishAuthentication(file, alias: "test-host", remember: remember, defaults: defaults)
            fatalError("Failed authentication must not change preferences")
        } catch Endpoint.AuthenticationError.failed {}
        precondition(Endpoint.remembers("test-host", defaults: defaults) == before)
        try Data().write(to: ok)
        let success = try Endpoint.finishAuthentication(file, alias: "test-host", remember: remember, defaults: defaults)
        precondition(success)
        let reopened = UserDefaults(suiteName: suite)!
        precondition(Endpoint.remembers("other", defaults: reopened) == nil)
        precondition(Endpoint.remembers("TEST-HOST", defaults: reopened) == nil)
        let args = Endpoint.connectionArguments("test-host", defaults: reopened)
        precondition(args.contains(remember ? "-oUseKeychain=yes" : "-oUseKeychain=no"))
        precondition(args.contains("-oBatchMode=yes") && args.contains("-oStrictHostKeyChecking=yes"))
        precondition(args.suffix(2) == ["--", "test-host"])
    }
    print("PASS SSH Keychain, temporary access, failed authentication and host isolation")
    #endif
    let fixtureRoot = try isolatedDraftRoot()
    defer { try? FileManager.default.removeItem(at: fixtureRoot) }
    let studio = Studio()
    let attachment = DraftShelf.root.appendingPathComponent("original.pdf")
    try Data("original".utf8).write(to: attachment)
    let source = Studio.Draft(key: "stopped", profile: "deep")
    studio.drafts[source.key] = source
    source.text = "unsent"
    source.files = [attachment]
    source.parent = "previous"
    source.pending = "not-sent"
    var ok = try await studio.trashThread(source.key, folder: "project", choice: .discard) { fatalError() }
    precondition(!ok)
    source.pending = nil
    ok = try await studio.trashThread(source.key, folder: "project", choice: .discard) { false }
    precondition(!ok && studio.drafts[source.key] === source && DraftShelf.records().first?.text == "unsent")
    let key = "new-project"
    let occupied = Studio.Draft(key: key)
    studio.drafts[key] = occupied
    occupied.text = "other"
    ok = try await studio.trashThread(source.key, folder: "project", choice: .move) { fatalError() }
    precondition(!ok && occupied.text == "other")
    occupied.clear()
    ok = try await studio.trashThread(source.key, folder: "project", choice: .discard) {
        source.text = "new edit"
        return true
    }
    precondition(!ok && studio.drafts[source.key]?.text == "new edit")
    ok = try await studio.trashThread(source.key, folder: "project", choice: .move) { true }
    precondition(ok && studio.drafts[source.key] == nil && !source.save() && !occupied.save())
    let moved = studio.drafts[key]!
    precondition(moved.text == "new edit" && moved.profile == "deep" && moved.files == [attachment])
    precondition(moved.stamps == source.stamps && moved.parent == nil && moved.pending == nil)
    let saved = DraftShelf.records()
    precondition(saved.count == 1 && saved.first?.key == key && saved.first?.files == [attachment])
    let discard = Studio.Draft(key: "discard")
    studio.drafts[discard.key] = discard
    discard.files = [attachment]
    ok = try await studio.trashThread(discard.key, folder: "project", choice: .discard) { true }
    precondition(ok && studio.drafts[discard.key] == nil && DraftShelf.records().count == 1)
    let contents = try Data(contentsOf: attachment)
    precondition(contents == Data("original".utf8))
    ok = try await studio.trashThread("no-draft", folder: "", choice: .plain) { true }
    precondition(ok)
    print("PASS trash, draft move/discard, pending sends, conflicts and original files")
    try await checkStoppedUpload(attachment)
    await checkSchedulesAndComparison()
    await checkComparisonRemoval()
    do {
        let s = Studio()
        let job = Conversation(id: "decision", thread: "decision", folder: "other", title: "Test",
            status: "needs_user", label: "", profile: "deep", pinned: false, archived: false, finished: true, time: 1)
        s.jobs = [job]
        s.open(job, refreshNow: false)
        var turn = Turn(issue: "사용자 결정 또는 환경 확인 필요", id: job.id, request: "Test", answer: "Result", attachments: [], files: [])
        s.turns = [turn]
        let d = s.draft
        precondition(s.canDecide(job.id) && !s.canDecide("older"))
        s.didSync("offline")
        precondition(!s.canDecide(job.id))
        s.didSync()
        d.text = "unsent"
        precondition(!s.beginContinuation(job.id, item: d, retry: false) && d.text == "unsent")
        d.text = ""
        d.files = [attachment]
        precondition(!s.beginContinuation(job.id, item: d, retry: false) && d.files == [attachment])
        d.files = []
        turn.check = "검증 환경 확인 필요"
        s.turns = [turn]
        precondition(!s.beginContinuation(job.id, item: d, retry: false))
        for retry in [true, false] {
            if !retry { turn.check = nil; s.turns = [turn] }
            d.permission = .turbo
            precondition(s.beginContinuation(job.id, item: d, retry: retry))
            precondition(!s.beginContinuation(job.id, item: d, retry: retry))
            s.post = { submission, _ in
                precondition(submission.parentID == "decision" && submission.permission == .manual)
                precondition(submission.files.isEmpty && submission.requestID != nil)
                precondition(submission.text == tr(retry ? "실행 환경과 검증 조건을 다시 확인하고 가능한 작업을 이어서 진행해 주세요." : "제안한 다음 단계를 승인합니다. 검증 조건을 유지하고 필요한 실행 권한은 별도로 요청하세요."))
                return reply(#"{"id":"next","message":"","state":"accepted"}"#)
            }
            let result = await s.deliver(d, probe: false)
            precondition(result == "next" && !d.hasContent && d.pending == nil)
            s.sending = false
        }
        s.turns = []
        precondition(!s.canDecide(job.id))
    }


    let stopped = Conversation(id: "job", thread: "thread", folder: "other", title: "Test",
        status: "interrupted", label: "", profile: "deep", pinned: false, archived: false, finished: false, time: 1)
    studio.jobs = [stopped]
    studio.sending = true
    studio.open(stopped, refreshNow: false)
    precondition(studio.selected == nil)
    studio.showReceipt(stopped.id, refreshNow: false)
    precondition(studio.current == stopped && studio.sending)
    studio.sending = false
    studio.error = "action failed"
    studio.didSync("offline")
    studio.didSync()
    precondition(studio.error == "action failed" && studio.syncError.isEmpty)
    let held = studio.draft
    held.text = "move me"
    held.files = [attachment]
    held.pending = "pending"
    held.waitFor = "files"
    let outcome = await studio.deliver(held, probe: false)
    precondition(outcome == nil && !held.problem.isEmpty && held.pending != nil)
    studio.moveStoppedDraft()
    precondition(studio.selected == stopped.thread)
    held.cancelPending()
    studio.moveStoppedDraft()
    precondition(studio.selected == nil && studio.draftKey == "new-other" && studio.draft.text == "move me")
    precondition(studio.draft.files == [attachment] && studio.jobs == [stopped])
    studio.changeFolder("project")
    precondition(studio.draftKey == "new-other" && studio.drafts[key] === moved)

    studio.changeFolder("free")
    precondition(studio.draftKey == "new-free" && studio.draft.text == "move me" && studio.draft.files == [attachment])
    precondition(studio.drafts["new-other"] == nil)
    do {
        try DraftShelf.insert(studio.draft.record)
        preconditionFailure("Existing draft overwritten")
    } catch {}
    let older = PublishedFile(name: "a.pdf", bytes: 8, sha: "first")
    let newer = PublishedFile(name: "a.pdf", bytes: 8, sha: "second")
    let savedFile = FileDownloads.Saved(older, attachment)
    precondition(savedFile.current(older) == attachment && savedFile.current(newer) == nil)
    let destination = attachment.deletingLastPathComponent().appendingPathComponent(UUID().uuidString)
    try Data().write(to: destination)
    let sink = try FileHandle(forWritingTo: destination)
    defer { try? sink.close(); try? FileManager.default.removeItem(at: destination) }
    let upload = try Submission.read([attachment])[0]
    try Data("replaced".utf8).write(to: attachment, options: .atomic)
    precondition(savedFile.current(older) == nil)
    do {
        try upload.stream(sink)
        preconditionFailure("Accepted a replaced attachment")
    } catch is Submission.Issue {}
    // Simulate a same-length save between upload blocks. EOF must be short.
    let large = Data(repeating: 65, count: 1_048_580)
    try large.write(to: attachment, options: .atomic)
    let changing = try Submission.read([attachment])[0]
    precondition(changing.bytes == large.count, "Stale size after file replacement")
    var sent = 0
    do {
        try changing.stream(sink) { count in
            sent += count
            if sent == 1_048_576 {
                let writer = try! FileHandle(forWritingTo: attachment)
                try! writer.seek(toOffset: UInt64(sent))
                try! writer.write(contentsOf: Data("BBBB".utf8))
                try! writer.close()
                try! FileManager.default.setAttributes([.modificationDate: Date(timeIntervalSince1970: 1000)], ofItemAtPath: attachment.path)
            }
        }
        preconditionFailure("Accepted a file modified in transit")
    } catch is Submission.Issue { precondition(sent == 1_048_576) }
    let delivered = try sink.offset()
    precondition(delivered == 1_048_576)
    let available = SoloChoice.choices("CLAUDE", rows: ["model-a": ["high"]])
    precondition(SoloCatalog.fallback(available) == available.first && !available.isEmpty)
    precondition(SoloCatalog.fallback([]) == nil)
    print("PASS receipt navigation, stopped draft, sync, download freshness, attachment identity and Solo fallback")
}
#endif

/// Stopping an upload must never lead to a second, automatic one.
private final class PostLog: @unchecked Sendable {
    private let lock = NSLock()
    private var values: [String] = []
    func add(_ value: String) { lock.withLock { values.append(value) } }
    var all: [String] { lock.withLock { values } }
}
private func reply(_ json: String) -> Submission.Receipt {
    try! JSONDecoder().decode(Submission.Receipt.self, from: Data(json.utf8))
}
@MainActor private func checkStoppedUpload(_ attachment: URL) async throws {
    let absent = #"{"id":null,"message":"","state":"absent"}"#
    func sample(_ key: String) -> Studio.Draft {
        let item = Studio.Draft(key: key)
        item.text = "send this"
        item.files = [attachment]
        item.pending = "request-" + key
        return item
    }
    let refused = #"{"id":null,"message":"","state":"cancelled"}"#
    for (name, receipt) in [("lost", refused), ("old-worker", absent), ("arrived", #"{"id":"job-1","message":"","state":"accepted"}"#)] {
        let studio = Studio(), log = PostLog(), item = sample("stop-" + name)
        studio.drafts = [item.key: item]
        studio.post = { submission, _ in
            log.add(submission.format)
            if submission.format == "receipt" {
                let body = try! JSONEncoder().encode(submission)
                precondition(String(decoding: body, as: UTF8.self).contains(#""cancel":true"#))
                return reply(receipt)
            }
            precondition(submission.cancel == nil)
            DispatchQueue.main.sync { MainActor.assumeIsolated { item.stopSending() } }
            precondition(UploadControl.shared.isStopped("request-" + item.key))
            throw Submission.Issue(detail: "terminated")
        }
        let id = await studio.deliver(item, probe: false)
        await studio.drain()
        precondition(log.all.filter { $0 != "receipt" }.count == 1, "A stopped request was sent again")
        precondition(item.pending == nil && !item.stopped && studio.uploading == nil)
        if name != "arrived" {
            precondition(log.all.count == (name == "lost" ? 2 : 3))
            precondition(id == nil && item.text == "send this" && item.files == [attachment] && !item.problem.isEmpty)
        } else {
            precondition(id == "job-1" && item.text.isEmpty)
        }
        item.clear()
    }
    // Offline, then a restart: the stop is remembered and only the receipt is checked.
    let studio = Studio(), log = PostLog(), item = sample("stop-offline")
    item.stopSending()
    studio.post = { submission, _ in
        log.add(submission.format)
        throw Submission.Issue(detail: "offline")
    }
    let none = await studio.deliver(item, probe: true)
    precondition(none == nil && item.pending != nil && item.stopped)
    let saved = DraftShelf.records().first { $0.key == item.key }!
    let reopened = Studio.Draft(key: item.key, record: saved)
    precondition(reopened.stopped)
    let kept = DraftShelf.records().first { $0.key == item.key }
    precondition(kept?.pending == saved.pending && kept?.stopped == true, "Opening a draft must not rewrite it half-loaded")
    studio.drafts = [reopened.key: reopened]
    studio.post = { submission, _ in log.add(submission.format); return reply(absent) }
    await studio.drain()
    precondition(Set(log.all) == ["receipt"] && reopened.pending == nil && reopened.text == "send this")
    reopened.clear()
    print("PASS stopped uploads are never sent again, also after a restart")
}

@MainActor func checkSchedulesAndComparison() async {
    // Schedules: what the editor sends, and what it reads back.
    func fields(_ rule: ScheduleRule) -> [String: Any] {
        try! JSONSerialization.jsonObject(with: Data(try! rule.json().utf8)) as! [String: Any]
    }
    var rule = ScheduleRule()
    rule.text = "Morning summary"
    rule.date = Calendar(identifier: .gregorian).date(from: DateComponents(year: 2027, month: 3, day: 4, hour: 7, minute: 5))!
    precondition(fields(rule)["kind"] as? String == "days" && fields(rule)["days"] as? [Int] == Array(1...7))
    precondition(fields(rule)["time"] as? String == "07:05" && fields(rule)["at"] == nil)
    rule.rhythm = "once"
    precondition(fields(rule)["at"] as? String == "2027-03-04T07:05" && fields(rule)["days"] == nil)
    rule.rhythm = "hours"
    rule.thread = "root"
    rule.folder = "ignored"
    precondition(fields(rule)["every"] as? Int == 6 && fields(rule)["folder"] as? String == "" && fields(rule)["thread"] as? String == "root")
    rule.rhythm = "days"
    rule.days = []
    precondition(!rule.valid)
    let reply = #"{"schedules":[{"id":"a","text":"T","profile":"deep","kind":"days","time":"09:30","days":[1,2,3,4,5],"next":1798504200,"enabled":true,"resume":false,"folder":"","now":null,"pending":null,"failures":0,"last":{"at":1798417800,"state":"skipped","detail":"x","run":null,"counted":null}}],"background":false,"offset":32400}"#
    let parsed = try! JSONDecoder().decode(LibraryReply.self, from: Data(reply.utf8))
    let restored = ScheduleRule(parsed.schedules![0])
    precondition(restored.rhythm == "weekdays" && restored.id == "a" && restored.profile == "deep")
    precondition(fields(restored)["time"] as? String == "09:30")
    precondition(Schedule.moment(1798504200, offset: 32400).contains("30") && Schedule.moment(1798504200, offset: 0) != Schedule.moment(1798504200, offset: 32400))
    let schedules = Schedules()
    schedules.take(parsed)
    precondition(schedules.items?.count == 1 && !schedules.background && schedules.error.isEmpty)
    schedules.take(try! JSONDecoder().decode(LibraryReply.self, from: Data("{}".utf8)))
    precondition(schedules.items?.count == 1 && !schedules.error.isEmpty, "An old runner must not look like an empty list")

    // Comparison: one job per AI, a lost reply is looked up and never sent twice.
    let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".json")
    defer { try? FileManager.default.removeItem(at: url) }
    let book = Comparisons(url), studio = Studio(), log = PostLog()
    let draft = studio.draft
    draft.text = "Which one?"
    let choices = ["CLAUDE", "CODEX", "ANTIGRAVITY"].map { SoloChoice(provider: $0, model: "m", effort: "medium") }
    precondition(studio.canCompare)
    let one = await studio.compare([choices[0]], in: book)
    precondition(one == nil)
    studio.post = { submission, _ in
        log.add(submission.format + (submission.options?.solo?.provider ?? ""))
        precondition(submission.requestID != nil && submission.permission == .manual)
        if submission.format == "receipt" { return try! JSONDecoder().decode(Submission.Receipt.self, from: Data(#"{"id":"job-CODEX","message":""}"#.utf8)) }
        precondition(submission.parentID == nil && submission.options?.fork == false)
        if submission.options?.solo?.provider == "CODEX" { throw Submission.Issue(detail: "lost") }
        return try! JSONDecoder().decode(Submission.Receipt.self, from: Data("{\"id\":\"job-\(submission.options!.solo!.provider)\",\"message\":\"\"}".utf8))
    }
    let id = await studio.compare(choices, in: book)!
    precondition(log.all == ["soloCLAUDE", "soloCODEX", "soloANTIGRAVITY"] && draft.text.isEmpty && !studio.sending)
    var item = book.items.first { $0.id == id }!
    precondition(item.entries.map(\.run) == ["job-CLAUDE", nil, "job-ANTIGRAVITY"] && item.entries[1].issue == "lost")
    precondition(Set(item.entries.map(\.id)).count == 3)
    let normal = studio.post
    studio.post = { submission, progress in
        precondition(submission.cancel == nil, "Looking must not refuse a request that is still being sent")
        return try normal(submission, progress)
    }
    await studio.recheck(item, in: book)
    item = Comparisons(url).items.first { $0.id == id }!
    precondition(item.entries[1].run == "job-CODEX" && item.entries[1].issue == nil && log.all.count == 4 && log.all.last == "receipt")
    precondition(book.holding("job-CODEX")?.id == id && book.holding("other") == nil)
    // Interrupted halfway: the draft remembers it, also after a restart, and cannot be compared again by accident.
    draft.text = "Again"
    studio.post = { submission, _ in
        log.add("again-" + submission.format)
        DispatchQueue.main.sync { MainActor.assumeIsolated {
            let record = DraftShelf.records().first { $0.key == draft.key }
            precondition(record?.comparing != nil && Studio.Draft(key: draft.key, record: record).comparing != nil)
        } }
        if submission.format == "receipt" { throw Submission.Issue(detail: "offline") }
        throw Submission.Issue(detail: "refused")
    }
    let uncertain = await studio.compare(choices, in: book)!
    precondition(draft.text == "Again" && draft.comparing == uncertain && !studio.canCompare)
    draft.comparing = nil
    // An older runner cannot refuse a late arrival. "Not there yet" is no proof.
    studio.post = { submission, _ in
        if submission.format == "receipt" { return try! JSONDecoder().decode(Submission.Receipt.self, from: Data(#"{"id":null,"message":"","state":"absent"}"#.utf8)) }
        throw Submission.Issue(detail: "refused")
    }
    let late = await studio.compare(choices, in: book)!
    precondition(draft.text == "Again" && draft.comparing == late)
    draft.comparing = nil
    // Every AI confirmed that it has nothing: the draft is free again and the reason stays visible.
    studio.post = { submission, _ in
        if submission.format == "receipt" {
            precondition(submission.cancel == true, "The last lookup must refuse a late arrival")
            return try! JSONDecoder().decode(Submission.Receipt.self, from: Data(#"{"id":null,"message":"","state":"cancelled"}"#.utf8))
        }
        throw Submission.Issue(detail: "refused")
    }
    let nobody = await studio.compare(choices, in: book)!
    precondition(draft.text == "Again" && draft.comparing == nil && studio.canCompare)
    precondition(book.items.first { $0.id == nobody }!.entries.allSatisfy { $0.unsent == true && $0.issue == "refused" })
    book.remove(nobody)
    precondition(!Comparisons(url).items.contains { $0.id == nobody } && Comparisons(url).items.contains { $0.id == id })
    // Without a saved record nothing is sent, and the draft stays.
    try! Data("{".utf8).write(to: url)
    let damaged = Comparisons(url)
    draft.text = "Keep me"
    let before = log.all.count
    studio.post = { submission, _ in log.add(submission.format); throw Submission.Issue(detail: "unexpected") }
    let refused = await studio.compare(choices, in: damaged)
    precondition(refused == nil && log.all.count == before && draft.text == "Keep me" && !draft.problem.isEmpty)
    precondition(try! Data(contentsOf: url) == Data("{".utf8))
    draft.clear()
    print("PASS schedules and answer comparison")
}

/// Remembers refused requests like the real runner, and counts what it would start.
private final class LateRunner: @unchecked Sendable {
    private let lock = NSLock()
    private var refusedKeys = Set<String>()
    private var startedKeys: [String] = []
    var refused: Set<String> { lock.withLock { refusedKeys } }
    var started: [String] { lock.withLock { startedKeys } }
    func post(_ submission: Submission) -> Submission.Receipt {
        lock.withLock { () -> Submission.Receipt in
            let key = submission.requestID!
            if submission.format == "receipt" {
                guard submission.cancel == true else { return reply(#"{"id":null,"message":"","state":"absent"}"#) }
                refusedKeys.insert(key)
            }
            if refusedKeys.contains(key) { return reply(#"{"id":null,"message":"","state":"cancelled"}"#) }
            startedKeys.append(key)
            return reply(#"{"id":"late-job","message":"","state":"accepted"}"#)
        }
    }
}

/// Deleting a comparison must first settle every request that may still arrive.
@MainActor private func checkComparisonRemoval() async {
    let manager = FileManager.default
    let url = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".json")
    let file = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".pdf")
    defer { try? manager.removeItem(at: url); try? manager.removeItem(at: file) }
    try! Data("original".utf8).write(to: file)
    let cancelled = #"{"id":null,"message":"","state":"cancelled"}"#
    let absent = #"{"id":null,"message":"","state":"absent"}"#
    let arrived = #"{"id":"job-1","message":"","state":"accepted"}"#
    let choices = ["CLAUDE", "CODEX"].map { SoloChoice(provider: $0, model: "m", effort: "medium") }
    // The app ended while it was sending: no receipt is known and the draft points to the record.
    @MainActor func interrupted(_ book: Comparisons, _ draft: Studio.Draft) -> AnswerSet {
        let item = AnswerSet(request: "Keep me", date: Date(), entries: choices.map { .init(id: AnswerSet.key(), solo: $0) })
        let recorded = book.save(item)
        draft.text = "Keep me"
        draft.files = [file]
        draft.comparing = item.id
        let saved = draft.save()
        precondition(recorded && saved)
        return item
    }

    // The first final lookup finds a job. Losing the history during the next
    // lookup must not make that cached job sufficient to clear the draft.
    for damaged in [false, true] {
        let path = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".json")
        let backup = path.appendingPathExtension("backup")
        defer { try? manager.removeItem(at: path); try? manager.removeItem(at: backup) }
        let book = Comparisons(path), studio = Studio(), log = PostLog()
        let draft = studio.draft
        draft.text = "Keep the interrupted comparison"
        let broken = Data("{".utf8)
        studio.post = { submission, _ in
            let key = submission.requestID!
            if submission.format == "solo" {
                log.add(key)
                throw Submission.Issue(detail: "lost reply")
            }
            precondition(submission.format == "receipt" && submission.cancel == true)
            precondition(log.all.count == 2)
            if key == log.all[0] { return reply(arrived) }
            precondition(key == log.all[1])
            let original = try Data(contentsOf: path)
            try original.write(to: backup, options: .atomic)
            if damaged {
                try broken.write(to: path, options: .atomic)
            } else {
                try FileManager.default.removeItem(at: path)
            }
            return reply(cancelled)
        }
        let result = await studio.compare(choices, in: book)
        guard let id = result else { preconditionFailure("Missing interrupted comparison") }
        let keys = log.all
        precondition(keys.count == 2 && Set(keys).count == 2)
        precondition(book.items.first { $0.id == id }?.entries.first?.run == "job-1")
        precondition(draft.text == "Keep the interrupted comparison" && draft.comparing == id)
        precondition(draft.comparisonRequestIDs == keys && !studio.canCompare && !studio.sending)
        let saved = DraftShelf.records().first { $0.key == draft.key }
        precondition(saved?.text == draft.text && saved?.comparing == id && saved?.comparisonRequestIDs == keys)
        if damaged {
            precondition(try! Data(contentsOf: path) == broken)
        } else {
            precondition(!manager.fileExists(atPath: path.path))
        }
        let valid = try! Data(contentsOf: backup)
        try! valid.write(to: path, options: .atomic)
        let retryLog = PostLog()
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true)
            retryLog.add(submission.requestID!)
            return reply(cancelled)
        }
        let removed = await studio.removeComparison(id, in: book)
        precondition(removed == .removed && retryLog.all == [keys[1]])
        precondition(!Comparisons(path).items.contains { $0.id == id })
        precondition(draft.comparing == nil && draft.comparisonRequestIDs == nil)
        precondition(draft.text == "Keep the interrupted comparison" && studio.canCompare)
        let recovered = DraftShelf.records().first { $0.key == draft.key }
        precondition(recovered?.text == draft.text && recovered?.comparing == nil && recovered?.comparisonRequestIDs == nil)
        draft.clear()
    }

    // Recovering one accepted job must not clear a draft while another receipt is unknown.
    for (name, response) in [("offline", nil as String?), ("absent", Optional(absent))] {
        let path = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".json")
        defer { try? manager.removeItem(at: path) }
        let book = Comparisons(path), studio = Studio()
        let draft = studio.draft
        let sent = PostLog(), checked = PostLog()
        draft.text = "Keep after partial receipt recovery"
        draft.files = [file]
        studio.post = { submission, _ in
            let key = submission.requestID!
            if submission.format == "solo" {
                sent.add(key)
                throw Submission.Issue(detail: "lost submission reply")
            }
            precondition(submission.format == "receipt" && submission.cancel == true)
            precondition(sent.all.count == 2)
            checked.add(key)
            if key == sent.all[0] { return reply(arrived) }
            precondition(key == sent.all[1])
            guard let response else { throw Submission.Issue(detail: "offline") }
            return reply(response)
        }
        guard let id = await studio.compare(choices, in: book) else {
            preconditionFailure("Missing partially recovered comparison")
        }
        let keys = sent.all
        precondition(keys.count == 2 && Set(keys).count == 2 && checked.all == keys, name)
        let reopened = Comparisons(path)
        let item = reopened.items.first { $0.id == id }!
        precondition(item.entries.map(\.run) == ["job-1", nil] && item.unsettled, name)
        precondition(item.entries.map(\.id) == keys, name)
        precondition(draft.comparing == id && draft.comparisonRequestIDs == keys, name)
        precondition(draft.text == "Keep after partial receipt recovery" && draft.files == [file], name)
        precondition(!studio.sending && !studio.canCompare, name)
        let locked = DraftShelf.records().first { $0.key == draft.key }!
        precondition(locked.comparing == id && locked.comparisonRequestIDs == keys, name)
        precondition(locked.text == draft.text && locked.files == [file], name)
        let kept = await studio.removeComparison(id, in: reopened)
        precondition(kept == .unsettled && checked.all == keys + [keys[1]], name)
        precondition(Comparisons(path).items.first { $0.id == id }?.unsettled == true, name)
        precondition(draft.comparing == id && draft.comparisonRequestIDs == keys, name)
        let runner = LateRunner(), retry = PostLog()
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true)
            precondition(submission.requestID == keys[1])
            retry.add(submission.requestID!)
            return runner.post(submission)
        }
        let removed = await studio.removeComparison(id, in: reopened)
        precondition(removed == .removed && retry.all == [keys[1]], name)
        precondition(sent.all == keys && Comparisons(path).items.isEmpty, name)
        precondition(draft.comparing == nil && draft.comparisonRequestIDs == nil, name)
        precondition(draft.text == locked.text && draft.files == [file] && studio.canCompare, name)
        let saved = DraftShelf.records().first { $0.key == draft.key }!
        precondition(saved.comparing == nil && saved.comparisonRequestIDs == nil, name)
        precondition(saved.text == locked.text && saved.files == locked.files, name)
        let late = runner.post(Submission(text: saved.text, profile: saved.profile, format: "solo",
            autoResume: saved.resume, files: try! Submission.read(saved.files, stamps: saved.stamps),
            preview: false, requestID: keys[1]))
        precondition(late.id == nil && late.state == "cancelled" && runner.started.isEmpty, name)
        precondition(try! Data(contentsOf: file) == Data("original".utf8))
        draft.clear()
    }

    // Switching conversations must not expose an in-flight comparison to either deletion action.
    do {
        let path = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".json")
        defer { try? manager.removeItem(at: path) }
        let book = Comparisons(path), studio = Studio(), log = PostLog()
        let active = studio.draft
        let background = Studio.Draft(key: "sending-" + UUID().uuidString)
        studio.drafts[background.key] = background
        let item = AnswerSet(request: "Keep the background draft", date: Date(), entries: choices.map {
            .init(id: AnswerSet.key(), solo: $0)
        })
        let keys = item.entries.map(\.id)
        precondition(book.save(item))
        background.text = item.request
        background.files = [file]
        precondition(background.beginComparison(item.id, requestIDs: keys))
        precondition(studio.draft === active && active !== background && active.comparing != item.id)
        let original = try! Data(contentsOf: path)
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true)
            log.add(submission.requestID!)
            return reply(cancelled)
        }
        studio.sending = true
        for force in [false, true] {
            let result = await studio.removeComparison(item.id, in: book, force: force)
            precondition(result == .unsettled && log.all.isEmpty)
            precondition(try! Data(contentsOf: path) == original)
            precondition(book.items == [item])
            precondition(background.comparing == item.id && background.comparisonRequestIDs == keys)
            precondition(background.text == item.request && background.files == [file])
            let saved = DraftShelf.records().first { $0.key == background.key }!
            precondition(saved.comparing == item.id && saved.comparisonRequestIDs == keys)
            precondition(saved.text == item.request && saved.files == [file])
        }
        studio.sending = false
        let removed = await studio.removeComparison(item.id, in: book)
        precondition(removed == .removed && log.all == keys)
        precondition(Comparisons(path).items.isEmpty)
        precondition(background.comparing == nil && background.comparisonRequestIDs == nil)
        precondition(background.text == item.request && background.files == [file])
        let recovered = DraftShelf.records().first { $0.key == background.key }!
        precondition(recovered.comparing == nil && recovered.comparisonRequestIDs == nil)
        precondition(recovered.text == item.request && recovered.files == [file])
        precondition(try! Data(contentsOf: file) == Data("original".utf8))
        background.clear()
    }

    // Everything refused, or one AI already has it: settled, and never sent again.
    for (name, first) in [("refused", cancelled), ("arrived", arrived)] {
        let book = Comparisons(url), studio = Studio(), log = PostLog()
        let draft = studio.draft
        let item = interrupted(book, draft)
        let other = Studio.Draft(key: "other-" + name)
        studio.drafts[other.key] = other
        other.text = "Other"
        other.comparing = item.id
        let key = item.entries[0].id
        studio.post = { submission, _ in
            log.add(submission.format)
            precondition(submission.format == "receipt" && submission.cancel == true, "Deleting must refuse a late arrival")
            return reply(submission.requestID == key ? first : cancelled)
        }
        let result = await studio.removeComparison(item.id, in: book)
        precondition(result == .removed && log.all == ["receipt", "receipt"], name)
        precondition(!Comparisons(url).items.contains { $0.id == item.id }, name)
        precondition(draft.comparing == nil && draft.text == "Keep me" && draft.files == [file], name)
        precondition(other.comparing == nil && other.text == "Other", name)
        let saved = DraftShelf.records().first { $0.key == draft.key }
        precondition(saved?.text == "Keep me" && saved?.files == [file] && saved?.comparing == nil, name)
        other.clear()
        draft.clear()
    }

    // Offline or an older runner: nothing is certain, so the record and the lock stay.
    let uncertain: [(String, String?)] = [("offline", nil), ("absent", absent)]
    for (name, answer) in uncertain {
        let book = Comparisons(url), studio = Studio(), log = PostLog()
        let draft = studio.draft
        let item = interrupted(book, draft)
        studio.post = { submission, _ in
            log.add(submission.format)
            guard let answer else { throw Submission.Issue(detail: "offline") }
            return reply(answer)
        }
        let kept = await studio.removeComparison(item.id, in: book)
        precondition(kept == .unsettled && Comparisons(url).items.contains { $0.id == item.id }, name)
        precondition(draft.comparing == item.id && draft.text == "Keep me", name)
        // Opening the comparison looks it up without refusing. "Not there yet" is no proof afterwards either.
        await studio.recheck(item, in: book)
        let again = await studio.removeComparison(item.id, in: book)
        precondition(again == .unsettled && Comparisons(url).items.contains { $0.id == item.id }, name)
        precondition(draft.comparing == item.id && Set(log.all) == ["receipt"], name)
        // Deleting without the check removes only the record.
        let before = log.all.count
        let forced = await studio.removeComparison(item.id, in: book, force: true)
        precondition(forced == .removed && log.all.count == before, name)
        precondition(!Comparisons(url).items.contains { $0.id == item.id }, name)
        precondition(draft.comparing == item.id && draft.text == "Keep me" && draft.files == [file], name)
        draft.clear()
    }

    // The runner refused the requests, but both replies were lost in transit.
    // A retry must use the original keys and must never resubmit the draft.
    do {
        let path = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".json")
        defer { try? manager.removeItem(at: path) }
        let book = Comparisons(path), studio = Studio(), runner = LateRunner()
        let draft = studio.draft
        let item = AnswerSet(request: "Keep after lost cancellation replies", date: Date(), entries: choices.map {
            .init(id: AnswerSet.key(), solo: $0)
        })
        let keys = item.entries.map(\.id)
        precondition(book.save(item))
        draft.text = item.request
        draft.files = [file]
        precondition(draft.beginComparison(item.id, requestIDs: keys))
        let lost = PostLog()
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true)
            lost.add(submission.requestID!)
            let receipt = runner.post(submission)
            precondition(receipt.state == "cancelled" && receipt.id == nil)
            throw Submission.Issue(detail: "lost cancellation reply")
        }
        let kept = await studio.removeComparison(item.id, in: book)
        precondition(kept == .unsettled && lost.all == keys)
        precondition(runner.refused == Set(keys) && runner.started.isEmpty)
        let reopened = Comparisons(path)
        let pending = reopened.items.first { $0.id == item.id }!
        precondition(pending.unsettled && pending.entries.map(\.id) == keys)
        precondition(draft.comparing == item.id && draft.comparisonRequestIDs == keys)
        precondition(draft.text == item.request && draft.files == [file])
        let locked = DraftShelf.records().first { $0.key == draft.key }!
        precondition(locked.comparing == item.id && locked.comparisonRequestIDs == keys)
        precondition(locked.text == item.request && locked.files == [file])
        let retry = PostLog()
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true)
            retry.add(submission.requestID!)
            return runner.post(submission)
        }
        let removed = await studio.removeComparison(item.id, in: reopened)
        precondition(removed == .removed && retry.all == keys)
        precondition(Comparisons(path).items.isEmpty)
        precondition(draft.comparing == nil && draft.comparisonRequestIDs == nil)
        precondition(draft.text == item.request && draft.files == [file])
        let saved = DraftShelf.records().first { $0.key == draft.key }!
        precondition(saved.comparing == nil && saved.comparisonRequestIDs == nil)
        precondition(saved.text == item.request && saved.files == [file])
        for key in keys {
            let late = runner.post(Submission(text: saved.text, profile: saved.profile, format: "solo",
                autoResume: saved.resume, files: try! Submission.read(saved.files, stamps: saved.stamps),
                preview: false, requestID: key))
            precondition(late.id == nil && late.state == "cancelled")
        }
        precondition(runner.started.isEmpty)
        precondition(try! Data(contentsOf: file) == Data("original".utf8))
        draft.clear()
    }

    // A record that may still be needed outlives the limit. A settled one does not.
    do {
        let book = Comparisons(url), studio = Studio()
        let draft = studio.draft
        let item = interrupted(book, draft)
        func finished() -> AnswerSet {
            AnswerSet(request: "Done", date: Date(), entries: choices.map { .init(id: AnswerSet.key(), solo: $0, run: "job") })
        }
        for _ in 0..<Comparisons.limit { book.save(finished()) }
        precondition(book.items.contains { $0.id == item.id }, "An unsettled record was dropped")
        for entry in item.entries { book.update(item.id, entry.id, run: nil, issue: nil, unsent: true) }
        precondition(book.items.contains { $0.id == item.id })
        book.save(finished())
        precondition(!book.items.contains { $0.id == item.id } && book.items.count == Comparisons.limit)
        draft.clear()
    }

    // A legacy absent receipt must not lose its request key during automatic pruning.
    do {
        let legacy = AnswerSet(request: "Legacy", date: Date(), entries: choices.map {
            .init(id: AnswerSet.key(), solo: $0, unsent: true)
        })
        try! JSONEncoder().encode([legacy]).write(to: url, options: .atomic)
        let book = Comparisons(url)
        func completed() -> AnswerSet {
            AnswerSet(request: "Done", date: Date(), entries: choices.map {
                .init(id: AnswerSet.key(), solo: $0, run: "job")
            })
        }
        for _ in 0..<Comparisons.limit { precondition(book.save(completed())) }
        let reopened = Comparisons(url)
        precondition(reopened.items.first { $0.id == legacy.id }?.entries.map(\.id) == legacy.entries.map(\.id))
        let studio = Studio(), runner = LateRunner()
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true)
            return runner.post(submission)
        }
        let settled = await studio.recheck(legacy, in: reopened, final: true)
        precondition(settled && runner.refused == Set(legacy.entries.map(\.id)))
        let confirmed = Comparisons(url)
        precondition(confirmed.items.first { $0.id == legacy.id }?.unsettled == false)
        precondition(confirmed.save(completed()))
        precondition(!Comparisons(url).items.contains { $0.id == legacy.id })
        precondition(runner.started.isEmpty)
    }

    // After a restart the original requests may still be on their way. 16.3.0 also saved `unsent` after a plain
    // lookup, so its records must be refused again instead of being trusted.
    for (name, legacy) in [("restarted", false), ("16.3.0", true)] {
        let id = UUID(), keys = ["K1", "K2"], runner = LateRunner()
        let tail = legacy ? #","issue":"보내지 않았습니다.","unsent":true}"# : "}"
        let entries: [String] = zip(keys, choices).map { key, solo in
            let head = #"{"id":"\#(key)","solo":{"provider":"\#(solo.provider)","model":"m","effort":"medium"}"#
            return head + tail
        }
        let list = entries.joined(separator: ",")
        let json = #"[{"id":"\#(id.uuidString)","request":"보존할 초안","date":0,"entries":[\#(list)]}]"#
        try! Data(json.utf8).write(to: url)
        let closed = Studio.Draft(key: "late-" + name)
        closed.text = "보존할 초안"
        closed.files = [file]
        closed.comparing = id
        let stored = closed.save()
        precondition(stored, name)
        closed.retire()

        // Everything below knows only what was on disk.
        let book = Comparisons(url), studio = Studio()
        let record = DraftShelf.records().first { $0.key == closed.key }!
        let draft = Studio.Draft(key: closed.key, record: record)
        studio.drafts[draft.key] = draft
        precondition(!book.damaged && book.items.first?.entries.map(\.id) == keys && draft.comparing == id, name)
        studio.post = { _, _ in throw Submission.Issue(detail: "offline") }
        let kept = await studio.removeComparison(id, in: book)
        precondition(kept == .unsettled && Comparisons(url).items.contains { $0.id == id }, name)
        precondition(draft.comparing == id && draft.text == "보존할 초안", name)

        studio.post = { submission, _ in runner.post(submission) }
        let result = await studio.removeComparison(id, in: book)
        precondition(result == .removed && !Comparisons(url).items.contains { $0.id == id }, name)
        precondition(runner.refused == Set(keys), name)
        for key in keys {
            let late = runner.post(Submission(text: "보존할 초안", profile: "balanced", format: "solo", autoResume: false,
                                              files: [], preview: false, requestID: key))
            precondition(late.id == nil && late.state == "cancelled", name)
        }
        precondition(runner.started.isEmpty, "A late request was started after the record was deleted")
        let saved = DraftShelf.records().first { $0.key == draft.key }
        precondition(draft.text == "보존할 초안" && draft.files == [file] && draft.comparing == nil, name)
        precondition(saved?.text == "보존할 초안" && saved?.files == [file] && saved?.comparing == nil, name)
        draft.clear()
    }

    // Keep the same store and draft alive. The continue action must check the file
    // even when the editor has not refreshed its cached comparison yet.
    for damaged in [false, true] {
        let folder = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try! manager.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? manager.removeItem(at: folder) }
        let path = folder.appendingPathComponent("Comparisons.json")
        let book = Comparisons(path), studio = Studio()
        let draft = studio.draft
        let item = AnswerSet(request: "보존할 초안", date: Date(), entries: choices.map {
            .init(id: AnswerSet.key(), solo: $0)
        })
        let keys = item.entries.map(\.id)
        precondition(book.save(item))
        draft.text = item.request
        draft.files = [file]
        precondition(draft.beginComparison(item.id, requestIDs: keys))
        let valid = try! Data(contentsOf: path)
        let broken = Data("{".utf8)
        func loseFile() {
            if damaged { try! broken.write(to: path, options: .atomic) }
            else { try! manager.removeItem(at: path) }
        }
        loseFile()
        precondition(book.items.contains { $0.id == item.id } && !book.damaged)
        let offline = PostLog()
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true)
            offline.add(submission.requestID!)
            throw Submission.Issue(detail: "offline")
        }
        let released = await studio.continueComparison(item.id, draft: draft, in: book)
        precondition(!released && offline.all == keys && !draft.checkingComparison)
        precondition(book.items.isEmpty && book.damaged == damaged)
        precondition(draft.comparing == item.id && draft.comparisonRequestIDs == keys)
        precondition(!draft.problem.isEmpty && draft.text == item.request && draft.files == [file])
        let locked = DraftShelf.records().first { $0.key == draft.key }!
        precondition(locked.comparing == item.id && locked.comparisonRequestIDs == keys)
        precondition(locked.text == item.request && locked.files == [file])
        if damaged { precondition(try! Data(contentsOf: path) == broken) }
        else { precondition(!manager.fileExists(atPath: path.path)) }

        // The editor's refresh must also notice a repaired file and a second loss.
        try! valid.write(to: path, options: .atomic)
        book.reload()
        precondition(!book.damaged && book.items.first?.id == item.id)
        precondition(book.items.first?.entries.map(\.id) == keys)
        loseFile()
        book.reload()
        precondition(book.items.isEmpty && book.damaged == damaged)
        precondition(draft.comparing == item.id && draft.comparisonRequestIDs == keys)

        let runner = LateRunner(), checked = PostLog()
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true)
            checked.add(submission.requestID!)
            return runner.post(submission)
        }
        let recovered = await studio.continueComparison(item.id, draft: draft, in: book)
        precondition(recovered && checked.all == keys && runner.refused == Set(keys))
        precondition(draft.comparing == nil && draft.comparisonRequestIDs == nil)
        precondition(draft.problem.isEmpty && !draft.checkingComparison)
        let saved = DraftShelf.records().first { $0.key == draft.key }!
        precondition(saved.comparing == nil && saved.comparisonRequestIDs == nil)
        precondition(saved.text == item.request && saved.files == [file])
        for key in keys {
            let late = runner.post(Submission(text: saved.text, profile: saved.profile, format: "solo",
                autoResume: saved.resume, files: try! Submission.read(saved.files, stamps: saved.stamps),
                preview: false, requestID: key))
            precondition(late.id == nil && late.state == "cancelled")
        }
        precondition(runner.started.isEmpty)
        if damaged { precondition(try! Data(contentsOf: path) == broken) }
        else { precondition(!manager.fileExists(atPath: path.path)) }
        precondition(try! Data(contentsOf: file) == Data("original".utf8))
        draft.clear()
    }

    // Lose the actual comparison file after two submissions, then restart using only the draft.
    for damaged in [false, true] {
        let folder = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try! manager.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? manager.removeItem(at: folder) }
        let path = folder.appendingPathComponent("Comparisons.json")
        let book = Comparisons(path), sender = Studio(), sent = PostLog()
        let original = sender.draft
        original.text = "보존할 초안"
        original.files = [file]
        let draftKey = original.key
        sender.post = { submission, _ in
            if submission.format == "solo" {
                let key = submission.requestID!
                DispatchQueue.main.sync { MainActor.assumeIsolated {
                    let saved = DraftShelf.records().first { $0.key == draftKey }!
                    let entries = Comparisons(path).items.first { $0.id == saved.comparing }!.entries
                    precondition(saved.comparisonRequestIDs == entries.map(\.id))
                    precondition(entries.count == 2 && entries[sent.all.count].id == key)
                } }
                sent.add(key)
            } else {
                precondition(submission.format == "receipt" && submission.cancel == true)
            }
            throw Submission.Issue(detail: "offline")
        }
        let id = await sender.compare(choices, in: book)!
        let keys = sent.all
        precondition(keys.count == 2 && Set(keys).count == 2)
        precondition(original.comparing == id && original.comparisonRequestIDs == keys)
        original.retire()
        let broken = Data("{".utf8)
        if damaged { try! broken.write(to: path, options: .atomic) }
        else { try! manager.removeItem(at: path) }
        let reopened = Comparisons(path), studio = Studio()
        precondition(reopened.damaged == damaged && reopened.items.isEmpty)
        let record = DraftShelf.records().first { $0.key == draftKey }!
        let draft = Studio.Draft(key: draftKey, record: record)
        studio.drafts[draftKey] = draft
        precondition(record.comparisonRequestIDs == keys && draft.comparisonRequestIDs == keys)
        precondition(draft.comparing == id && draft.text == "보존할 초안" && draft.files == [file])
        let failed = PostLog()
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true)
            let key = submission.requestID!
            failed.add(key)
            if key == keys[0] { throw Submission.Issue(detail: "offline") }
            return reply(cancelled)
        }
        let partial = await studio.continueComparison(id, draft: draft, in: reopened)
        precondition(!partial && failed.all == keys && !draft.checkingComparison)
        precondition(draft.comparing == id && draft.comparisonRequestIDs == keys && !draft.problem.isEmpty)
        let kept = DraftShelf.records().first { $0.key == draftKey }!
        precondition(kept.comparing == id && kept.comparisonRequestIDs == keys)
        let oldWorker = PostLog()
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true)
            oldWorker.add(submission.requestID!)
            return reply(absent)
        }
        let unknown = await studio.continueComparison(id, draft: draft, in: reopened)
        precondition(!unknown && oldWorker.all == keys && draft.comparing == id)
        let runner = LateRunner(), checked = PostLog()
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true)
            checked.add(submission.requestID!)
            return runner.post(submission)
        }
        let complete = await studio.continueComparison(id, draft: draft, in: reopened)
        precondition(complete && checked.all == keys && runner.refused == Set(keys))
        precondition(draft.comparing == nil && draft.comparisonRequestIDs == nil && !draft.checkingComparison)
        precondition(draft.problem.isEmpty && draft.text == "보존할 초안" && draft.files == [file])
        let unlocked = DraftShelf.records().first { $0.key == draftKey }!
        precondition(unlocked.comparing == nil && unlocked.comparisonRequestIDs == nil)
        precondition(unlocked.text == "보존할 초안" && unlocked.files == [file])
        for (key, choice) in zip(keys, choices) {
            var options = WorkOptions()
            options.solo = choice
            let late = runner.post(Submission(text: unlocked.text, profile: unlocked.profile, format: "solo",
                autoResume: unlocked.resume, files: try! Submission.read(unlocked.files, stamps: unlocked.stamps),
                preview: false, requestID: key, options: options))
            precondition(late.id == nil && late.state == "cancelled")
        }
        precondition(runner.started.isEmpty)
        if damaged { precondition(try! Data(contentsOf: path) == broken) }
        else { precondition(!manager.fileExists(atPath: path.path)) }
        precondition(try! Data(contentsOf: file) == Data("original".utf8))
        draft.clear()
        draft.retire()
    }

    // If the draft cannot store the backup keys, no submission may leave the app.
    do {
        let studio = Studio(), book = Comparisons(url), log = PostLog()
        let draft = studio.draft
        draft.text = "보존할 초안"
        draft.files = [file]
        let path = DraftShelf.path(draft.key)
        let backup = path.appendingPathExtension(UUID().uuidString)
        try! manager.moveItem(at: path, to: backup)
        try! manager.createDirectory(at: path, withIntermediateDirectories: false)
        let marker = path.appendingPathComponent("occupied")
        try! Data("keep".utf8).write(to: marker)
        let before = book.items
        studio.post = { submission, _ in log.add(submission.format); return reply(cancelled) }
        let result = await studio.compare(choices, in: book)
        precondition(result == nil && log.all.isEmpty && book.items == before)
        precondition(draft.comparing == nil && draft.comparisonRequestIDs == nil && !draft.problem.isEmpty)
        precondition(draft.text == "보존할 초안" && draft.files == [file])
        precondition(try! Data(contentsOf: marker) == Data("keep".utf8))
        try! manager.removeItem(at: path)
        try! manager.moveItem(at: backup, to: path)
        draft.clear()
    }

    // A legacy draft with no backup keys must not manufacture receipt IDs.
    do {
        let studio = Studio(), draft = Studio.Draft(key: "legacy-missing-" + UUID().uuidString)
        let id = UUID(), log = PostLog()
        draft.text = "Legacy"
        draft.files = [file]
        draft.comparing = id
        precondition(draft.save())
        draft.retire()
        let saved = DraftShelf.records().first { $0.key == draft.key }!
        precondition(saved.comparisonRequestIDs == nil)
        let legacy = Studio.Draft(key: draft.key, record: saved)
        studio.post = { submission, _ in log.add(submission.format); return reply(cancelled) }
        let missing = Comparisons(manager.temporaryDirectory.appendingPathComponent(UUID().uuidString))
        let released = await studio.continueComparison(id, draft: legacy, in: missing)
        precondition(released && log.all.isEmpty && legacy.comparing == nil)
        precondition(legacy.text == "Legacy" && legacy.files == [file])
        legacy.clear()
    }

    // Keep the comparison window's original store alive while the file changes.
    // A receipt must not repair a damaged file by overwriting it with cached data.
    for (name, force, duringLookup, response) in [
        ("before-normal", false, false, cancelled),
        ("before-force", true, false, cancelled),
        ("during-cancelled", false, true, cancelled),
        ("during-absent", false, true, absent)
    ] {
        let path = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".json")
        defer { try? manager.removeItem(at: path) }
        let book = Comparisons(path), studio = Studio(), log = PostLog()
        let draft = studio.draft
        let item = AnswerSet(request: "보존할 초안", date: Date(), entries: choices.map {
            .init(id: AnswerSet.key(), solo: $0)
        })
        let keys = item.entries.map(\.id)
        precondition(book.save(item), name)
        draft.text = item.request
        draft.files = [file]
        precondition(draft.beginComparison(item.id, requestIDs: keys), name)
        let valid = try! Data(contentsOf: path)
        let broken = Data("{\"incomplete\":".utf8)
        let draftBytes = try! Data(contentsOf: DraftShelf.path(draft.key))
        book.reload()
        precondition(!book.damaged && book.items.first?.id == item.id, name)
        if !duringLookup { try! broken.write(to: path, options: .atomic) }
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true, name)
            let key = submission.requestID!
            log.add(key)
            if duringLookup && key == keys[0] {
                try broken.write(to: path, options: .atomic)
            }
            return reply(response)
        }
        let result = await studio.removeComparison(item.id, in: book, force: force)
        precondition(result == .unsaved, name)
        if duringLookup { precondition(log.all.first == keys[0], name) }
        else { precondition(log.all.isEmpty, name) }
        precondition(try! Data(contentsOf: path) == broken)
        precondition(draft.text == item.request && draft.files == [file], name)
        precondition(draft.comparing == item.id && draft.comparisonRequestIDs == keys, name)
        precondition(try! Data(contentsOf: DraftShelf.path(draft.key)) == draftBytes)
        let saved = DraftShelf.records().first { $0.key == draft.key }!
        precondition(saved.comparing == item.id && saved.comparisonRequestIDs == keys)
        precondition(saved.text == item.request && saved.files == [file], name)
        precondition(try! Data(contentsOf: file) == Data("original".utf8))

        // Restore the exact file and retry without replacing the store or the draft.
        try! valid.write(to: path, options: .atomic)
        let runner = LateRunner()
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true, name)
            return runner.post(submission)
        }
        let retried = await studio.removeComparison(item.id, in: book)
        precondition(retried == .removed && runner.refused == Set(keys))
        precondition(runner.started.isEmpty && book.items.isEmpty, name)
        precondition(!Comparisons(path).items.contains { $0.id == item.id }, name)
        precondition(draft.comparing == nil && draft.comparisonRequestIDs == nil, name)
        precondition(draft.text == item.request && draft.files == [file], name)
        let unlocked = DraftShelf.records().first { $0.key == draft.key }!
        precondition(unlocked.comparing == nil && unlocked.comparisonRequestIDs == nil, name)
        precondition(unlocked.text == item.request && unlocked.files == [file], name)
        draft.clear()
    }

    // A cached store must not recreate a lost history or overwrite damaged bytes.
    for damaged in [false, true] {
        let path = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".json")
        defer { try? manager.removeItem(at: path) }
        let book = Comparisons(path)
        let item = AnswerSet(request: "Keep me", date: Date(), entries: choices.map {
            .init(id: AnswerSet.key(), solo: $0)
        })
        precondition(book.save(item))
        let valid = try! Data(contentsOf: path)
        let broken = Data("{".utf8)
        if damaged { try! broken.write(to: path, options: .atomic) }
        else { try! manager.removeItem(at: path) }
        let next = AnswerSet(request: "Next", date: Date(), entries: item.entries)
        precondition(!book.save(next))
        precondition(!book.update(item.id, item.entries[0].id, run: "job", issue: nil))
        precondition(book.items == [item])
        if damaged { precondition(try! Data(contentsOf: path) == broken) }
        else { precondition(!manager.fileExists(atPath: path.path)) }
        try! valid.write(to: path, options: .atomic)
        precondition(book.save(next))
        precondition(Comparisons(path).items.map(\.id) == [next.id, item.id])
    }

    // A legacy unsent flag is not a refusal. Lost replies must leave a recoverable draft.
    do {
        let path = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".json")
        defer { try? manager.removeItem(at: path) }
        let studio = Studio(), book = Comparisons(path)
        let draft = studio.draft
        let item = AnswerSet(request: "보존할 초안", date: Date(), entries: choices.map {
            .init(id: AnswerSet.key(), solo: $0, unsent: true)
        })
        let keys = item.entries.map(\.id)
        precondition(item.unsettled && book.save(item))
        draft.text = item.request
        draft.files = [file]
        precondition(draft.beginComparison(item.id, requestIDs: keys))
        let original = try! Data(contentsOf: path)
        let offline = PostLog()
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true)
            offline.add(submission.requestID!)
            throw Submission.Issue(detail: "offline")
        }
        let result = await studio.removeComparison(item.id, in: book)
        precondition(result == .unsettled && offline.all == keys)
        precondition(try! Data(contentsOf: path) == original)
        precondition(Comparisons(path).items.first?.unsettled == true)
        precondition(draft.comparing == item.id && draft.comparisonRequestIDs == keys)
        precondition(draft.text == item.request && draft.files == [file])
        let locked = DraftShelf.records().first { $0.key == draft.key }!
        precondition(locked.comparing == item.id && locked.comparisonRequestIDs == keys)
        precondition(locked.text == item.request && locked.files == [file])
        let recovered = PostLog()
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true)
            recovered.add(submission.requestID!)
            return reply(cancelled)
        }
        let retry = await studio.removeComparison(item.id, in: book)
        precondition(retry == .removed && recovered.all == keys)
        precondition(book.items.isEmpty && Comparisons(path).items.isEmpty)
        precondition(draft.comparing == nil && draft.comparisonRequestIDs == nil)
        precondition(draft.text == item.request && draft.files == [file])
        let saved = DraftShelf.records().first { $0.key == draft.key }!
        precondition(saved.comparing == nil && saved.comparisonRequestIDs == nil)
        precondition(saved.text == item.request && saved.files == [file])
        precondition(try! Data(contentsOf: file) == Data("original".utf8))
        draft.clear()
    }

    // A confirmed refusal survives ordinary lookups and an offline deletion.
    do {
        let path = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".json")
        defer { try? manager.removeItem(at: path) }
        let book = Comparisons(path), studio = Studio(), log = PostLog()
        let draft = studio.draft
        let item = interrupted(book, draft)
        for entry in item.entries {
            precondition(book.update(item.id, entry.id, run: nil, issue: nil, unsent: true))
        }
        studio.post = { submission, _ in
            log.add(submission.format)
            throw Submission.Issue(detail: "offline")
        }
        let ordinary = await studio.recheck(item, in: book)
        let final = await studio.recheck(item, in: book, final: true)
        precondition(ordinary && final && log.all.isEmpty)
        precondition(book.update(item.id, item.entries[0].id, run: nil, issue: "late absent"))
        precondition(Comparisons(path).items.first?.entries.allSatisfy { $0.refusalConfirmed == true } == true)
        let removed = await studio.removeComparison(item.id, in: book)
        precondition(removed == .removed && log.all.isEmpty && book.items.isEmpty)
        precondition(draft.comparing == nil && draft.text == "Keep me" && draft.files == [file])
        draft.clear()
    }

    // A receipt arriving after file damage must not erase the recovery draft.
    do {
        let path = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".json")
        defer { try? manager.removeItem(at: path) }
        let book = Comparisons(path), studio = Studio(), log = PostLog()
        let draft = studio.draft
        draft.text = "보존할 초안"
        draft.files = [file]
        let broken = Data("{".utf8)
        studio.post = { submission, _ in
            precondition(submission.format == "solo" && submission.permission == .manual)
            log.add(submission.requestID!)
            try broken.write(to: path, options: .atomic)
            return reply(arrived)
        }
        let id = await studio.compare(choices, in: book)
        precondition(id != nil && draft.comparing == id && !studio.sending)
        let keys = draft.comparisonRequestIDs!
        precondition(keys.count == choices.count && log.all == [keys[0]])
        precondition(try! Data(contentsOf: path) == broken)
        let saved = DraftShelf.records().first { $0.key == draft.key }!
        precondition(saved.comparing == id && saved.comparisonRequestIDs == keys)
        precondition(saved.text == "보존할 초안" && saved.files == [file])
        precondition(draft.text == saved.text && draft.files == saved.files)
        let receipts = PostLog()
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true)
            let key = submission.requestID!
            receipts.add(key)
            return reply(key == keys[0] ? arrived : cancelled)
        }
        let released = await studio.continueComparison(id!, draft: draft, in: book)
        precondition(released && receipts.all == keys && draft.comparing == nil)
        precondition(draft.comparisonRequestIDs == nil && draft.text == saved.text && draft.files == [file])
        precondition(try! Data(contentsOf: path) == broken)
        draft.clear()
    }

    // A damaged file is neither changed nor reported as deleted.
    do {
        let studio = Studio(), log = PostLog()
        let draft = studio.draft
        let item = interrupted(Comparisons(url), draft)
        let original = try! Data(contentsOf: url)
        defer { try! original.write(to: url, options: .atomic) }
        try! Data("{".utf8).write(to: url)
        let damaged = Comparisons(url)
        studio.post = { submission, _ in log.add(submission.format); return reply(cancelled) }
        for force in [false, true] {
            let result = await studio.removeComparison(item.id, in: damaged, force: force)
            precondition(result == .unsaved)
        }
        precondition(try! Data(contentsOf: url) == Data("{".utf8))
        precondition(log.all.isEmpty && draft.comparing == item.id && draft.text == "Keep me")
        draft.clear()
    }

    // The requests were refused, but the deletion could not be saved.
    do {
        let folder = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try! manager.createDirectory(at: folder, withIntermediateDirectories: false)
        let book = Comparisons(folder.appendingPathComponent("Comparisons.json")), studio = Studio()
        let draft = studio.draft
        let item = interrupted(book, draft)
        studio.post = { _, _ in reply(cancelled) }
        try! manager.removeItem(at: folder)
        let result = await studio.removeComparison(item.id, in: book)
        precondition(result == .unsaved && book.items.contains { $0.id == item.id })
        precondition(draft.comparing == item.id && draft.text == "Keep me")
        draft.clear()
    }
    // An empty editor must not erase the only persisted comparison lock.
    do {
        let key = "comparison-empty-" + UUID().uuidString
        let id = UUID()
        let draft = Studio.Draft(key: key)
        draft.comparing = id
        precondition(draft.save())
        draft.retire()
        let record = DraftShelf.records().first { $0.key == key }
        precondition(record?.comparing == id)
        let reopened = Studio.Draft(key: key, record: record)
        precondition(reopened.comparing == id && reopened.text.isEmpty && reopened.files.isEmpty)
        precondition(!reopened.releaseComparison(UUID()) && reopened.comparing == id)
        precondition(reopened.releaseComparison(id))
        precondition(reopened.comparing == nil && !manager.fileExists(atPath: DraftShelf.path(key).path))
        reopened.retire()
    }

    // A failed unlock must preserve the draft and allow a later retry.
    do {
        let key = "comparison-save-" + UUID().uuidString
        let id = UUID()
        let draft = Studio.Draft(key: key)
        let path = DraftShelf.path(key)
        let backup = path.appendingPathExtension("backup")
        defer {
            draft.retire()
            try? manager.removeItem(at: path)
            try? manager.removeItem(at: backup)
        }
        draft.text = "보존할 초안"
        draft.files = [file]
        draft.comparing = id
        precondition(draft.save())
        let original = try! Data(contentsOf: path)
        try! manager.moveItem(at: path, to: backup)
        try! manager.createDirectory(at: path, withIntermediateDirectories: false)
        let marker = path.appendingPathComponent("occupied")
        try! Data("keep".utf8).write(to: marker)
        precondition(!draft.releaseComparison(id))
        precondition(draft.comparing == id && !draft.problem.isEmpty)
        precondition(draft.text == "보존할 초안" && draft.files == [file])
        precondition(try! Data(contentsOf: marker) == Data("keep".utf8))
        precondition(try! Data(contentsOf: backup) == original)
        try! manager.removeItem(at: path)
        try! manager.moveItem(at: backup, to: path)
        precondition(DraftShelf.records().first { $0.key == key }?.comparing == id)
        precondition(draft.releaseComparison(id))
        let saved = DraftShelf.records().first { $0.key == key }
        precondition(saved?.comparing == nil && saved?.text == "보존할 초안" && saved?.files == [file])
        precondition(try! Data(contentsOf: file) == Data("original".utf8))
    }
    // The comparison was deleted, but one draft could not persist its unlock.
    do {
        let studio = Studio(), book = Comparisons(url), runner = LateRunner()
        let draft = studio.draft
        let item = AnswerSet(request: "보존할 초안", date: Date(), entries: choices.map {
            .init(id: AnswerSet.key(), solo: $0)
        })
        let keys = item.entries.map(\.id)
        precondition(book.save(item))
        draft.text = item.request
        draft.files = [file]
        precondition(draft.beginComparison(item.id, requestIDs: keys))
        let other = Studio.Draft(key: "other-save-" + UUID().uuidString)
        other.text = "Other"
        precondition(other.beginComparison(item.id, requestIDs: keys))
        studio.drafts[other.key] = other
        let path = DraftShelf.path(draft.key)
        let backup = path.appendingPathExtension(UUID().uuidString)
        let bytes = try! Data(contentsOf: path)
        try! manager.moveItem(at: path, to: backup)
        try! manager.createDirectory(at: path, withIntermediateDirectories: false)
        let marker = path.appendingPathComponent("occupied")
        try! Data("keep".utf8).write(to: marker)
        studio.post = { submission, _ in
            precondition(submission.format == "receipt" && submission.cancel == true)
            return runner.post(submission)
        }
        let result = await studio.removeComparison(item.id, in: book)
        precondition(result == .draftUnsaved && !Comparisons(url).items.contains { $0.id == item.id })
        precondition(runner.refused == Set(keys) && runner.started.isEmpty)
        precondition(draft.comparing == item.id && draft.comparisonRequestIDs == keys && !draft.problem.isEmpty)
        precondition(draft.text == item.request && draft.files == [file])
        precondition(other.comparing == nil && other.comparisonRequestIDs == nil && other.text == "Other")
        precondition(try! Data(contentsOf: backup) == bytes)
        precondition(try! Data(contentsOf: marker) == Data("keep".utf8))
        try! manager.removeItem(at: path)
        try! manager.moveItem(at: backup, to: path)
        let locked = DraftShelf.records().first { $0.key == draft.key }!
        precondition(locked.comparing == item.id && locked.comparisonRequestIDs == keys)
        let retried = await studio.continueComparison(item.id, draft: draft, in: book)
        precondition(retried && draft.problem.isEmpty && draft.comparing == nil && draft.comparisonRequestIDs == nil)
        let saved = DraftShelf.records().first { $0.key == draft.key }!
        precondition(saved.comparing == nil && saved.comparisonRequestIDs == nil)
        precondition(saved.text == item.request && saved.files == [file] && runner.started.isEmpty)
        precondition(try! Data(contentsOf: file) == Data("original".utf8))
        other.clear()
        draft.clear()
    }
    print("PASS deleting a comparison settles late requests and keeps the draft")
}
