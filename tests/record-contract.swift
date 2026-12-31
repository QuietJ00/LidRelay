import Foundation

/// Conversation export, saved requests and draft records. Synthetic data only.
@MainActor func checkRecordContract() throws {
    let turn = Turn(steering: ["더 짧게"], id: "a", request: "# not a heading\n```js\n1\n```", answer: "**답**",
                    attachments: ["자료`1`.pdf"], files: [PublishedFile(name: "결과.pptx", bytes: 1, sha: "")])
    let text = Transcript.markdown(title: "제목\n둘째 줄", turns: [turn])
    precondition(text.hasPrefix("# 제목 둘째 줄\n"), text)
    precondition(text.contains("````text\n# not a heading\n```js\n1\n```\n````"), "Request broke out of its block")
    precondition(text.contains("**답**") && text.contains("더 짧게") && text.contains("`결과.pptx`") && text.contains("``` 자료`1`.pdf ```"))
    precondition(Transcript.fileName("../a:b\n") == "a b.md" && Transcript.fileName(" . ") == "LidRelay.md", Transcript.fileName("../a:b\n"))

    let long = Turn(id:"full", request:"", answer:String(repeating:"한",count:52_003), attachments:["a``b.pdf"], files:[])
    let transcript = Transcript.markdown(title:"report", turns:[long])
    precondition(!transcript.contains("앞부분만") && transcript.contains("``` a``b.pdf ```"))
    precondition(Transcript.fileName(String(repeating:"👨‍👩‍👧‍👦",count:60)).utf8.count <= 255)
    let fm = FileManager.default
    let base = fm.temporaryDirectory.appendingPathComponent("lidrelay-templates-" + UUID().uuidString)
    try fm.createDirectory(at: base, withIntermediateDirectories: true)
    defer { try? fm.removeItem(at: base) }
    let url = base.appendingPathComponent("Templates.json")
    let saved = RequestTemplates(url)
    precondition(saved.add("  ") != nil && saved.add("보고서를 요약해 주세요.\n표 포함") == nil && saved.add("보고서를 요약해 주세요.\n표 포함") != nil)
    let again = RequestTemplates(url)
    precondition(again.items == saved.items && again.items[0].name == "보고서를 요약해 주세요.")
    let mode = try fm.attributesOfItem(atPath: url.path)[.posixPermissions] as? Int
    precondition(mode == 0o600)
    precondition(TemplateMenu.inserted("b", into: " ") == "b" && TemplateMenu.inserted("b", into: "a") == "a\n\nb")
    precondition(again.remove(again.items[0].id) == nil && RequestTemplates(url).items.isEmpty)
    try Data("{".utf8).write(to: url)
    let broken = RequestTemplates(url)
    precondition(broken.damaged && broken.add("x") != nil)
    let untouched = try Data(contentsOf: url)
    precondition(untouched == Data("{".utf8), "Overwrote an unreadable template file")

    // A draft stamp from an earlier version still matches its file.
    let file = base.appendingPathComponent("a.txt")
    try Data("1".utf8).write(to: file)
    let stamp = DraftShelf.stamp(file)
    precondition(!stamp.isEmpty && DraftShelf.current("16777234:" + stamp) == stamp && DraftShelf.current(stamp) == stamp)
    let damaged = DraftShelf.path("damaged-fixture")
    try Data("{".utf8).write(to: damaged)
    precondition(!DraftShelf.records().contains { $0.key == "damaged-fixture" } && !fm.fileExists(atPath: damaged.path))
    let kept = try fm.contentsOfDirectory(atPath: DraftShelf.root.path).filter { $0.hasPrefix(damaged.lastPathComponent + ".damaged-") }
    precondition(kept.count == 1, "Lost a damaged draft")
    for name in kept { try fm.removeItem(at: DraftShelf.root.appendingPathComponent(name)) }

    // A whole project is kept only when every entry of the ZIP is intact.
    let source = base.appendingPathComponent("자료")
    try fm.createDirectory(at: source, withIntermediateDirectories: true)
    try Data(repeating: 65, count: 5000).write(to: source.appendingPathComponent("a.txt"))
    let archive = base.appendingPathComponent("source.zip")
    let zip = Process()
    zip.executableURL = URL(fileURLWithPath: "/usr/bin/zip")
    zip.arguments = ["-q0r", archive.path, "자료"]
    zip.currentDirectoryURL = base
    try zip.run()
    zip.waitUntilExit()
    let whole = try Data(contentsOf: archive), run = "dev-20000101-000000-abcdef"
    func receive(_ data: Data, _ answer: (Data?, String?)) throws -> URL {
        try ResultTransfer.project(runID: run, destination: base) { request, write in
            precondition(String(decoding: request, as: UTF8.self).contains("project"))
            try! write(data)
            return answer
        }
    }
    let first = try receive(whole, (Data(), nil)), second = try receive(whole, (Data(), nil))
    let received = try Data(contentsOf: first)
    precondition(received == whole && first != second && first.lastPathComponent == "Project-20000101-000000-abcdef.zip")
    var altered = whole
    altered[altered.startIndex + 2000] ^= 1
    for (data, answer) in [(altered, (Data(), nil)), (whole.dropLast(30), (Data(), nil)), (whole, (nil, "offline"))] as [(Data, (Data?, String?))] {
        do { _ = try receive(Data(data), answer); preconditionFailure("Accepted a broken archive") } catch {}
    }
    let left = try fm.contentsOfDirectory(atPath: first.deletingLastPathComponent().path)
    precondition(left.count == 2, "Left a partial download: \(left)")
    let suite = "record-tests." + UUID().uuidString
    let defaults = UserDefaults(suiteName: suite)!
    defer { defaults.removePersistentDomain(forName: suite) }
    precondition(!AppUpdater.failedInstall(defaults, build: 1))
    defaults.set(8, forKey: AppUpdater.pendingKey)
    precondition(AppUpdater.failedInstall(defaults, build: 7) && !AppUpdater.failedInstall(defaults, build: 7))
    defaults.set(8, forKey: AppUpdater.pendingKey)
    precondition(!AppUpdater.failedInstall(defaults, build: 8))
    print("PASS conversation export, saved requests and draft records")
}
