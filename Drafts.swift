import Foundation
import SwiftUI

enum DraftShelf {
    static let root: URL = {
        #if ENVIRONMENT_CONTRACT
            let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        #elseif RENDER_TESTS
            let url = URL(
                fileURLWithPath: ProcessInfo.processInfo.environment["LIDRELAY_TEST_ROOT"] ?? NSTemporaryDirectory()
                    + UUID().uuidString)
        #else
            let url = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
                .appendingPathComponent(Endpoint.storage + "/Drafts")
        #endif
        try? FileManager.default.createDirectory(
            at: url, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        return url
    }()
    static func path(_ key: String) -> URL {
        root.appendingPathComponent(
            Data(key.utf8).base64EncodedString().replacingOccurrences(of: "/", with: "_") + ".json")
    }
    static func stamp(_ url: URL) -> String {
        var value = stat()
        guard url.isFileURL, lstat(url.path, &value) == 0, (value.st_mode & S_IFMT) == S_IFREG else { return "" }
        return stamp(value)
    }
    static func stamp(_ value: stat) -> String {
        // The device number changes when a volume is mounted again, so it says nothing about the file.
        return
            "\(value.st_ino):\(value.st_size):\(value.st_mtimespec.tv_sec):\(value.st_mtimespec.tv_nsec)"
    }
    /// Stamps saved by earlier versions start with the device number.
    static func current(_ stamp: String) -> String {
        let parts = stamp.split(separator: ":", omittingEmptySubsequences: false)
        return parts.count == 5 ? parts.dropFirst().joined(separator: ":") : stamp
    }
    struct Record: Codable {
        var key: String, text: String, files: [URL], stamps: [String], profile: String, resume: Bool, cursor: Int
        var options: WorkOptions?, forkID: String?
        var solo: SoloChoice?
        var permission: PermissionMode? = nil
        var reference: RevisionRef?
        var pending: String?, parent: String?, folder: String?, waitFor: String?
        var stopped: Bool? = nil
        var comparing: UUID? = nil
        /// Exact receipt keys in submission order. Older drafts have no copy.
        var comparisonRequestIDs: [String]? = nil
    }
    static func insert(_ record: Record) throws {
        let stage = root.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: stage) }
        try JSONEncoder().encode(record).write(to: stage, options: .withoutOverwriting)
        try FileManager.default.linkItem(at: stage, to: path(record.key))
    }
    static func records() -> [Record] {
        let paths = (try? FileManager.default.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)) ?? []
        return paths.filter { $0.pathExtension == "json" }.compactMap { url in
            guard let data = try? Data(contentsOf: url) else { return nil }
            guard let r = try? JSONDecoder().decode(Record.self, from: data) else {
                // Set it aside. A new draft with the same key must not overwrite what can still be recovered.
                try? FileManager.default.moveItem(
                    at: url, to: url.appendingPathExtension("damaged-" + UUID().uuidString.prefix(8)))
                return nil
            }
            return path(r.key).lastPathComponent == url.lastPathComponent ? r : nil
        }
    }
}

extension Studio {
    final class Draft: ObservableObject {
        var key: String
        let pasted = PasteFiles()
        @Published var text = "" { didSet { schedule() } }
        @Published var files: [URL] = [] {
            didSet {
                let keep = Dictionary(zip(oldValue, stamps), uniquingKeysWith: { a, _ in a })
                stamps = files.map { keep[$0] ?? DraftShelf.stamp($0) }
                invalid.formIntersection(files)
                pasted.restore(files)
                if save() { pasted.prune(files) }
            }
        }
        @Published var solo: SoloChoice? { didSet { schedule() } }
        @Published var options: WorkOptions? { didSet { schedule() } }
        @Published var forkID: String? { didSet { schedule() } }
        @Published var permission: PermissionMode = .manual { didSet { schedule() } }
        @Published var profile: String { didSet { schedule() } }
        @Published var resume = false { didSet { schedule() } }
        @Published var reference: RevisionRef? { didSet { schedule() } }
        @Published var pending: String?
        /// The person stopped this request. It may only be checked for a receipt, never sent again.
        @Published private(set) var stopped = false
        @Published var problem = ""
        @Published var invalid = Set<URL>()
        func checkFiles() {
            invalid = Set(
                files.enumerated().compactMap { i, url in
                    !stamps.indices.contains(i) || stamps[i].isEmpty || DraftShelf.stamp(url) != stamps[i] ? url : nil
                })
        }
        var cursor = 0 { didSet { if cursor != oldValue { schedule() } } }
        var stamps: [String] = [], parent: String?, folder: String?, waitFor: String?
        var hasContent: Bool {
            ConversationState.hasDraft(text, hasFiles: !files.isEmpty, hasReference: reference != nil, hasFork: forkID != nil)
        }
        /// Set while a comparison is being sent. After an interruption some AIs may already have the request.
        @Published var comparing: UUID? {
            didSet {
                if comparing != oldValue { comparisonRequestIDs = nil }
            }
        }
        private(set) var comparisonRequestIDs: [String]?
        @Published private(set) var checkingComparison = false
        var onFirstSave: (() -> Void)?
        private var work: DispatchWorkItem?
        init(key: String = "", profile: String = "balanced", record: DraftShelf.Record? = nil) {
            self.key = key
            self.profile = record?.profile ?? profile
            if let r = record {
                restoring = true
                defer { restoring = false }
                solo = r.solo
                options = r.options
                forkID = r.forkID
                text = r.text
                files = r.files
                stamps = r.stamps.map(DraftShelf.current)
                resume = r.resume
                cursor = r.cursor
                permission = r.permission ?? .manual
                reference = r.reference
                pending = r.pending
                parent = r.parent
                folder = r.folder
                waitFor = r.waitFor
                stopped = r.stopped == true && r.pending != nil
                comparing = r.comparing
                comparisonRequestIDs = r.comparing == nil ? nil : r.comparisonRequestIDs
                pasted.restore(files)
            }
        }
        var record: DraftShelf.Record {
            DraftShelf.Record(
                key: key, text: text, files: files, stamps: stamps, profile: profile, resume: resume,
                cursor: cursor, options: options, forkID: forkID, solo: solo, permission: permission, reference: reference, pending: pending, parent: parent, folder: folder,
                waitFor: waitFor, stopped: stopped ? true : nil, comparing: comparing,
                comparisonRequestIDs: comparing == nil ? nil : comparisonRequestIDs)
        }
        /// A half-loaded draft must not replace its own file. It would lose the marks of a request being sent.
        private var restoring = false
        private var retired = false
        func retire() {
            retired = true
            work?.cancel()
        }
        func schedule() {
            guard !retired else { return }
            work?.cancel()
            let item = DispatchWorkItem { [weak self] in self?.save() }
            work = item
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.25, execute: item)
        }
        @discardableResult func save() -> Bool {
            guard !retired, !restoring else { return false }
            work?.cancel()
            let url = DraftShelf.path(key)
            do {
                if !hasContent && pending == nil && comparing == nil {
                    if FileManager.default.fileExists(atPath: url.path) {
                        try FileManager.default.removeItem(at: url)
                    }
                } else {
                    let fresh = !FileManager.default.fileExists(atPath: url.path)
                    try JSONEncoder().encode(record).write(to: url, options: .atomic)
                    if fresh { onFirstSave?() }
                }
                return true
            } catch {
                problem = "초안을 저장할 수 없습니다."
                return false
            }
        }
        func validate() throws {
            for (i, url) in files.enumerated() {
                guard stamps.indices.contains(i), !stamps[i].isEmpty, DraftShelf.stamp(url) == stamps[i] else {
                    throw Submission.Issue(detail: url.lastPathComponent + tr(" 파일이 바뀌었거나 없습니다. 제거 후 다시 첨부하세요."))
                }
            }
        }
        func stopSending() {
            guard let pending else { return }
            stopped = true
            save()
            UploadControl.shared.cancel(pending)
        }
        /// Persist the comparison and its receipt keys together before the first upload.
        func beginComparison(_ id: UUID, requestIDs: [String]) -> Bool {
            guard comparing == nil, requestIDs.count > 1,
                  Set(requestIDs).count == requestIDs.count,
                  !requestIDs.contains(where: { $0.isEmpty }) else { return false }
            comparing = id
            comparisonRequestIDs = requestIDs
            guard save() else {
                comparing = nil
                return false
            }
            return true
        }
        func beginComparisonCheck(_ id: UUID) -> Bool {
            guard comparing == id, !checkingComparison else { return false }
            checkingComparison = true
            return true
        }
        func endComparisonCheck() { checkingComparison = false }
        /// Keep both the lock and its receipt keys if the unlocked draft cannot be persisted.
        @discardableResult func releaseComparison(_ id: UUID) -> Bool {
            guard comparing == id else { return false }
            let keys = comparisonRequestIDs
            comparing = nil
            guard save() else {
                comparing = id
                comparisonRequestIDs = keys
                return false
            }
            if problem == "초안을 저장할 수 없습니다." { problem = "" }
            return true
        }
        func cancelPending() {
            pending = nil
            stopped = false
            waitFor = nil
            parent = nil
            folder = nil
            problem = ""
            save()
        }
        func clear() {
            comparing = nil
            cancelPending()
            options = nil
            forkID = nil
            permission = .manual
            reference = nil
            text = ""
            cursor = 0
            files = []
            save()
        }
    }
}

extension Studio {
    private func receipt(_ key: String, cancel: Bool = false) async throws -> Submission.Receipt {
        let post = post
        return try await Task.detached {
            try post(
                Submission(
                    text: "", profile: "balanced", format: "receipt", autoResume: false, files: [],
                    preview: false, requestID: key, cancel: cancel ? true : nil), { _ in })
        }.value
    }
    /// Check every original key even when a previous lookup failed. Never submit the draft here.
    func settleComparisonRequests(_ keys: [String]) async -> Bool {
        guard keys.count > 1, Set(keys).count == keys.count,
              !keys.contains(where: { $0.isEmpty }) else { return false }
        var settled = true
        for key in keys {
            do {
                let result = try await receipt(key, cancel: true)
                if result.id?.isEmpty != false && result.state != "cancelled" { settled = false }
            } catch {
                settled = false
            }
        }
        return settled
    }
    /// The request may have arrived just before the stop. The worker refuses it from now on,
    /// or names the job it became. It is never sent again.
    private func settleStop(_ item: Draft, _ key: String) async -> String? {
        do {
            for last in [false, true] {
                let result = try await receipt(key, cancel: true)
                guard item.pending == key else { return nil }
                if let id = result.id {
                    item.clear()
                    return id
                }
                if result.state == "cancelled" {
                    item.cancelPending()
                    item.checkFiles()
                    item.problem = tr("전송을 중지했습니다. 입력한 내용과 첨부는 그대로 있습니다.")
                    return nil
                }
                guard result.state == "absent" else {
                    item.problem = result.message
                    return nil
                }
                if !last {
                    // An older worker cannot refuse a request. The last bytes may still be on their way.
                    try? await Task.sleep(for: .seconds(1))
                    guard item.pending == key else { return nil }
                }
            }
            item.cancelPending()
            item.checkFiles()
            item.problem = tr("전송을 중지했습니다. 다시 보내기 전에 작업 목록을 확인하세요.")
        } catch {
            guard item.pending == key else { return nil }
            item.problem = error.localizedDescription
        }
        return nil
    }
    func drain() async {
        guard !sending else { return }
        for item in Array(drafts.values) where item.pending != nil {
            guard !sending else { return }
            sending = true
            let result = await deliver(item, probe: true)
            sending = false
            if let result {
                await refresh(show: result.isEmpty || item.key != draftKey ? nil : result, quiet: true)
                break
            }
        }
    }
    func deliver(_ item: Draft, probe: Bool, progress: @escaping @Sendable (Int) -> Void = { _ in }) async -> String?
    {
        guard let key = item.pending else { return nil }
        item.problem = ""
        if item.stopped { return await settleStop(item, key) }
        if let mode = item.waitFor, mode != "files", let parent = item.parent {
            do {
                var fields = [
                    "action": "enqueue", "thread": item.key, "request": key, "parent": parent, "text": item.text,
                    "mode": mode, "profile": item.profile, "resume": item.resume ? "1" : "0",
                ]
                if let solo = item.solo {
                    fields["action"] = "enqueueSolo"
                    fields["solo"] = String(decoding:try JSONEncoder().encode(solo), as:UTF8.self)
                }
                let reply = try await libraryCall(fields)
                guard item.pending == key else { return nil }
                guard reply.ok == true else {
                    item.problem = tr("요청 접수를 확인하지 못했습니다.")
                    return nil
                }
                item.clear()
                return ""
            } catch {
                item.problem = error.localizedDescription
                return nil
            }
        }
        if item.waitFor == "files" {
            guard let job = latest.first(where: { $0.thread == item.key }) else {
                item.problem = tr("이전 작업과 프로젝트를 확인하세요.")
                return nil
            }
            if job.stopped {
                item.problem = tr("이전 작업이 중단됐습니다. 작업을 재개하거나 전송 대기를 취소하세요.")
                return nil
            }
            guard job.finished else { return nil }
            do {
                let check = try await libraryCall([
                    "action": "sync", "thread": item.key, "revision": revisionForQueue,
                    "stamp": stampForQueue(item.key),
                ])
                guard item.pending == key, check.queue?.isEmpty == true else { return nil }
            } catch {
                item.problem = tr(error.localizedDescription)
                return nil
            }
            guard job.folder == (item.folder ?? ""),
                !["failed", "interrupted", "needs_user", "awaiting_action", "agent_denied"].contains(job.status)
            else {
                item.problem = "이전 작업과 프로젝트를 확인하세요."
                return nil
            }
            item.parent = job.id
            item.waitFor = nil
            guard item.save() else { return nil }
        }
        do {
            if probe {
                let result = try await receipt(key)
                guard item.pending == key else { return nil }
                if let id = result.id {
                    item.clear()
                    return id
                }
                guard result.state == "absent" else {
                    item.problem = result.message
                    return nil
                }
            }
            try item.validate()
            let submission = Submission(
                text: item.text, profile: item.profile, format: item.solo == nil ? "auto" : "solo", autoResume: item.resume,
                files: try Submission.read(item.files, stamps: item.stamps), preview: false, folderID: item.folder, parentID: item.parent,
                requestID: key, reference: item.reference, permission: item.permission, options: item.options)
            if item.stopped { return await settleStop(item, key) }
            uploading = item.key
            defer { uploading = nil }
            let post = post
            let result = try await Task.detached { try post(submission, progress) }.value
            if let id = result.id {
                item.clear()
                return id
            }
            guard item.pending == key else { return nil }
            if item.stopped { return await settleStop(item, key) }
            if result.state != "pending" { item.cancelPending() }
            item.problem = result.message
        } catch {
            if item.pending == key, item.stopped { return await settleStop(item, key) }
            item.checkFiles()
            item.problem = error.localizedDescription
        }
        return nil
    }
}

// Retain only navigation metadata needed for offline drafts. Never cache model replies here.
struct DraftNavigation: Codable {
    var selected: String?
    var folder: String
    var folders: [ProjectFolder]
    var jobs: [Conversation]
    static var url: URL { DraftShelf.root.appendingPathComponent("navigation.cache") }
}
extension Studio {
    func saveNavigation() {
        let kept = latest.filter { drafts[$0.thread]?.hasContent == true }
        let value = DraftNavigation(selected: selected, folder: folder, folders: folders, jobs: kept)
        guard let data = try? JSONEncoder().encode(value) else { return }
        if (try? Data(contentsOf: DraftNavigation.url)) != data {
            try? data.write(to: DraftNavigation.url, options: .atomic)
        }
    }
    func restoreNavigation() {
        guard let data = try? Data(contentsOf: DraftNavigation.url),
            let saved = try? JSONDecoder().decode(DraftNavigation.self, from: data)
        else { return }
        folders = saved.folders
        jobs = saved.jobs
        if let selected = saved.selected, saved.jobs.contains(where: { $0.thread == selected }) {
            self.selected = selected
            folder = saved.folder
        } else if saved.selected == nil {
            folder = saved.folder
        }
    }
}

extension Studio {
    enum TrashChoice { case plain, move, discard }
    func newTaskAvailable(_ folder: String) -> Bool {
        let key = "new-" + folder
        return drafts[key]?.hasContent != true && drafts[key]?.pending == nil &&
            !FileManager.default.fileExists(atPath: DraftShelf.path(key).path)
    }
    func moveBlocker(_ source: Draft, folder: String) -> String? {
        if source.reference != nil || source.forkID != nil {
            return "원래 작업에 연결된 초안은 이동할 수 없습니다."
        }
        if !newTaskAvailable(folder) {
            return "이 프로젝트의 새 작업에 이미 초안이 있어 이동할 수 없습니다."
        }
        return nil
    }

    // Never remove a draft on a failed or ambiguous reply, or after intervening edits.
    func trashThread(_ thread: String, folder: String, choice: TrashChoice,
                     confirm: () async throws -> Bool) async throws -> Bool {
        let source = drafts[thread]
        guard source?.pending == nil, (source?.hasContent == true) == (choice != .plain) else { return false }
        if choice == .move, let source, moveBlocker(source, folder: folder) != nil { return false }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        let snapshot = try encoder.encode(source?.record)
        if let source, source.hasContent, !source.save() { return false }
        guard try await confirm() else { return false }
        if choice == .plain { return drafts[thread]?.pending == nil && drafts[thread]?.hasContent != true }
        guard let source, source === drafts[thread], source.pending == nil,
              try encoder.encode(source.record) == snapshot else { return false }

        return try finishDraft(source, thread: thread, folder: folder, choice: choice)
    }

    func moveStoppedDraft() {
        guard !sending, let job = current, job.stopped, let source = drafts[job.thread],
              source.hasContent, source.pending == nil else { return }
        if let reason = moveBlocker(source, folder: job.folder) {
            error = reason
            return
        }
        do {
            guard source.save(),
                  try finishDraft(source, thread: job.thread, folder: job.folder, choice: .move)
            else { error = "초안을 이동하지 못했습니다."; return }
            fresh(job.folder)
            saveNavigation()
        } catch { self.error = "초안을 이동하지 못했습니다." }
    }

    private func finishDraft(_ source: Draft, thread: String, folder: String, choice: TrashChoice) throws -> Bool {
        let fm = FileManager.default
        let old = DraftShelf.path(thread)
        if choice == .move {
            guard moveBlocker(source, folder: folder) == nil else { return false }
            var record = source.record
            record.key = "new-" + folder
            record.parent = nil
            record.waitFor = nil
            record.folder = nil
            try DraftShelf.insert(record)
            drafts[record.key]?.retire()
            let moved = Draft(key: record.key, record: record)
            moved.onFirstSave = { [weak self] in self?.saveNavigation() }
            moved.checkFiles()
            drafts[record.key] = moved
        }
        try fm.removeItem(at: old)
        source.retire()
        drafts.removeValue(forKey: thread)
        if choice == .discard { source.pasted.prune([]) }
        return true
    }
}
