import AppKit
import SwiftUI

struct ResearchSource: Decodable, Equatable, Identifiable {
    let id, url: String
    let cited: Bool
    var quoteMatch: Bool? = nil
}

struct ResearchList: View {
    let sources: [ResearchSource]
    let open: (String) -> Void
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("웹 조회 기록").font(.headline)
                Spacer()
                CopyResponse(text: sources.map { "@" + $0.id + " " + $0.url }.joined(separator: "\n"), title: "출처 복사")
            }
            Divider()
            ScrollView {
                VStack(spacing: 4) {
                    ForEach(sources) { item in
                        Button { open(item.url) } label: {
                            HStack(spacing: 10) {
                                Text(item.id).monospacedDigit().foregroundStyle(.secondary).frame(width: 32, alignment: .leading)
                                Text(verbatim: item.url.replacingOccurrences(of: "https://", with: ""))
                                    .lineLimit(1).truncationMode(.middle)
                                Spacer(minLength: 0)
                                if let match = item.quoteMatch {
                                    Image(systemName: match ? "text.quote" : "exclamationmark.triangle")
                                        .foregroundStyle(match ? Color.secondary : Color.orange)
                                        .help(match ? "인용문 일치" : "조회 내용에서 인용문을 찾지 못했습니다")
                                } else if item.cited {
                                    Image(systemName: "quote.bubble").help("답변에 인용됨").accessibilityLabel("답변에 인용됨")
                                }
                                Image(systemName: "arrow.up.right").foregroundStyle(.secondary)
                            }.frame(height: 26).contentShape(Rectangle())
                        }.buttonStyle(.plain).help(item.url)
                    }
                }.padding(.trailing, 12)
            }.frame(height: min(240, CGFloat(sources.count) * 30))
        }.padding(14).frame(width: 340)
    }
}

private struct ResearchButton: View {
    let sources: [ResearchSource], board: PreviewBoard
    @PanelState private var shown = false
    var body: some View {
        Button { shown = true } label: {
            Label("웹 조회 기록", systemImage: "globe").font(.caption)
        }.buttonStyle(.plain).popover(isPresented: $shown) {
            ResearchList(sources: sources) { link in
                guard let url = URL(string: link), url.scheme == "https", PreviewTab.valid(url) else { return }
                shown = false
                let tab = board.add()
                tab.address = link
                tab.navigate()
            }
        }
    }
}

// Keep the animation inside the progress text, independent of transcript layout.
struct RunningSummary: View {
    let text: String
    @PanelState private var sweeping = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Text(verbatim: text)
            .font(.system(size: 13))
            .lineSpacing(4)
            .fixedSize(horizontal: false, vertical: true)
            .foregroundStyle(.primary)
            .mask {
                if reduceMotion {
                    Color.white.opacity(0.72)
                } else {
                    GeometryReader { bounds in
                        let width = bounds.size.width
                        let band = min(180, width * 0.6)
                        ZStack(alignment: .leading) {
                            Color.white.opacity(0.62)
                            LinearGradient(colors: [.clear, .white, .clear],
                                           startPoint: .leading, endPoint: .trailing)
                                .frame(width: band)
                                .offset(x: sweeping ? width : -band)
                                .animation(.linear(duration: 2.4).repeatForever(autoreverses: false),
                                           value: sweeping)
                        }
                        .onAppear { sweeping = true }
                        .onDisappear { sweeping = false }
                    }
                }
            }
    }
}

struct ProjectFolder: Equatable, Codable, Identifiable { let id: String, name: String }
struct Conversation: Equatable, Codable, Identifiable {
    let id: String, thread: String, folder: String, title: String, status: String, label: String, profile: String
    let pinned: Bool, archived: Bool, finished: Bool
    let time: Double
    var solo: SoloChoice? = nil
    var attemptID: String? = nil, resumable: Bool? = nil
    var outputs: [String]? = nil
    var phase: String? = nil, provider: String? = nil
    var isActive: Bool { ConversationState.active(status, finished: finished) }
    var stopped: Bool { !finished && (status == "failed" || status == "interrupted") }
    var job: Job {
        Job(
            id: id, name: title, status: status, label: label, phase: finished ? "종료" : label, cycle: 1, max: 1,
            wake: nil, provider: nil, start: time, archived: archived, parent: nil)
    }
}
struct Turn: Equatable, Decodable, Identifiable {
    struct Match: Equatable, Decodable { let id: String; let line: Int }
    var matches: [Match]? = nil
    var wholeProject: Bool? = nil
    var rating: Int? = nil
    var tokens: UInt64? = nil
    var citations: [String]? = nil
    var webSources: [ResearchSource]? = nil
    var streamText: String? = nil
    var requestedTools: [String]?
    var approval: PendingRequest? = nil, permission: String? = nil
    var parent: String? = nil
    var check: String? = nil, issue: String? = nil
    var agents: [SubAgent]? = nil
    var talk: [PeerMessage]? = nil
    var events: [RunEvent]? = nil, steering: [String]? = nil
    let id: String, request: String, answer: String, attachments: [String], files: [PublishedFile]
}
struct DeletedThread: Equatable, Decodable, Identifiable { let id: String, title: String }
struct SearchHit: Decodable, Identifiable { let id, kind, snippet: String }
struct CLIUpdateStatus: Decodable {
    let id: String?
    let latest: String?
    let available: Bool?
    var key: String { id ?? "codex" }
    var brand: String { key == "agy" ? "ANTIGRAVITY" : key.uppercased() }
    var name: String { key == "agy" ? "Antigravity" : (key == "claude" ? "Claude Code" : "Codex CLI") }
    let version: String?
    let state: String?
    var pending: Bool { state == "waiting" || state == "updating" }
}
struct EvidenceExcerpt: Decodable {
    let name, id, text: String
    let line: Int
    let nextLine: Int?
    let nextOffset: Int?
}
struct InstallProgress: Decodable {
    let package, stage: String
    let done, total: Int
    var label: String {
        switch stage {
        case "install": return tr("설치 중")
        case "fetch": return tr("다운로드 중")
        case "cache": return tr("캐시 확인 중")
        default: return tr("검증 중")
        }
    }
}
struct LibraryReply: Decodable {
    var installProgress: InstallProgress?
    var history: ModelHistory?
    var schedules: [Schedule]?, background: Bool?, offset: Int?
    var ok: Bool?
    var jobsPatch: RowPatch<Conversation>?
    var turnsPatch: RowPatch<Turn>?
    var extract: EvidenceExcerpt?
    var codexCLI: CLIUpdateStatus?
    var cliUpdates: [CLIUpdateStatus]?
    var automaticCLI: Bool?
    var upgradeNeeded: [String:String]?
    var formulae: [String]?, casks: [String]?, versions: [String:String]?, upgrades: [String:String]?
    var recommendations: [String]?, requestedTools: [String]?
    var systemCommands: [String]?
    var clients: [CLIUpdateStatus] { cliUpdates ?? codexCLI.map { [$0] } ?? [] }
    var pendingCLI: Bool { clients.contains { $0.pending } }
    var tools: [DevTool]?, worker: Bool?, brew: Bool?
    var hits: [SearchHit]?
    var trashStamp: String? = nil
    var trash: [DeletedThread]? = nil
    let queue: [WaitingItem]?, suggestions: [MemorySuggestion]?
    let revision: String?, stamp: String?, skipped: Int?
    let folders: [ProjectFolder]?, jobs: [Conversation]?, turns: [Turn]?, folder: String?, error: String?
}
func libraryCall(_ request: [String: String]) async throws -> LibraryReply {
    try await Task.detached(priority: .userInitiated) {
        let (data, error) = fetch(request["action"] == "toolchain" ? "toolchain" : "projects", body: try JSONEncoder().encode(request))
        guard let data else { throw Submission.Issue(detail: error ?? String(format: tr("%@에 연결할 수 없습니다."), tr(Endpoint.hostLabel))) }
        let reply = try JSONDecoder().decode(LibraryReply.self, from: data)
        if let error = reply.error { throw Submission.Issue(detail: error) }
        return reply
    }.value
}
@MainActor final class Studio: ObservableObject {
    private var trashStamp: String?
    @Published var trash: [DeletedThread] = []
    @Published var folders: [ProjectFolder] = []
    @Published var jobs: [Conversation] = [] {
        didSet {
            var seen = Set<String>()
            latest = jobs.filter { seen.insert($0.thread).inserted }
            byID = Dictionary(jobs.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
            byThread = Dictionary(uniqueKeysWithValues: latest.map { ($0.thread, $0) })
            noteSeen()
        }
    }
    // Results the user has already opened. A new status of the same run is new again.
    // Unlike a pending approval, a finished result stops asking for attention once seen.
    static let seenKey = "studio.seen.v2." + Endpoint.storage
    // 16.2.0 did not record the attempt, so a repeated failure looked already seen.
    static let oldSeenKey = "studio.seen.v1." + Endpoint.storage
    @Published private(set) var seen = Set(UserDefaults.standard.stringArray(forKey: Studio.seenKey) ?? [])
    private var seenKnown = UserDefaults.standard.stringArray(forKey: Studio.seenKey) != nil
    private static func stamp(_ c: Conversation) -> String { c.id + ":" + c.status + ":" + (c.attemptID ?? "") }
    func needsLook(_ c: Conversation) -> Bool {
        guard !c.archived, ConversationState.mark(c.status)?.needsLook == true else { return false }
        return c.status == "awaiting_action" || !seen.contains(Self.stamp(c))
    }
    /// The first list after an update is the baseline, so old results do not all light up.
    func noteSeen() { noteSeen(active: NSApp?.isActive == true) }
    func noteSeen(active: Bool) {
        guard !latest.isEmpty else { return }
        var next = seen
        if !seenKnown {
            let old = UserDefaults.standard.stringArray(forKey: Self.oldSeenKey).map(Set.init)
            next.formUnion(latest.filter { old?.contains($0.id + ":" + $0.status) ?? true }.map(Self.stamp))
        } else if active, let current {
            next.insert(Self.stamp(current))
        }
        if next.count > 4000 { next.formIntersection(latest.map(Self.stamp)) }
        guard next != seen || !seenKnown else { return }
        seenKnown = true
        seen = next
        UserDefaults.standard.set(next.sorted(), forKey: Self.seenKey)
    }
    private(set) var latest: [Conversation] = []
    private(set) var byID: [String: Conversation] = [:]
    private var byThread: [String: Conversation] = [:]
    @Published var loadingThread = false
    @Published var skipped = 0
    var revisionForQueue: String { revision ?? "" }
    func stampForQueue(_ key: String) -> String { stamps[key] ?? "" }
    private var revision: String?
    private var stamps: [String: String] = [:]
    private var cached: [String: [Turn]] = [:]
    private var recency: [String] = []
    private var timelineTicket = UUID()
    private var inFlight = false
    private var pendingPoll = false
    var running: Bool {
        queue.contains { $0.state != "error" }
            || latest.contains { $0.isActive }
    }

    @Published var queue: [WaitingItem] = []
    @Published var scheduling: ScheduleSheet.Request?
    /// The comparison on screen.
    @Published var comparing: CompareSheet.Request?
    func cancelItem(_ item: WaitingItem) {
        guard let thread = selected else { return }
        Task {
            do {
                _ = try await libraryCall(["action": "cancel", "thread": thread, "item": item.id])
                await refresh(quiet: true)
            } catch { self.error = error.localizedDescription }
        }
    }
    @Published var turns: [Turn] = []
    @Published var selected: String?
    @Published var folder = ""
    @Published var error = ""
    @Published private(set) var syncError = ""
    func didSync(_ issue: String = "") {
        if syncError != issue { syncError = issue }
    }
    @Published var loading = false
    @Published var sending = false
    /// The draft whose request is being sent now. Checks for a receipt do not count.
    @Published var uploading: String?
    var post: @Sendable (Submission, @escaping @Sendable (Int) -> Void) throws -> Submission.Receipt = {
        try $0.send(progress: $1)
    }
    @Published var archived = false
    @Published var collapsed = Set<String>()
    @Published var search = ""
    var drafts = Dictionary(
        DraftShelf.records().map { ($0.key, Draft(key: $0.key, record: $0)) }, uniquingKeysWith: { a, _ in a })
    init() {
        restoreNavigation()
        for d in drafts.values { d.onFirstSave = { [weak self] in self?.saveNavigation() } }
    }
    func flushDrafts() {
        for item in drafts.values { item.save() }
        saveNavigation()
    }
    var draftKey: String { selected ?? "new-" + folder }
    var draft: Draft {
        if let value = drafts[draftKey] { return value }
        let value = Draft(key: draftKey, profile: current?.profile ?? "balanced")
        value.solo = selected == nil ? SoloCatalog.shared.preferred : current?.solo
        drafts[draftKey] = value
        value.onFirstSave = { [weak self] in self?.saveNavigation() }
        return value
    }
    var current: Conversation? { selected.flatMap { byThread[$0] } }
    var visible: [Conversation] {
        latest.filter {
            $0.archived == archived
                && (search.isEmpty || $0.title.localizedCaseInsensitiveContains(search)
                    || folderName($0.folder).localizedCaseInsensitiveContains(search))
        }
    }
    func folderName(_ id: String) -> String { folders.first { $0.id == id }?.name ?? "일반" }
    private var ticket = UUID()
    private func cancelSelection() {
        drafts[draftKey]?.save()
        queue = []
        timelineTicket = UUID()
        loadingThread = false
    }
    func fresh(_ target: String = "") {
        guard !sending else { return }
        cancelSelection()
        selected = nil
        folder = target
        turns = []
        archived = false
        search = ""
        collapsed.remove(target)
        error = ""
    }
    func changeFolder(_ target: String) {
        guard !sending, folder != target else { return }
        let old = draftKey
        if let input = drafts[old], input.hasContent || input.pending != nil {
            let destination = "new-" + target
            guard input.pending == nil else {
                error = "전송 대기를 취소한 뒤 이동하세요."
                return
            }
            guard newTaskAvailable(target) else {
                error = "목적지에 작성 중인 초안이 있습니다. 사이드바에서 열어 주세요."
                return
            }
            guard input.save() else { return }
            var record = input.record
            record.key = destination
            do {
                try DraftShelf.insert(record)
                drafts[destination]?.retire()
                let moved = Draft(key: destination, record: record)
                moved.onFirstSave = { [weak self] in self?.saveNavigation() }
                moved.checkFiles()
                drafts[destination] = moved
                try FileManager.default.removeItem(at: DraftShelf.path(old))
                input.retire()
                drafts.removeValue(forKey: old)
            } catch {
                self.error = "초안을 이동하지 못했습니다."
                return
            }
        }
        fresh(target)
        saveNavigation()
    }
    func open(_ j: Conversation, refreshNow: Bool = true) {
        guard !sending else { return }
        select(j, refreshNow: refreshNow)
    }
    private func select(_ j: Conversation, refreshNow: Bool) {
        cancelSelection()
        if selected != j.thread { turns = cached[j.thread] ?? [] }
        selected = j.thread
        folder = j.folder
        archived = j.archived
        collapsed.remove(j.folder)
        error = ""
        noteSeen(active: true)
        if refreshNow { Task { await refresh(quiet: true) } }
    }
    func refresh(show: String? = nil, quiet: Bool = false) async {
        let mine = UUID()
        ticket = mine
        inFlight = true
        let identity = timelineTicket
        let thread = selected
        if loading != !quiet { loading = !quiet }
        let pending = thread != nil && turns.isEmpty
        if loadingThread != pending { loadingThread = pending }
        defer {
            if ticket == mine {
                if loading { loading = false }
                if loadingThread { loadingThread = false }
                inFlight = false
                if pendingPoll {
                    pendingPoll = false
                    Task { await self.poll() }
                }
            }
        }
        var params = ["action": "sync"]
        if quiet, let revision { params["revision"] = revision }
        if let thread, show == nil {
            params["thread"] = thread
            if quiet, let stamp = stamps[thread], cached[thread] != nil { params["stamp"] = stamp }
        }
        do {
            let reply = try await libraryCall(params)
            guard ticket == mine else { return }
            let newJobs = reply.jobs ?? reply.jobsPatch?.applying(to: jobs, token: revision)
            let newTurns = reply.turns ?? thread.flatMap { id in
                reply.turnsPatch?.applying(to: cached[id] ?? [], token: stamps[id])
            }
            if quiet && ((reply.jobsPatch != nil && newJobs == nil) ||
                         (reply.turnsPatch != nil && newTurns == nil)) {
                await refresh()
                return
            }
            if let rows = newJobs {
                if folders != (reply.folders ?? []) { folders = reply.folders ?? [] }
                trashStamp = reply.trashStamp
                if trash != (reply.trash ?? []) { trash = reply.trash ?? [] }
                for item in trash { cached[item.id] = nil; stamps[item.id] = nil }
                if jobs != rows { jobs = rows }
                if skipped != (reply.skipped ?? 0) { skipped = reply.skipped ?? 0 }
                revision = reply.revision
                saveNavigation()
            }
            guard timelineTicket == identity else { return }
            didSync()
            if show == nil && !sending { Task { await self.drain() } }
            if let show {
                showReceipt(show)
                return
            }
            if let waiting = reply.queue, waiting != queue { queue = waiting }
            if let j = current {
                if folder != j.folder { folder = j.folder }
                if let rows = newTurns {
                    if turns != rows { turns = rows }
                    cached[j.thread] = rows
                    stamps[j.thread] = reply.stamp
                    recency.removeAll { $0 == j.thread }
                    recency.append(j.thread)
                    while recency.count > 6 {
                        let old = recency.removeFirst()
                        cached[old] = nil
                        stamps[old] = nil
                    }
                }
            } else if selected != nil || (!folder.isEmpty && !folders.contains(where: { $0.id == folder })) {
                fresh()
            }
        } catch { if ticket == mine && timelineTicket == identity { didSync(error.localizedDescription) } }
    }
    // A receipt arrives while manual navigation is still locked by the sender.
    func showReceipt(_ id: String, refreshNow: Bool = true) {
        guard let job = byID[id] else {
            error = "접수된 작업을 목록에서 찾지 못했습니다. 새로고침해 주세요."
            return
        }
        search = ""
        select(job, refreshNow: refreshNow)
        saveNavigation()
    }
    func poll() async {
        if inFlight { pendingPoll = true; return }
        guard !sending,
            NSApp.windows.contains(where: {
                $0.occlusionState.contains(.visible) && !$0.isMiniaturized && $0.title == Endpoint.name
            })
        else { return }
        await refresh(quiet: true)
    }
    func archive(_ c: Conversation, store: Store, approve: Bool = false) {
        if approve {
            guard canDecide(c.id), current == c else { return }
            sending = true
        }
        Task {
            do {
                let newValue = !c.archived
                try await Task.detached(priority: .userInitiated) {
                    let (info, issue) = readDetail(c.id)
                    guard let info, let version = info.version, info.finished == true, info.archived == c.archived,
                          !approve || (info.approvedAt == nil && info.approval == nil && info.child == nil)
                    else {
                        throw Submission.Issue(detail: issue ?? "상태가 변경되었습니다. 새로고침해 주세요.")
                    }
                    let request = try JSONSerialization.data(withJSONObject: [
                        "id": c.id, "version": version, "action": approve ? "approve" : (newValue ? "archive" : "restore"),
                    ])
                    let (data, problem) = fetch("action", body: request)
                    guard let data else { throw Submission.Issue(detail: problem ?? "연결을 확인하세요.") }
                    let result = try JSONDecoder().decode(DetailScreen.Reply.self, from: data)
                    guard result.ok == true else { throw Submission.Issue(detail: result.error ?? "작업 상태를 확인하세요.") }
                }.value
                if approve { sending = false }
                if selected == c.thread {
                    fresh()
                    archived = c.archived
                }
                store.refreshAfterChange()
                await refresh()
            } catch {
                if approve { sending = false }
                self.error = error.localizedDescription
            }
        }
    }
    func emptyTrash(store:Store) {
        guard let stamp = trashStamp, !trash.isEmpty, !sending else { return }
        if trash.contains(where: { drafts[$0.id]?.hasContent == true || drafts[$0.id]?.pending != nil }) {
            error = "작성 중인 초안이 있는 대화를 복원한 뒤 다시 시도하세요."
            return
        }
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = String(format: tr("휴지통의 대화 %d개를 영구 삭제할까요?"), trash.count)
        alert.informativeText = String(format: tr("%@의 대화 기록, 첨부 사본과 결과물이 삭제됩니다. 복구할 수 없습니다. 다운로드한 파일은 유지됩니다."), tr(Endpoint.hostLabel))
        alert.addButton(withTitle:tr("취소"))
        alert.addButton(withTitle:tr("영구 삭제")).hasDestructiveAction = true
        guard alert.runModal() == .alertSecondButtonReturn else { return }
        sending = true
        Task {
            defer { sending = false }
            do {
                _ = try await libraryCall(["action":"emptyTrash","stamp":stamp])
                store.refreshAfterChange()
                await refresh()
            } catch { self.error = error.localizedDescription }
        }
    }
    static func trashAlert(title: String, hasDraft: Bool, blocker: String?) -> NSAlert {
        let alert = NSAlert()
        alert.messageText = tr("이 작업을 삭제할까요?")
        alert.informativeText = String(format: tr("‘%@’ 대화와 결과물은 휴지통으로 이동합니다."), String(title.prefix(70)))
        alert.addButton(withTitle: tr("취소")).keyEquivalent = "\r"
        if hasDraft {
            alert.informativeText += "\n" + tr("삭제한 초안은 복구할 수 없습니다. 원본 파일은 유지됩니다.")
            if let blocker { alert.informativeText += "\n" + tr(blocker) }
            alert.addButton(withTitle: tr("초안을 새 작업으로 옮기고 삭제")).isEnabled = blocker == nil
            alert.addButton(withTitle: tr("초안과 함께 삭제")).hasDestructiveAction = true
        } else {
            alert.addButton(withTitle: tr("삭제")).hasDestructiveAction = true
        }
        return alert
    }
    private func trashNotice(_ message: String) {
        let alert = NSAlert()
        alert.messageText = tr(message)
        alert.addButton(withTitle: tr("확인"))
        alert.runModal()
    }
    func confirmTrash(_ c: Conversation, store: Store) {
        guard !sending else { return }
        let input = drafts[c.thread]
        guard input?.pending == nil else {
            trashNotice("전송 대기를 취소한 뒤 삭제하세요.")
            return
        }
        let hasDraft = input?.hasContent == true
        let blocker = input.flatMap { moveBlocker($0, folder: c.folder) }
        let response = Self.trashAlert(title: c.title, hasDraft: hasDraft, blocker: blocker).runModal()
        let choice: TrashChoice
        switch response {
        case .alertSecondButtonReturn: choice = hasDraft ? .move : .plain
        case .alertThirdButtonReturn where hasDraft: choice = .discard
        default: return
        }
        changeTrash(c.thread, head: c.id, folder: c.folder, choice: choice, store: store)
    }
    func changeTrash(_ thread: String, head: String? = nil, folder target: String = "",
                     choice: TrashChoice = .plain, store: Store) {
        guard !sending else { return }
        sending = true
        Task {
            var accepted = false
            do {
                if let head {
                    let applied = try await trashThread(thread, folder: target, choice: choice) {
                        let reply = try await libraryCall(["action":"trash", "thread":thread, "head":head])
                        accepted = reply.ok == true
                        return accepted
                    }
                    sending = false
                    if !applied { trashNotice(accepted ? "초안이 남아 있습니다. 휴지통에서 대화를 복원하세요." : "삭제를 확인하지 못했습니다. 목록을 새로고침하세요.") }
                    if applied {
                        if choice == .move { fresh(target) }
                        else if selected == thread { fresh() }
                        saveNavigation()
                    }
                } else {
                    _ = try await libraryCall(["action":"untrash", "thread":thread])
                    sending = false
                }
            } catch {
                sending = false
                trashNotice(accepted ? "초안이 남아 있습니다. 휴지통에서 대화를 복원하세요." : error.localizedDescription)
            }
            store.refreshAfterChange()
            await refresh()
        }
    }
    /// The server knows nothing about an unsent draft, so ask here before its project goes away.
    func removeProject(_ project: ProjectFolder) {
        let key = "new-" + project.id
        guard let draft = drafts[key], draft.hasContent || draft.pending != nil else {
            mutate("removeFolder", folder: project.id)
            return
        }
        guard !sending else { return }
        guard draft.pending == nil else {
            trashNotice("전송 대기를 취소한 뒤 삭제하세요.")
            return
        }
        let blocker = moveBlocker(draft, folder: "")
        let alert = NSAlert()
        alert.messageText = String(format: tr("‘%@’ 프로젝트에 보내지 않은 초안이 있습니다."), String(project.name.prefix(70)))
        alert.informativeText = blocker.map(tr) ?? tr("초안을 프로젝트 없는 새 작업으로 옮길 수 있습니다.")
        alert.addButton(withTitle: tr("취소")).keyEquivalent = "\r"
        alert.addButton(withTitle: tr("초안을 새 작업으로 옮기고 삭제")).isEnabled = blocker == nil
        let discard = alert.addButton(withTitle: tr("초안과 함께 삭제"))
        discard.hasDestructiveAction = true
        let choice: TrashChoice
        switch alert.runModal() {
        case .alertSecondButtonReturn: choice = .move
        case .alertThirdButtonReturn: choice = .discard
        default: return
        }
        sending = true
        Task {
            do {
                let applied = try await trashThread(key, folder: "", choice: choice) {
                    try await libraryCall(["action": "removeFolder", "folder": project.id, "thread": "", "name": ""]).ok != false
                }
                sending = false
                if applied { fresh(""); saveNavigation() }
                else { trashNotice("삭제를 확인하지 못했습니다. 목록을 새로고침하세요.") }
            } catch {
                sending = false
                self.error = error.localizedDescription
            }
            await refresh()
        }
    }
    func mutate(_ action: String, folder key: String = "", thread: String = "", name: String = "") {
        Task {
            do {
                let reply = try await libraryCall(["action": action, "folder": key, "thread": thread, "name": name])
                if action == "create", let key = reply.folder {
                    if selected == nil { changeFolder(key) } else { fresh(key) }
                }
                if action == "move" { collapsed.remove(key) }
                await refresh()
            } catch { self.error = error.localizedDescription }
        }
    }
}

@MainActor final class Composer {
    static let shared = Composer()
    let studio = Studio()
    private(set) var window: NSWindow?
    @objc private func toggleSidebar() {
        NotificationCenter.default.post(name: .init("LidRelay.toggleSidebar"), object: nil)
    }
    func installSidebarButton(_ w: NSWindow) {
        let accessory = NSTitlebarAccessoryViewController()
        accessory.layoutAttribute = .left
        let button = NSButton(
            image: NSImage(systemSymbolName: "sidebar.left", accessibilityDescription: "사이드바 전환")!, target: self,
            action: #selector(toggleSidebar))
        button.isBordered = false
        button.bezelStyle = .accessoryBarAction
        button.imageScaling = .scaleNone
        button.image = button.image?.withSymbolConfiguration(.init(pointSize: 15, weight: .regular))
        button.toolTip = "사이드바 전환 (⌃⌘S)"
        button.frame = NSRect(x: 0, y: 0, width: 35, height: 26)
        accessory.view = button
        w.addTitlebarAccessoryViewController(accessory)
    }
    func show(_ store: Store, run: String? = nil, new: Bool = false) {
        if window == nil {
            let host = NSHostingController(rootView: StudioView(model: studio, store: store))
            host.sizingOptions = []
            let w = NSWindow(contentViewController: host)
            w.title = Endpoint.name
            w.titleVisibility = .hidden
            w.styleMask = [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView]
            w.titlebarAppearsTransparent = true
            w.isReleasedWhenClosed = false
            installSidebarButton(w)
            w.contentMinSize = NSSize(width: 740, height: 510)
            w.setContentSize(NSSize(width: 1000, height: 700))
            w.center()
            w.setFrameAutosaveName("LidRelay.Workspace")
            window = w
        }
        if new { studio.fresh() }
        Task { await studio.refresh(show: run) }
        NSApp.activate(ignoringOtherApps: true)
        window?.makeKeyAndOrderFront(nil)
    }
}
private struct SideMaterial: NSViewRepresentable {
    func makeNSView(context: Context) -> NSVisualEffectView {
        let v = NSVisualEffectView()
        v.material = .sidebar
        v.blendingMode = .behindWindow
        v.state = .active
        return v
    }
    func updateNSView(_ v: NSVisualEffectView, context: Context) {}
}
private struct LibraryEdit: Identifiable {
    let id = UUID(), action: String, heading: String, key: String, thread: String
    var name: String
}
private struct StatusMark: View {
    let mark: ConversationState.Mark
    let unseen: Bool
    private var look: (String, String) {
        switch mark {
        case .running: ("circle.dotted", "작업 중")
        case .waiting: ("clock", "사용량 대기")
        case .attention: ("exclamationmark.circle", "확인 필요")
        case .failed: ("xmark.circle", "작업 중단 또는 검증 실패")
        case .done: ("checkmark", "작업 완료")
        }
    }
    var body: some View {
        // The shape carries the meaning. Color only separates new results from seen ones.
        Image(systemName: unseen ? look.0 + ".fill" : look.0)
            .font(.system(size: mark == .done ? 9 : 11, weight: .medium))
            .foregroundStyle(!unseen ? Color.secondary.opacity(0.75) : mark == .failed ? Color.red : Color.orange)
            .help(tr(look.1)).accessibilityLabel(tr(look.1))
    }
}
private struct SidebarItem: View {
    let title: String, symbol: String?, active: Bool, action: () -> Void
    var nested = false
    var trailing: AnyView? = nil
    var reserve: CGFloat = 28
    var running = false
    var mark: ConversationState.Mark? = nil
    var unseen = false
    @PanelState private var over = false
    var body: some View {
        HStack(spacing: 0) {
            Button(action: action) {
                HStack(spacing: 9) {
                    if nested {
                        Rectangle().fill(Color.primary.opacity(0.105)).frame(width: 1, height: 32).padding(
                            .horizontal, 8)
                    } else if let symbol {
                        Image(systemName: symbol).font(.system(size: 14, weight: .regular)).frame(width: 17)
                            .foregroundStyle(active ? Color.primary : Color.primary.opacity(0.78))
                    }
                    Text(tr(title)).lineLimit(1).truncationMode(.tail)
                        .font(
                            .system(
                                size: 13, weight: active || symbol?.hasPrefix("folder") == true ? .medium : .regular))
                    Spacer(minLength: 0)
                }.padding(.leading, 10).frame(height: nested ? 32 : 34).contentShape(Rectangle())
            }.buttonStyle(.plain).help(title)
            if let trailing {
                ZStack(alignment: .center) {
                    if over || active {
                        trailing
                    } else if running {
                        RunningDot().accessibilityLabel("작업 중")
                    } else if let mark {
                        StatusMark(mark: mark, unseen: unseen)
                    } else {
                        Color.clear
                    }
                }.frame(width: reserve, height: 26).padding(.trailing, 3)
            } else {
                Spacer().frame(width: 8)
            }
        }.background {
            RoundedRectangle(cornerRadius: 9, style: .continuous)
                .fill(active ? AnyShapeStyle(LinearGradient(colors: [Look.accent.opacity(0.24), Look.glow.opacity(0.1)], startPoint: .leading, endPoint: .trailing))
                      : AnyShapeStyle(Color.primary.opacity(over ? 0.055 : 0)))
        }
            .animation(.easeOut(duration: 0.16), value: over).animation(.easeOut(duration: 0.2), value: active)
            .onHover { over = $0 }
    }
}
private struct StudioDivider: View {
    @Binding var width: Double
    let limit: CGFloat
    @PanelState private var origin: Double?
    var body: some View {
        Rectangle().fill(Color.primary.opacity(0.105)).frame(width: 1)
            .overlay {
                Color.clear.frame(width: 9).contentShape(Rectangle())
                    .onHover { inside in if inside { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() } }
                    .onTapGesture(count: 2) { width = 252 }
                    .gesture(
                        DragGesture(minimumDistance: 1, coordinateSpace: .global)
                            .onChanged { d in
                                let start = origin ?? min(width, limit)
                                origin = start
                                width = min(limit, max(206, start + d.translation.width))
                            }.onEnded { _ in origin = nil })
            }
            .help("드래그하여 너비 조절 · 두 번 클릭하여 기본값 복원")
    }
}
private struct CopyResponse: View {
    let text: String
    var title: LocalizedStringKey = "답변 복사"
    @PanelState private var copied = false
    var body: some View {
        Button {
            let board = NSPasteboard.general
            board.clearContents()
            copied = board.setString(text, forType: .string)
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.4) { copied = false }
        } label: {
            Label(copied ? "복사됨" : title, systemImage: copied ? "checkmark" : "doc.on.doc")
                .font(.system(size: 11, weight: .medium))
                .frame(minWidth: 78, minHeight: 24, alignment: .leading)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain).foregroundStyle(.secondary)
        .help(Text(title))
    }
}
struct StudioView: View {
    @PanelState private var aside: Turn?
    @StateObject var preview = PreviewBoard()
    @AppStorage("studio.preview.ratio") private var ratio = 0.49
    @PanelState private var initialRatio: Double?
    private var left: Bool { sidebar && !preview.visible }
    private func toggleSide() {
        if preview.visible {
            preview.hide()
            sidebar = true
        } else {
            sidebar.toggle()
        }
    }

    @ObservedObject var model: Studio
    @ObservedObject var store: Store
    @PanelState private var settings: ProjectFolder?
    @PanelState private var edit: LibraryEdit?
    @PanelState private var inspecting: Job?
    @AppStorage("studio.sidebar.visible") private var sidebar = true
    @AppStorage("studio.sidebar.width") private var sideWidth: Double = 252
    @PanelState private var expanded = Set<String>()
    @PanelState private var folded = Set<String>()
    @PanelState private var hits = [SearchHit]()
    @PanelState private var searchTarget: String?
    @PanelState private var searchBusy = false
    @PanelState private var onlyLook = false
    @ObservedObject private var solo = SoloCatalog.shared
    @ObservedObject private var comparisons = Comparisons.shared
    @FocusState private var searching: Bool
    private func nameDialog(
        _ action: String, _ heading: String, _ key: String = "", _ thread: String = "", _ name: String = ""
    ) {
        edit = LibraryEdit(action: action, heading: heading, key: key, thread: thread, name: name)
    }
    private func heading(_ title: String, _ key: String, add: Bool = false) -> some View {
        HStack(spacing: 4) {
            Button {
                if folded.contains(key) { folded.remove(key) } else { folded.insert(key) }
            } label: {
                HStack(spacing: 5) {
                    Text(tr(title)).font(.system(size: 11.5, weight: .semibold))
                    Image(systemName: folded.contains(key) ? "chevron.right" : "chevron.down").font(
                        .system(size: 8, weight: .semibold))
                }.padding(.vertical, 5).contentShape(Rectangle())
            }.buttonStyle(.plain)
            Spacer()
            if add {
                Button {
                    nameDialog("create", "새 프로젝트")
                } label: {
                    Image(systemName: "folder.badge.plus").font(.system(size: 13)).frame(width: 25, height: 24)
                }
                .buttonStyle(.plain).help("새 프로젝트 (⇧⌘N)").accessibilityLabel("새 프로젝트")
            }
        }.padding(.leading, 10).padding(.trailing, 4).foregroundStyle(.secondary).frame(height: 26).padding(.top, 13)
            .padding(.bottom, 2)
    }
    private func derive(_ c: Conversation, branch: Bool, regenerate: Bool = false, using choice: SoloChoice? = nil) {
        guard !model.sending else { return }
        guard model.newTaskAvailable(c.folder) else {
            model.error = "이 프로젝트의 기존 새 작업 초안을 먼저 저장하거나 비워 주세요."
            return
        }
        if branch {
            model.fresh(c.folder)
            let draft = model.draft
            draft.clear()
            draft.solo = c.solo
            draft.forkID = c.id
            if regenerate {
                draft.text = tr("이전 질문에 다시 답변해 주세요. 외부 작업은 반복하지 마세요.")
            }
            draft.profile = c.profile
            draft.save()
        } else {
            Task {
                do {
                    let reply = try await libraryCall(["action":"timeline","thread":c.thread])
                    guard let turn = reply.turns?.first(where: { $0.id == c.id }) else {
                        model.error = "원래 요청을 찾지 못했습니다."
                        return
                    }
                    guard !model.sending, model.newTaskAvailable(c.folder) else {
                        model.error = "새 작업의 초안이나 전송 상태를 확인하세요."
                        return
                    }
                    model.fresh(c.folder)
                    let draft = model.draft
                    draft.clear()
                    draft.profile = c.profile
                    draft.text = turn.request
                    if let choice { draft.solo = choice }
                    if !turn.attachments.isEmpty { draft.problem = "요청만 복제했습니다. 필요한 첨부 파일을 다시 선택하세요." }
                    draft.save()
                } catch { model.error = error.localizedDescription }
            }
        }
    }
    @ViewBuilder private func actions(_ c: Conversation) -> some View {
        Button(c.pinned ? "고정 해제" : "고정") { model.mutate("pin", thread: c.thread) }
        Button("이름 변경") { nameDialog("rename", "작업 이름 변경", "", c.thread, c.title) }
        Menu("프로젝트로 이동") {
            Button("일반") { model.mutate("move", thread: c.thread) }.disabled(c.folder == "")
            ForEach(model.folders) { f in
                Button(f.name) { model.mutate("move", folder: f.id, thread: c.thread) }.disabled(c.folder == f.id)
            }
        }
        Divider()
        if c.finished { Button(c.archived ? "복원" : "보관") { model.archive(c, store: store) } }
        Button("작업 상세") { inspecting = c.job }
        if let item = Comparisons.shared.holding(c.id) { Button("답변 비교 보기") { model.comparing = .init(id: item.id) } }
        Button("대화 내보내기…") { Task { await Transcript.export(c, model: model) } }
        if c.finished { Button("여기서 분기") { derive(c, branch: true) } }
        Button("요청 복제") { derive(c, branch: false) }
        Divider()
        Button(role: .destructive) {
            model.confirmTrash(c, store: store)
        } label: { Text("삭제").foregroundStyle(.red) }.disabled(model.sending || !ConversationState.canTrash(c.status, finished: c.finished))
    }
    private func row(_ c: Conversation, _ nested: Bool = false) -> some View {
        SidebarItem(
            title: c.title, symbol: c.pinned ? "pin" : nil,
            active: model.selected == c.thread, action: { model.open(c) }, nested: nested,
            trailing: AnyView(
                Menu {
                    actions(c)
                } label: {
                    Image(systemName: "ellipsis").frame(width: 24, height: 26).contentShape(Rectangle())
                        .accessibilityLabel(c.title + tr(" 작업 메뉴"))
                }.menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
            ), running: c.isActive, mark: ConversationState.mark(c.status), unseen: model.needsLook(c)
        ).contextMenu { actions(c) }
    }
    @ViewBuilder private func folderActions(_ f: ProjectFolder) -> some View {
        Button("새 작업") { model.fresh(f.id) }
        Button("개발 환경 확인") { AppPreferences.shared.show(folder:f.id) }
        Button("지침 및 공용 자료…") { settings = f }
        Button("이름 변경") { nameDialog("renameFolder", "프로젝트 이름 변경", f.id, "", f.name) }
        if !model.jobs.contains(where: { $0.folder == f.id }) {
            Button("빈 프로젝트 삭제", role: .destructive) { model.removeProject(f) }.disabled(model.sending)
        }
    }
    private func folderRow(_ f: ProjectFolder, _ list: [Conversation]) -> some View {
        let closed = model.collapsed.contains(f.id) && model.search.isEmpty
        return VStack(spacing: 0) {
            SidebarItem(
                title: f.name, symbol: closed ? "folder" : "folder.fill",
                active: model.folder == f.id && model.selected == nil,
                action: {
                    if list.isEmpty {
                        model.fresh(f.id)
                    } else if closed {
                        model.collapsed.remove(f.id)
                    } else {
                        model.collapsed.insert(f.id)
                    }
                },
                trailing: AnyView(
                    HStack(spacing: 6) {
                        Menu {
                            folderActions(f)
                        } label: {
                            Image(systemName: "ellipsis").frame(width: 18, height: 22)
                        }.menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
                        Button {
                            model.fresh(f.id)
                        } label: {
                            Image(systemName: "square.and.pencil").frame(width: 19, height: 22)
                        }.buttonStyle(.plain).named("프로젝트에 새 작업 추가")
                    }.foregroundStyle(.secondary)), reserve: 51
            ).contextMenu { folderActions(f) }
            if !closed {
                ForEach(Array(list.prefix(expanded.contains(f.id) || !model.search.isEmpty ? list.count : 5))) { c in
                    row(c, true)
                }
                if list.count > 5 && model.search.isEmpty {
                    Button(expanded.contains(f.id) ? "접기" : "더 보기") {
                        if expanded.contains(f.id) { expanded.remove(f.id) } else { expanded.insert(f.id) }
                    }
                    .buttonStyle(.plain).foregroundStyle(.secondary).padding(.leading, 37).frame(
                        maxWidth: .infinity, alignment: .leading
                    ).frame(height: 28)
                }
            }
        }
    }
    private func showOutput(_ job: Conversation, name: String) {
        guard !model.sending else { return }
        model.open(job, refreshNow: false)
        Task {
            await model.refresh()
            guard model.selected == job.thread, let t = model.turns.first(where: { $0.id == job.id }),
                let i = t.files.firstIndex(where: { $0.name == name })
            else { return }
            preview.openVersion(job.id, i, turns: model.turns)
        }
    }
    private func outputRow(_ job: Conversation, _ name: String) -> some View {
        let subtitle = tr(model.folderName(job.folder)) + " · " + String(job.id.suffix(6))
        return Button {
            showOutput(job, name: name)
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(name).lineLimit(1).truncationMode(.middle)
                Text(subtitle).lineLimit(1).font(.caption).foregroundStyle(.secondary)
            }.frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 10).padding(.vertical, 5)
                .contentShape(Rectangle())
        }.buttonStyle(.plain).help(job.title)
    }
    @ViewBuilder private func outputResults(_ matches: [Conversation]) -> some View {
        if !matches.isEmpty {
            Text("결과물").font(.caption.weight(.semibold)).foregroundStyle(.secondary).padding(.leading, 10).padding(
                .top, 14)
            ForEach(matches) { job in
                let names: [String] = (job.outputs ?? []).filter { $0.localizedCaseInsensitiveContains(model.search) }
                ForEach(names, id: \.self) { name in outputRow(job, name) }
            }
        }
    }
    private func searchContents(_ query: String) async {
        hits = []
        searchBusy = false
        guard query.trimmingCharacters(in: .whitespacesAndNewlines).count >= 2 else { return }
        searchBusy = true
        defer { if model.search == query { searchBusy = false } }
        do {
            try await Task.sleep(for: .milliseconds(380))
            let reply = try await libraryCall(["action":"search","query":query])
            guard !Task.isCancelled, model.search == query else { return }
            hits = reply.hits ?? []
        } catch { if !Task.isCancelled { model.error = error.localizedDescription } }
    }
    @ViewBuilder private func contents(_ results: [SearchHit]) -> some View {
        if !results.isEmpty {
            Text("내용 일치").font(.caption.weight(.semibold)).foregroundStyle(.secondary).padding(.leading,10).padding(.top,10)
            ForEach(results) { hit in
                if let job = model.byID[hit.id] {
                    Button {
                        searchTarget = hit.id
                        model.open(job)
                    } label: {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(verbatim: job.title).lineLimit(1)
                            Text(verbatim: hit.kind + " · " + hit.snippet).font(.caption).lineLimit(2).foregroundStyle(.secondary)
                        }.frame(maxWidth:.infinity,alignment:.leading).padding(.horizontal,10).padding(.vertical,5)
                            .contentShape(Rectangle())
                    }.buttonStyle(.plain)
                }
            }
        }
    }
    private var side: some View {
        let inset: CGFloat = 11
        // Extend the scroll view to the divider, reserving the expanded overlay track inside it.
        let track = NSScroller.scrollerWidth(for: .regular, scrollerStyle: .overlay)
        let matches: [Conversation] =
            model.search.isEmpty
            ? []
            : model.jobs.filter { job in
                job.archived == model.archived
                    && (job.outputs ?? []).contains(where: { $0.localizedCaseInsensitiveContains(model.search) })
            }

        let visible = model.visible
        let pins = visible.filter { $0.pinned }
        let groups = Dictionary(grouping: visible.filter { !$0.pinned }, by: \.folder)
        let general = groups[""] ?? []
        let filtering = !model.search.isEmpty
        let found = filtering ? hits.filter { model.byID[$0.id]?.archived == model.archived } : []
        return VStack(spacing: 0) {
            Button {
                model.fresh()
            } label: {
                HStack(spacing: 9) {
                    Image(systemName: "square.and.pencil").font(.system(size: 15)).frame(width: 17)
                    Text("새 작업").font(.system(size: 13, weight: .medium))
                    Spacer()
                    Text("⌘N").font(.system(size: 11, weight: .medium)).foregroundStyle(.secondary)
                }.padding(.horizontal, 10).frame(height: 34).contentShape(Rectangle())
            }.buttonStyle(.plain)
            Button {
                model.scheduling = .init(rule: nil)
            } label: {
                HStack(spacing: 9) {
                    Image(systemName: "clock").font(.system(size: 14)).frame(width: 17)
                    Text("예약 작업").font(.system(size: 13, weight: .medium))
                    Spacer()
                }.padding(.horizontal, 10).frame(height: 30).contentShape(Rectangle())
            }.buttonStyle(.plain)
            HStack(spacing: 9) {
                Image(systemName: "magnifyingglass").font(.system(size: 13)).frame(width: 17)
                TextField("통합 검색", text: $model.search).task(id: model.search) { await searchContents(model.search) }.textFieldStyle(.plain).focused($searching)
                    .foregroundStyle(.primary).onExitCommand {
                        model.search = ""
                        searching = false
                    }
                if filtering {
                    Button {
                        model.search = ""
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                    }.buttonStyle(.plain).named("검색 지우기")
                } else if !searching {
                    Text("⌘F").font(.system(size: 11))
                }
            }.padding(.horizontal, 10).frame(height: 31).foregroundStyle(.secondary)
                .background(Color.primary.opacity(0.055), in: RoundedRectangle(cornerRadius: 8))
                .overlay(
                    RoundedRectangle(cornerRadius: 8).stroke(
                        searching ? Look.accent.opacity(0.75) : .clear, lineWidth: 1)
                )
                .padding(.top, 5).padding(.bottom, 4)
            let look = visible.filter { model.needsLook($0) }
            let looking = onlyLook && !filtering
            if !filtering && (looking || !look.isEmpty) {
                Button { onlyLook.toggle() } label: {
                    HStack(spacing: 6) {
                        Image(systemName: look.isEmpty ? "checkmark.circle" : "exclamationmark.circle.fill")
                            .foregroundStyle(look.isEmpty ? Color.secondary : Color.orange).frame(width: 17)
                        Text(look.isEmpty ? "모두 확인했습니다" : "확인 필요")
                        if !look.isEmpty { Text("\(look.count)").monospacedDigit().foregroundStyle(.secondary) }
                        Spacer()
                        if looking { Text("전체 보기").foregroundStyle(.secondary) }
                    }.font(.system(size: 12, weight: .medium)).padding(.horizontal, 10).frame(height: 28)
                        .background(Color.primary.opacity(looking ? 0.075 : 0), in: RoundedRectangle(cornerRadius: 8))
                        .contentShape(Rectangle())
                }.buttonStyle(.plain).accessibilityAddTraits(looking ? .isSelected : [])
                    .help(looking ? "전체 작업 보기" : "확인이 필요한 작업만 보기")
            }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if looking {
                        // Keep the opened row in place although opening it marks it as seen.
                        ForEach(visible.filter { model.needsLook($0) || $0.thread == model.selected }) { row($0) }
                    } else {
                    contents(found)
                    outputResults(matches)
                    if !pins.isEmpty {
                        heading("고정됨", "pin")
                        if filtering || !folded.contains("pin") { ForEach(pins) { row($0) } }
                    }
                    if (!model.archived && !filtering) || model.folders.contains(where: { groups[$0.id] != nil }) {
                        heading("프로젝트", "project", add: !model.archived)
                        if filtering || !folded.contains("project") {
                            ForEach(model.folders) { f in
                                if (!filtering && !model.archived) || groups[f.id] != nil {
                                    folderRow(f, groups[f.id] ?? [])
                                }
                            }
                        }
                    }
                    if !general.isEmpty {
                        heading(model.archived ? "보관한 작업" : "최근 작업", "recent")
                        if filtering || !folded.contains("recent") { ForEach(general) { row($0) } }
                    }
                    if visible.isEmpty && filtering && matches.isEmpty && found.isEmpty && !searchBusy {
                        Text("검색 결과 없음").foregroundStyle(.secondary).padding(10)
                    }
                    }
                }
                .padding(.bottom, 14)
                .padding(.trailing, track)
            }
            .scrollIndicators(.automatic)
            .padding(.trailing, -inset)
            Divider().padding(.horizontal, 6).padding(.vertical, 7)
            UsageButton(store: store, compact: false)
            Divider().padding(.horizontal, 6).padding(.vertical, 6)
            HStack(spacing: 4) {
            SidebarItem(
                title: model.archived ? "전체 작업으로 돌아가기" : "보관함", symbol: model.archived ? "arrow.left" : "archivebox",
                active: model.archived,
                action: {
                    if model.archived {
                        model.fresh()
                    } else {
                        model.fresh()
                        model.archived = true
                    }
                })
                if !model.trash.isEmpty {
                    Menu {
                        ForEach(model.trash) { item in
                            Button(String(item.title.prefix(48)) + (model.trash.filter { $0.title == item.title }.count > 1 ? " · " + String(item.id.suffix(6)) : "")) {
                                model.changeTrash(item.id, store: store)
                            }
                        }
                        Divider()
                        Button("휴지통 비우기",role:.destructive) { model.emptyTrash(store:store) }
                    } label: {
                        Image(systemName: "trash").frame(width: 26, height: 26)
                    }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().disabled(model.sending)
                        .help("휴지통에서 작업 복원").accessibilityLabel("휴지통")
                }
            }
        }.padding(.horizontal, inset).padding(.top, 42).padding(.bottom, 10).background(SideMaterial())
    }
    private func message(_ t: Turn, deferWebView: Bool) -> some View {
        let c = model.byID[t.id]
        let active = c?.isActive == true && t.approval == nil
        let running = active && c?.status == "running"
        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Spacer(minLength: 44)
                VStack(alignment: .trailing, spacing: 6) {
                    ForEach(Array(t.attachments.enumerated()), id: \.offset) { _, name in
                        Label(name, systemImage: "paperclip").font(.caption).foregroundStyle(.secondary)
                    }
                    Text(t.request).contextMenu {
                        if let job = model.byID[t.id] {
                            if job.finished { Button("여기서 분기") { derive(job, branch: true) } }
                            Button("요청 복제") { derive(job, branch: false) }
                        }
                    }.lineLimit(nil).textSelection(.enabled).lineSpacing(4).fixedSize(
                        horizontal: false, vertical: true)
                }.padding(.horizontal, 15).padding(.vertical, 11).background(
                    LinearGradient(colors: [Look.accent.opacity(0.15), Look.glow.opacity(0.09)], startPoint: .topLeading, endPoint: .bottomTrailing),
                    in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(Look.accent.opacity(0.16)))
            }
            HStack(spacing: 8) {
                RelayGlyph(working: running).frame(width:16,height:16).accessibilityHidden(true)
                Text(Endpoint.name).font(.system(size: 13, weight: .semibold))
                if let c {
                    Text(Date(timeIntervalSince1970: c.time), format: .dateTime.month().day().hour().minute()).font(
                        .caption
                    ).foregroundStyle(.secondary)
                    Spacer(minLength: 4)
                    if !c.finished, let raw = t.permission, let mode = PermissionMode(rawValue:raw), mode != .manual {
                        Menu {
                            Button("다음 요청부터 수동으로 전환") { model.mutate("revoke",thread:t.id) }
                        } label: {
                            Label(mode.label,systemImage:mode.icon).font(.caption)
                        }.menuStyle(.borderlessButton).fixedSize().help("이번 작업의 자동 허용 중지")
                    }
                    Button {
                        inspecting = c.job
                    } label: {
                        HStack(spacing: 5) {
                            if active && c.status == "queued" && store.errors["jobs"] == nil {
                                JobActivityRing(queued: true).frame(width: 14, height: 14)
                            } else if active {
                                Image(systemName: "clock").frame(width: 14, height: 14)
                            }
                            Text(tr(t.approval == nil ? c.label : "작업 상세")).lineLimit(1)
                            Image(systemName: "chevron.right").font(.system(size: 10))
                        }
                    }.buttonStyle(.plain).font(.system(size: 12, weight: .medium)).foregroundStyle(
                        Color.secondary
                    ).help("단계별 기록과 승인 요청 보기")
                }
            }
            if let instructions = t.steering, !instructions.isEmpty {
                ForEach(instructions.indices, id: \.self) { i in
                    Label(instructions[i], systemImage: "arrow.turn.down.right").font(.callout).textSelection(
                        .enabled)
                }
            }
            if active && c?.id == model.current?.id {
                Button {
                    if preview.visible && preview.current.liveRun == t.id { preview.hide() }
                    else { preview.workspace(t.id) }
                } label: {
                    RunProgress(phase: c?.phase, provider: c?.provider, start: c.map { Date(timeIntervalSince1970: $0.time) },
                                events: t.events ?? [], waiting: !running,
                                open: preview.visible && preview.current.liveRun == t.id)
                }.buttonStyle(.plain).help("작업 현황")
            } else if let events = t.events, !events.isEmpty {
                ActivityList(
                    events: events,
                    current: c?.isActive == true
                        ? [c?.phase, c?.provider].compactMap { $0 }.joined(separator: " · ") : nil)
            }
            if t.approval == nil, let names = t.requestedTools, !names.isEmpty {
                Button { AppPreferences.shared.show(run:t.id) } label: {
                    Label(tr("AI 제안") + " · " + names.joined(separator:", "), systemImage:"shippingbox")
                        .lineLimit(1).truncationMode(.tail)
                }.buttonStyle(.plain).foregroundStyle(Look.accent).font(.callout)
            }
            if let parent = t.parent, let i = model.turns.firstIndex(where: { $0.id == parent }),
                i + 1 < model.turns.count, model.turns[i + 1].id != t.id
            {
                Label(tr("이전 작업에서 분기 · ") + String(parent.suffix(6)), systemImage: "arrow.triangle.branch").font(.caption)
                    .foregroundStyle(.secondary)
            }
            if running {
                LiveAnswer(turn: t, board: preview, model:model, deferWebView: deferWebView).id(t.id)
            } else if !t.answer.isEmpty {
                AnswerBody(text: t.answer, board: preview, deferWebView: deferWebView).equatable()
                if t.approval == nil {
                    HStack(spacing: 8) {
                        CopyResponse(text: t.answer)
                        Button { aside = t } label: {
                            Image(systemName: "bubble.left.and.text.bubble.right").frame(width: 24, height: 24)
                        }.buttonStyle(.plain).foregroundStyle(.secondary)
                            .help("별도 질문 및 문맥").accessibilityLabel("별도 질문 및 문맥")
                        if let sites = t.webSources, !sites.isEmpty {
                            ResearchButton(sources: sites, board: preview)
                        }
                        if let refs = t.citations, !refs.isEmpty {
                            Menu {
                                ForEach(refs, id: \.self) { ref in
                                    Button(ref) { preview.evidence(t.id, ref) }
                                }
                            } label: {
                                Label("근거 자료", systemImage: "text.book.closed").font(.caption)
                            }.menuStyle(.borderlessButton).fixedSize()
                        }
                        if let c, c.finished, t.files.isEmpty {
                            Button {
                                derive(c, branch: true, regenerate: true)
                            } label: {
                                Image(systemName: "arrow.clockwise").frame(width: 24, height: 24)
                            }.buttonStyle(.plain).foregroundStyle(.secondary)
                                .help("새 분기에서 다시 답변").accessibilityLabel("새 분기에서 다시 답변")
                        }
                    }
                }
            } else if let c, active, t.events?.isEmpty != false {
                Text([c.phase, c.provider].compactMap { $0 }.joined(separator: " · ")).foregroundStyle(.secondary)
            }
            if !t.files.isEmpty {
                ResultFiles(
                    runID: t.id, files: t.files, preview: { preview.openVersion(t.id, $0, turns: model.turns) },
                    wholeProject: t.wholeProject == true
                )
                .frame(maxWidth: 500, alignment: .leading).padding(.top, 3)
            }
            if let request = t.approval {
                PermissionCard(id:t.id, request:request) {
                    store.refreshAfterChange()
                    Task { await model.refresh() }
                }.id(request.nonce)
            }
            // Keep Resume out of the old Stop hit area when a status refresh arrives.
            if let c, c.id == model.current?.id, !c.finished, c.resumable == true,
               let attempt = c.attemptID, t.approval == nil {
                Button {
                    model.mutate("resumeRun", thread: c.id, name: attempt)
                } label: {
                    Label("이어서 실행", systemImage: "play.fill")
                }.controlSize(.small).disabled(model.sending)
            }
            if t.approval == nil, let check = t.check {
                Text(tr(check)).font(.callout).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
            }
            if let c, c.id == model.current?.id, model.turns.last?.id == t.id,
               c.status == "needs_user", c.finished, !c.archived, c.label != "승인 완료",
               t.approval == nil, t.issue == "사용자 결정 또는 환경 확인 필요" {
                ResultDecision(model: model, item: model.draft, store: store, job: c,
                               blocked: t.check == "검증 환경 확인 필요" ? true : nil).id(t.id)
            } else if let issue = t.issue, issue != "사용자 결정 또는 환경 확인 필요" || (c?.label != "승인 완료" && model.turns.last?.id == t.id) {
                Label(tr(issue), systemImage: "exclamationmark.circle")
                    .font(.callout).foregroundStyle(.orange).fixedSize(horizontal: false, vertical: true)
            }
            if let c, c.id == model.current?.id, t.approval == nil, ConversationState.mark(c.status) == .failed {
                HStack(spacing: 10) {
                    Button { derive(c, branch: false) } label: { Label("새 작업으로 다시 시도", systemImage: "arrow.clockwise") }
                    let used = c.solo?.provider ?? c.provider
                    let others = solo.providers.filter { $0 != used }
                    if !others.isEmpty {
                        Menu("다른 AI로 다시 시도") {
                            ForEach(others, id: \.self) { key in
                                Button(SoloChoice.label(key)) { derive(c, branch: false, using: solo.initial(key)) }
                            }
                        }.fixedSize()
                    }
                }.controlSize(.small).disabled(model.sending)
                    .help("요청을 새 초안으로 옮깁니다. 내용을 확인한 뒤 보내세요.")
                    .task { await solo.load() }
            }
        }.font(.system(size: 14)).padding(.vertical, 16).id(t.id)
    }
    @PanelState private var followEnd = true
    private var conversation: some View {
        let recent = Set(model.turns.suffix(4).map(\.id))
        return GeometryReader { viewport in
            ScrollViewReader { scroll in
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        if model.loadingThread && model.turns.isEmpty {
                            ProgressView().controlSize(.small).frame(maxWidth: .infinity).padding(.top, 28)
                        }
                        ForEach(model.turns) { turn in
                            message(turn, deferWebView: !recent.contains(turn.id))
                        }
                        Color.clear.frame(height: 1).id("end")
                            .onGeometryChange(for: Bool.self) { geometry in
                                guard let viewport = geometry.bounds(of: .scrollView) else { return false }
                                return viewport.insetBy(dx: 0, dy: -16).intersects(CGRect(origin: .zero, size: geometry.size))
                            } action: { followEnd = $0 }
                    }.frame(minHeight: viewport.size.height, alignment: .top)
                    .background(TranscriptScrollSurface()).frame(maxWidth: 688).padding(.horizontal, preview.visible ? 16 : 28).frame(maxWidth: .infinity)
                }.defaultScrollAnchor(.bottom).onAppear {
                    followEnd = true
                }.onChange(of: model.turns.last?.id, initial: true) { previous, _ in
                    guard searchTarget == nil, previous == nil || followEnd, !model.turns.isEmpty else { return }
                    DispatchQueue.main.async { if searchTarget == nil && (previous == nil || followEnd) {scroll.scrollTo("end",anchor:.bottom)} }
                }.onChange(of: model.turns.map(\.id) + [searchTarget ?? ""], initial:true) { _, _ in
                    if let id = searchTarget, model.turns.contains(where:{ $0.id == id }) {
                        DispatchQueue.main.async { scroll.scrollTo(id, anchor:.top); searchTarget = nil }
                    }
                }
            }
        }
    }
    private var toolbar: some View {
        HStack(spacing: 7) {
            if let j = model.current {
                if left && !j.folder.isEmpty {
                    let folder = model.folderName(j.folder)
                    let width = ceil(
                        (folder as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: 13)]).width)
                    Text(folder).font(.system(size: 13)).foregroundStyle(.secondary).lineLimit(1).truncationMode(
                        .middle
                    )
                    .frame(width: min(118, width + 2), alignment: .leading).help(folder)
                    Image(systemName: "chevron.right").font(.caption2).foregroundStyle(.tertiary)
                }
                Text(j.title).fontWeight(.medium).lineLimit(1).help(j.title).layoutPriority(1).contentShape(
                    Rectangle()
                ).contextMenu { actions(j) }
            }
            Spacer(minLength: 0)
            if left, let folder = model.folders.first(where: { $0.id == model.folder }) {
                Button {
                    settings = folder
                } label: {
                    Image(systemName: "slider.horizontal.3").frame(width: 24, height: 26)
                }.named("프로젝트 지침, 자료 및 기억")
            }
            if let run = model.current?.id, let item = comparisons.items.first(where: { $0.entries.contains { $0.run == run } }) {
                Button { model.comparing = .init(id: item.id) } label: {
                    Image(systemName: "rectangle.split.3x1").frame(width: 24, height: 26)
                }.named("답변 비교 보기")
            }
            if !left { UsageButton(store: store, compact: true) }
            if !preview.visible {
                Button {
                    Task { await model.refresh() }
                } label: {
                    ZStack {
                        if model.loading {
                            ProgressView().controlSize(.small)
                        } else {
                            Image(systemName: "arrow.clockwise")
                        }
                    }.frame(width: 23, height: 24)
                }.disabled(model.loading).keyboardShortcut("r").help("새로고침")
            }
            if !preview.visible {
                Button {
                    preview.visible = true
                } label: {
                    Image(systemName: "sidebar.right").font(.system(size: 16)).frame(width: 26, height: 28)
                }.named("미리보기 열기 (⌥⌘P)")
            }
        }.buttonStyle(.plain).foregroundStyle(.primary).padding(.leading, left ? 20 : 122).padding(.trailing, 14)
            .frame(height: 42)
    }
    @PanelState private var low = false
    /// The newest run of the open conversation, once an AI took part.
    private var networkTurn: Turn? {
        guard model.selected != nil, let turn = model.turns.last,
              AgentGraph.running(model.byID[turn.id], turn: turn),
              !AgentTrace.lanes(turn.events ?? []).isEmpty else { return nil }
        return turn
    }
    private var bodyPane: some View {
        VStack(spacing: 0) {
            toolbar.disabled(model.sending)
            if !model.syncError.isEmpty {
                HStack {
                    Label(tr(model.syncError), systemImage: "exclamationmark.circle")
                    Spacer()
                    #if !LOCAL_ONLY
                    if model.syncError == Endpoint.authIssue {
                        Button(store.authenticating ? "인증 대기 중" : "터미널에서 인증") {
                            store.authenticateSSH(issue: model.syncError) {
                                Task { await model.refresh() }
                            }
                        }.disabled(store.authenticating)
                    } else {
                        Button("다시 시도") { Task { await model.refresh() } }.disabled(model.loading)
                    }
                    #else
                    Button("다시 시도") { Task { await model.refresh() } }.disabled(model.loading)
                    #endif
                }.padding(.horizontal, 22).font(.callout).foregroundStyle(.orange)
            } else if !model.error.isEmpty {
                HStack {
                    Label(tr(model.error), systemImage: "exclamationmark.circle")
                    Spacer()
                    Button { model.error = "" } label: { Image(systemName: "xmark") }
                        .buttonStyle(.plain).accessibilityLabel("닫기")
                }.padding(.horizontal, 22).font(.callout).foregroundStyle(.orange)
            }
            if model.skipped > 0 {
                Text("일부 작업을 읽지 못했습니다 (\(model.skipped)건)").font(.caption).foregroundStyle(.orange)
            }
            if model.selected == nil && model.archived {
                Spacer()
                Label("보관함", systemImage: "archivebox").font(.title2)
                Text(model.visible.isEmpty ? "보관한 작업이 없습니다" : "왼쪽에서 보관한 작업을 선택하세요").foregroundStyle(.secondary)
                    .padding(.top, 8)
                Spacer()
            } else if model.selected == nil {
                Spacer()
                VStack(spacing: 12) {
                    if model.folder.isEmpty {
                        Text("어떤 작업을 맡길까요?").font(.system(size: 28, weight: .semibold)).foregroundStyle(
                            LinearGradient(colors: [.primary, Look.accent], startPoint: .leading, endPoint: .trailing)
                        ).modifier(Entrance())
                    }
                    Menu {
                        Button("일반") { model.changeFolder("") }
                        ForEach(model.folders) { f in Button(f.name) { model.changeFolder(f.id) } }
                        Divider()
                        Button("새 프로젝트…") { nameDialog("create", "새 프로젝트") }
                    } label: {
                        HStack(spacing: 9) {
                            Image(systemName: "folder").font(.system(size: model.folder.isEmpty ? 13 : 21))
                            Text(verbatim: model.folder.isEmpty ? tr("프로젝트 선택") : tr(model.folderName(model.folder)))
                                .font(
                                    .system(
                                        size: model.folder.isEmpty ? 13 : 24,
                                        weight: model.folder.isEmpty ? .medium : .semibold)
                                )
                                .lineLimit(1).truncationMode(.middle)
                            Image(systemName: "chevron.down").font(
                                .system(size: model.folder.isEmpty ? 10 : 13, weight: .medium)
                            ).foregroundStyle(.secondary)
                        }.padding(.vertical, 4).contentShape(Rectangle())
                    }.menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
                        .foregroundStyle(model.folder.isEmpty ? Color.secondary : Color.primary)
                        .help(model.folder.isEmpty ? tr("프로젝트 선택") : tr(model.folderName(model.folder)))
                }.padding(.horizontal, 28).padding(.bottom, 15)
            } else {
                Divider()
                // The work panel on the right already has this picture.
                if let turn = networkTurn, preview.current.liveRun != turn.id || !preview.visible {
                    let job = model.byID[turn.id]
                    NetworkStage(graph: AgentGraph(run: job, turn: turn), events: turn.events ?? [], low: low).id(turn.id)
                }
                conversation.id(model.selected)
            }
            if model.selected != nil || !model.archived {
                ComposeView(store: store, model: model, draft: model.draft, previewFile: { preview.file($0) }).id(
                    model.draftKey
                ).frame(maxWidth: 688).padding(.horizontal, preview.visible ? 16 : 28)
            }
            if model.selected == nil && !model.archived {
                StarterRequests(draft: model.draft)
                Spacer()
                Spacer().frame(height: 44)
            }
        }.frame(maxWidth: .infinity, maxHeight: .infinity)
            .background {
                if let turn = networkTurn, preview.current.liveRun != turn.id || !preview.visible {
                    NetworkBackdrop(graph: AgentGraph(run: model.byID[turn.id], turn: turn)).id(turn.id)
                }
            }
            .background(WindowCanvas())
            .onGeometryChange(for: Bool.self) { $0.size.height < 640 } action: { low = $0 }
    }
    var body: some View {
        GeometryReader { geo in
            let limit = min(344, geo.size.width - 504)
            HStack(spacing: 0) {
                if left {
                    side.frame(width: min(sideWidth, limit)).disabled(model.sending)
                    StudioDivider(width: $sideWidth, limit: limit).zIndex(2)
                }
                if !preview.expanded { bodyPane.layoutPriority(1).clipped() }
                if preview.visible {
                    let w = geo.size.width
                    let right = min(w - 381, max(340, (w * ratio).rounded()))
                    if !preview.expanded {
                        Divider().overlay {
                            Color.clear.frame(width: 9).contentShape(Rectangle())
                                .onHover { if $0 { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() } }
                                .onTapGesture(count: 2) { ratio = 0.49 }
                                .gesture(
                                    DragGesture(minimumDistance: 1, coordinateSpace: .global).onChanged { d in
                                        let v = initialRatio ?? right / w
                                        initialRatio = v
                                        ratio = min((w - 381) / w, max(340 / w, v - d.translation.width / w))
                                    }.onEnded { _ in initialRatio = nil })
                        }.zIndex(2)
                    }
                    PreviewPane(
                        board: preview, model: model, sending: model.sending || model.draft.pending != nil,
                        allowAttachments: true
                    ) { note, file in
                        if model.archived && model.current == nil { model.fresh() }
                        let draft = model.draft
                        guard draft.pending == nil && !model.sending else {
                            model.error = "대기를 취소한 후 다시 시도하세요."
                            return
                        }
                        if let file, !draft.files.contains(file) {
                            if draft.files.count < 64 {
                                draft.files.append(file)
                            } else {
                                model.error = "첨부 한도 64개에 도달해 의견만 추가했습니다."
                            }
                        }
                        if let version = preview.current.version { draft.reference = version.ref }
                        draft.text += (draft.text.isEmpty ? "" : "\n\n") + note
                        preview.expanded = false
                    }.frame(width: preview.expanded ? w : right).clipped()
                        .environment(\.quickQuestion, QuickQuestion(profile: model.draft.profile, solo: model.draft.solo))
                }
            }.frame(width: geo.size.width, height: geo.size.height)
        }.ignoresSafeArea().tint(Look.accent)
            .background {
                SwiftUI.Group {
                    Button("새 작업") { model.fresh() }.keyboardShortcut("n")
                    Button("사이드바") { toggleSide() }.keyboardShortcut("s", modifiers: [.control, .command])
                    Button("미리보기") { if preview.visible { preview.hide() } else { preview.visible = true } }
                        .keyboardShortcut("p", modifiers: [.option, .command])
                    Button("검색") {
                        preview.hide()
                        sidebar = true
                        DispatchQueue.main.async { searching = true }
                    }.keyboardShortcut("f")
                    Button("프로젝트 만들기") { nameDialog("create", "새 프로젝트") }.keyboardShortcut(
                        "n", modifiers: [.command, .shift])
                }.opacity(0).accessibilityHidden(true).disabled(model.sending)
            }
            .onReceive(NotificationCenter.default.publisher(for: NSWindow.willCloseNotification)) { note in
                if (note.object as? NSWindow) === Composer.shared.window { preview.stopEmulators() }
            }
            .onReceive(NotificationCenter.default.publisher(for: .init("LidRelay.openAPK"))) { note in
                if let url = note.object as? URL { preview.openAPK(url) }
            }
            .onReceive(NotificationCenter.default.publisher(for: .init("LidRelay.toggleSidebar"))) { _ in
                toggleSide()
            }
            .onChange(of: model.turns.last) { old, new in
                guard let old, let new, old.id == new.id,
                    !old.files.contains(where: { $0.key == "app-debug.apk" }),
                    let index = new.files.firstIndex(where: { $0.key == "app-debug.apk" }),
                    !preview.visible || preview.current.liveRun == new.id
                else { return }
                preview.openVersion(new.id, index, turns: model.turns)
            }
            .onChange(of: model.selected) { _, id in
                preview.feed.clear()
                preview.closeResults()
                if let id, let j = model.jobs.first(where: { $0.thread == id }) {
                    folded.remove(j.pinned ? "pin" : j.folder.isEmpty ? "recent" : "project")
                }
                if let id, let j = model.jobs.first(where: { $0.thread == id }),
                    model.visible.filter({ $0.folder == j.folder && !$0.pinned }).dropFirst(5).contains(where: {
                        $0.thread == id
                    })
                {
                    expanded.insert(j.folder)
                }
            }
            .sheet(item: $aside) { turn in
                SideDiscussion(turn: turn, query: QuickQuestion(profile: model.draft.profile, solo: model.draft.solo))
                    .onDisappear { Task { await model.refresh(quiet: true) } }
            }
            .sheet(item: $settings) { ProjectSpace(folder: $0) }
            .sheet(item: $model.scheduling) { ScheduleSheet(model: model, start: $0.rule) }
            .sheet(item: $model.comparing) { CompareSheet(id: $0.id, model: model, board: preview) }
            .sheet(item: $edit) { item in
                RenameSheet(item: item) { name in
                    model.mutate(item.action, folder: item.key, thread: item.thread, name: name)
                }
            }
            .onReceive(NotificationCenter.default.publisher(for:NSMenu.didBeginTrackingNotification)) { event in
                guard let menu = event.object as? NSMenu else { return }
                let title = menu.item(withTitle:tr("작업 상세")) != nil ? tr("삭제") : tr("휴지통 비우기")
                guard let item = menu.item(withTitle:title), item == menu.items.last, item.isEnabled else { return }
                item.attributedTitle = NSAttributedString(string:title,attributes:[.foregroundColor:NSColor.systemRed,.font:NSFont.menuFont(ofSize:0)])
            }
            .sheet(item: $inspecting) { j in
                DetailScreen(
                    job: j, back: { inspecting = nil },
                    changed: { action, child in
                        inspecting = nil
                        if ["archive", "approve", "restore"].contains(action) && model.current?.id == j.id {
                            model.fresh()
                        }
                        store.refreshAfterChange()
                        Task { await model.refresh(show: child) }
                    }
                ).frame(width: 410, height: 570)
            }
            .onReceive(NotificationCenter.default.publisher(for: NSWindow.willCloseNotification)) { _ in
                model.flushDrafts()
            }
            .onReceive(NotificationCenter.default.publisher(for: NSWindow.didBecomeKeyNotification)) { note in
                if (note.object as? NSWindow)?.title == Endpoint.name { Task { await model.poll() } }
            }
            .onChange(of: store.last["jobs"]) { _, _ in
                Task { await model.poll() }
            }
            .task {
                var lastCheck = ContinuousClock.now
                while !Task.isCancelled {
                    do { try await Task.sleep(for: .seconds(3)) } catch { return }
                    // Also detect a worker killed without a final checkpoint.
                    if model.running && (!RelaySession.shared.live || lastCheck.duration(to: .now) >= .seconds(15)) {
                        await model.poll()
                        lastCheck = .now
                    }
                }
            }
    }
}
private struct RenameSheet: View {
    let item: LibraryEdit, save: (String) -> Void
    @Environment(\.dismiss) var dismiss
    @PanelState private var name = ""
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(item.heading).font(.headline)
            TextField("이름", text: $name).textFieldStyle(.roundedBorder)
            HStack {
                Spacer()
                Button("취소") { dismiss() }.keyboardShortcut(.cancelAction)
                Button(item.action == "create" ? "만들기" : "저장") {
                    save(name)
                    dismiss()
                }.keyboardShortcut(.defaultAction)
                    .disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || name.count > 48)
            }
        }.padding(22).frame(width: 340).onAppear { name = item.name }
    }
}


struct SideDiscussion: View {
    let turn: Turn
    let query: QuickQuestion
    @Environment(\.dismiss) private var dismiss
    @PanelState private var contextVisible = false
    @PanelState private var rating = ""
    @PanelState private var saving = false
    private func rate(_ value: String) {
        saving = true
        let vote = rating == value ? "clear" : value
        Task {
            defer { saving = false }
            do {
                _ = try await libraryCall(["action":"rate","run":turn.id,"vote":vote])
                rating = vote == "clear" ? "" : vote
                failure = false
            } catch { failure = true }
        }
    }
    @PanelState private var history: [String] = []
    @PanelState private var input = ""
    @PanelState private var failure = false
    @PanelState private var job: Task<Void, Never>?
    private var excerpt: String {
        let origin = String(turn.request.prefix(850)) + "\n\n" + String(turn.answer.prefix(3500))
        let recent = String(history.suffix(6).joined(separator: "\n\n").suffix(2100))
        return String(decoding: (origin + "\n\n" + recent).utf8.prefix(23996), as: UTF8.self)
    }
    private func send() {
        guard job == nil, !input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        var request = query
        request.context = excerpt
        request.text = input
        failure = false
        job = Task {
            defer { job = nil }
            do {
                let answer = try await request.answer()
                guard !Task.isCancelled else { return }
                history += [request.text, answer]
                input = ""
            } catch { failure = !Task.isCancelled }
        }
    }
    var body: some View {
        VStack(spacing: 12) {
            HStack {
                Picker("보기", selection: $contextVisible) {
                    Text("별도 질문").tag(false)
                    Text("문맥").tag(true)
                }.pickerStyle(.segmented).labelsHidden().fixedSize()
                Spacer()
                ForEach(["up","down"],id:\.self) { vote in
                    let label = vote == "up" ? String(localized:"유용한 답변") : String(localized:"아쉬운 답변")
                    Button { rate(vote) } label: {
                        Image(systemName: (vote == "up" ? "hand.thumbsup" : "hand.thumbsdown") + (rating == vote ? ".fill" : "")).frame(width:22,height:22)
                    }.buttonStyle(.plain).disabled(saving).help(label).accessibilityLabel(label)
                }
                Button("닫기") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            Divider()
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    if contextVisible {
                        if let tokens = turn.tokens, tokens > 0 {
                            LabeledContent("원본 작업 토큰", value: tokens.formatted())
                        }
                        if !turn.attachments.isEmpty {
                            Text("원본 첨부").bold()
                            Text(verbatim: turn.attachments.joined(separator: "\n"))
                        }
                        if let matches = turn.matches, !matches.isEmpty {
                            Text("검색된 구절").bold()
                            Text(verbatim: matches.map { "@\($0.id):L\($0.line)" }.joined(separator: " · "))
                        }
                        Text("다음 질문에 포함할 문맥").bold()
                        Text(verbatim: excerpt)
                    } else {
                        Text(verbatim: turn.answer).lineLimit(3).foregroundStyle(.secondary)
                        ForEach(history.indices, id: \.self) { i in
                            Divider()
                            Text(verbatim: history[i]).fontWeight(i.isMultiple(of: 2) ? .semibold : .regular)
                        }
                    }
                }.frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled).padding(.trailing, 12)
            }.defaultScrollAnchor(contextVisible || history.isEmpty ? .top : .bottom)
                .id(contextVisible ? -1 : history.count)
            if !contextVisible {
                if failure { Text("응답을 받지 못했습니다").foregroundStyle(.orange) }
                HStack {
                    TextField("이 답변에 관해 질문", text: $input, axis: .vertical)
                        .lineLimit(1...4).disabled(job != nil).onSubmit(send)
                    if let job {
                        ProgressView().controlSize(.small)
                        Button("중지") { job.cancel() }
                    } else {
                        Button("보내기", action: send).disabled(input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                }
            }
        }.padding(18).frame(width: 530, height: 420)
            .onAppear { rating = turn.rating == 1 ? "up" : turn.rating == -1 ? "down" : "" }
            .onDisappear { job?.cancel() }
    }
}

extension Studio {
    func canDecide(_ id: String) -> Bool {
        guard let c = current, c.id == id, c.thread == selected, c.finished, !c.archived,
              c.status == "needs_user", c.label != "승인 완료",
              let t = turns.last, t.id == id, t.approval == nil,
              t.issue == "사용자 결정 또는 환경 확인 필요",
              !loadingThread, !sending, syncError.isEmpty, queue.isEmpty else { return false }
        return true
    }

    func beginContinuation(_ id: String, item: Draft, retry: Bool) -> Bool {
        guard canDecide(id), item === draft, item.text.isEmpty, !item.hasContent,
              item.pending == nil, item.comparing == nil, !item.stopped, item.invalid.isEmpty,
              retry || turns.last?.check != "검증 환경 확인 필요" else { return false }
        if let choice = item.solo, SoloCatalog.shared.known && !SoloCatalog.shared.supports(choice) {
            error = tr("선택한 모델을 사용할 수 없습니다. 모델 목록을 새로고침하세요.")
            return false
        }
        item.text = retry ? tr("실행 환경과 검증 조건을 다시 확인하고 가능한 작업을 이어서 진행해 주세요.")
            : tr("제안한 다음 단계를 승인합니다. 검증 조건을 유지하고 필요한 실행 권한은 별도로 요청하세요.")
        item.permission = .manual
        item.parent = id
        item.folder = folder.isEmpty ? nil : folder
        item.waitFor = nil
        item.options = item.solo.map { choice in
            var config = WorkOptions()
            config.solo = choice
            return config
        }
        item.pending = UUID().uuidString.lowercased().replacingOccurrences(of: "-", with: "")
        guard item.save() else { item.pending = nil; return false }
        sending = true
        return true
    }
}

struct ResultDecision: View {
    @ObservedObject var model: Studio
    @ObservedObject var item: Studio.Draft
    let store: Store
    let job: Conversation
    @PanelState var blocked: Bool?
    @PanelState private var confirming = false

    var body: some View {
        HStack(spacing: 10) {
            Button("결과 승인") { confirming = true }
                .buttonStyle(.borderedProminent)
                #if ENVIRONMENT_CONTRACT
                .measureControl("approve")
                #endif
                .alert("결과를 승인하고 보관할까요?", isPresented: $confirming) {
                    Button("취소", role: .cancel) {}
                    Button("승인 후 보관") {
                        guard model.canDecide(job.id), model.current == job else { return }
                        model.archive(job, store: store, approve: true)
                    }
                } message: {
                    Text("추가 실행 없이 보관합니다. 검증 기록은 그대로 유지됩니다.")
                }
            if item.hasContent || !item.text.isEmpty {
                Text("작성 중인 요청이 있습니다.").foregroundStyle(.secondary)
            } else if let blocked {
                Button(blocked ? "환경 다시 확인" : "승인하고 계속") {
                    guard model.current == job, model.beginContinuation(job.id, item: item, retry: blocked) else { return }
                    Task {
                        defer { model.sending = false }
                        if let child = await model.deliver(item, probe: false) {
                            store.refreshAfterChange()
                            await model.refresh(show: child.isEmpty ? nil : child)
                        }
                    }
                }.help("이 대화에서 AI 작업을 한 번 더 실행합니다.")
                #if ENVIRONMENT_CONTRACT
                .measureControl("continue")
                #endif
            }
        }
        .controlSize(.regular)
        .task(id: model.syncError) {
            // Legacy runners share one issue title for blocked checks and user decisions.
            guard blocked == nil, model.syncError.isEmpty else { return }
            let id = job.id
            let (detail, _) = await Task.detached { readDetail(id) }.value
            guard !Task.isCancelled, let detail, detail.finished == true,
                  detail.approvedAt == nil, detail.archived != true, detail.approval == nil,
                  detail.child == nil else { return }
            blocked = !detail.reason.hasSuffix("작업을 계속하려면 사용자 결정이 필요합니다.")
        }
        .disabled(!model.canDecide(job.id) || item.pending != nil || item.comparing != nil)
    }
}
