import Foundation

// Exercise the same payload boundary as libraryCall, including older runners.
func checkEnvironmentContract() throws {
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
    var patch = FilePatch("test", Data("처음\n같음\n끝\n".utf8), Data("시작\n같음\n완료\n".utf8))
    precondition(patch.sections.count == 2)
    patch.selected = [1]
    precondition(patch.output() == Data("처음\n같음\n완료\n".utf8))
    patch.selected = []
    precondition(patch.output() == patch.before)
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
    let upload = try Submission.read([attachment])[0]
    try Data("replaced".utf8).write(to: attachment, options: .atomic)
    precondition(savedFile.current(older) == nil)
    do {
        try upload.stream(FileHandle.nullDevice)
        preconditionFailure("Accepted a replaced attachment")
    } catch is Submission.Issue {}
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
    studio.drafts = [reopened.key: reopened]
    studio.post = { submission, _ in log.add(submission.format); return reply(absent) }
    await studio.drain()
    precondition(Set(log.all) == ["receipt"] && reopened.pending == nil && reopened.text == "send this")
    reopened.clear()
    print("PASS stopped uploads are never sent again, also after a restart")
}
