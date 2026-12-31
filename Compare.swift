import SwiftUI

/// One request answered by several AIs, each in its own conversation.
struct AnswerSet: Codable, Equatable, Identifiable {
    struct Entry: Codable, Equatable, Identifiable {
        /// The receipt key. A repeated check never starts a second job.
        let id: String
        let solo: SoloChoice
        var run: String? = nil
        var issue: String? = nil
        /// Older versions also set this after a non-cancelling lookup.
        var unsent: Bool? = nil
        /// Only a cancelled receipt proves that a late arrival will be refused.
        var refusalConfirmed: Bool? = nil
    }
    var id = UUID()
    let request: String
    let date: Date
    var entries: [Entry]

    /// Some AI may still have this request, or may still receive it.
    var unsettled: Bool { entries.contains { $0.run == nil && $0.refusalConfirmed != true } }

    static func key() -> String { UUID().uuidString.lowercased().replacingOccurrences(of: "-", with: "") }
}

/// Which conversations belong together. Kept on this Mac, beside the drafts.
@MainActor final class Comparisons: ObservableObject {
    static let limit = 40
    static let shared = Comparisons(DraftShelf.root.deletingLastPathComponent().appendingPathComponent("Comparisons.json"))
    @Published private(set) var items: [AnswerSet] = []
    private let url: URL
    /// An unreadable file is never overwritten.
    private(set) var damaged = false

    init(_ url: URL) {
        self.url = url
        reload()
    }

    /// The file can disappear or be replaced while an interrupted draft is open.
    /// Never write during this check, even when decoding fails.
    func reload() {
        let saved: [AnswerSet]
        let unreadable: Bool
        do {
            let data = try Data(contentsOf: url)
            saved = try JSONDecoder().decode([AnswerSet].self, from: data)
            unreadable = false
        } catch {
            saved = []
            let failure = error as NSError
            unreadable = !(failure.domain == NSCocoaErrorDomain && failure.code == NSFileReadNoSuchFileError)
        }
        let changed = damaged != unreadable
        damaged = unreadable
        if items != saved || changed { items = saved }
    }
    /// A stale cache must not overwrite an unreadable or externally replaced file.
    /// Keep the cached records intact when validation fails so a retry is possible.
    func matchesDisk() -> Bool {
        guard !damaged, let data = try? Data(contentsOf: url),
              let saved = try? JSONDecoder().decode([AnswerSet].self, from: data) else { return false }
        return saved == items
    }
    func holding(_ run: String) -> AnswerSet? { items.first { $0.entries.contains { $0.run == run } } }

    /// Returns false when the record could not be saved. Nothing may be sent then.
    @discardableResult func save(_ item: AnswerSet) -> Bool {
        guard !damaged else { return false }
        // Permit first creation, but never replace a changed or unreadable history.
        if items.isEmpty {
            do {
                let data = try Data(contentsOf: url)
                guard let saved = try? JSONDecoder().decode([AnswerSet].self, from: data), saved.isEmpty else { return false }
            } catch {
                let failure = error as NSError
                guard failure.domain == NSCocoaErrorDomain && failure.code == NSFileReadNoSuchFileError else { return false }
            }
        } else {
            guard matchesDisk() else { return false }
        }
        let place = items.firstIndex { $0.id == item.id }
        var next = items.filter { $0.id != item.id }
        next.insert(item, at: place ?? 0)
        if place == nil {
            // Older drafts have no backup receipt keys. Keep unsettled records beyond the limit.
            next = next.enumerated().filter { $0.offset < Self.limit || $0.element.unsettled }.map { $0.element }
        }
        do {
            try JSONEncoder().encode(next).write(to: url, options: .atomic)
            try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
            items = next
            return true
        } catch { return false }
    }
    /// Returns false when the record is still on disk.
    @discardableResult func remove(_ id: UUID) -> Bool {
        let next = items.filter { $0.id != id }
        guard matchesDisk() else { return false }
        guard (try? JSONEncoder().encode(next).write(to: url, options: .atomic)) != nil else { return false }
        try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
        items = next
        return true
    }
    @discardableResult func update(_ id: UUID, _ entry: String, run: String?, issue: String?, unsent: Bool? = nil) -> Bool {
        guard var item = items.first(where: { $0.id == id }), let i = item.entries.firstIndex(where: { $0.id == entry }) else { return false }
        if run == nil && (item.entries[i].run != nil || item.entries[i].refusalConfirmed == true) { return true }
        item.entries[i].run = run
        item.entries[i].issue = issue
        item.entries[i].unsent = unsent
        item.entries[i].refusalConfirmed = run == nil && unsent == true ? true : nil
        return save(item)
    }
}

extension Studio {
    /// A new task, or a finished conversation from which every AI gets its own branch.
    var canCompare: Bool {
        !sending && draft.pending == nil && draft.comparing == nil && draft.reference == nil && draft.forkID == nil && draft.invalid.isEmpty
            && (selected == nil || current?.finished == true)
            && (1...30000).contains(draft.text.trimmingCharacters(in: .whitespacesAndNewlines).utf8.count)
    }

    /// Sends the draft once to each AI, one after the other. Files are sent again for each.
    func compare(_ choices: [SoloChoice], in book: Comparisons? = nil) async -> UUID? {
        guard canCompare, choices.count > 1 else { return nil }
        let store = book ?? .shared
        let draft = draft
        let parent = current?.id
        let target = folder.isEmpty ? nil : folder
        let text = draft.text
        do { try draft.validate() } catch {
            draft.problem = error.localizedDescription
            return nil
        }
        let item = AnswerSet(request: text, date: Date(), entries: choices.map { .init(id: AnswerSet.key(), solo: $0) })
        guard store.save(item) else {
            draft.problem = tr("비교 기록을 저장할 수 없어 보내지 않았습니다.")
            return nil
        }
        // The comparison file may disappear independently of the draft after an interruption.
        guard draft.beginComparison(item.id, requestIDs: item.entries.map(\.id)) else {
            store.remove(item.id)
            return nil
        }
        sending = true
        defer { sending = false }
        var accepted = false
        for entry in item.entries {
            // Keep the draft and its receipt keys if the history changed during a send.
            guard store.matchesDisk() else { return item.id }
            var options = WorkOptions()
            options.solo = entry.solo
            options.fork = parent != nil
            do {
                let submission = Submission(
                    text: text, profile: draft.profile, format: "solo", autoResume: draft.resume,
                    files: try Submission.read(draft.files, stamps: draft.stamps), preview: false, folderID: target, parentID: parent,
                    requestID: entry.id, options: options)
                let post = post
                let reply = try await Task.detached { try post(submission, { _ in }) }.value
                guard store.update(item.id, entry.id, run: reply.id, issue: reply.id == nil ? reply.message : nil) else { return item.id }
                if reply.id != nil { accepted = true }
            } catch {
                guard store.update(item.id, entry.id, run: nil, issue: error.localizedDescription) else { return item.id }
            }
        }
        if !accepted {
            await recheck(item, in: store, final: true)
            // An earlier receipt may have been saved before a later lookup lost the file.
            // Keep the draft and its recovery keys until the history is readable again.
            guard store.matchesDisk(), let current = store.items.first(where: { $0.id == item.id }) else { return item.id }
            let entries = current.entries
            // A recovered job does not settle another request whose reply was lost.
            // Keep the draft and all receipt keys until every lookup is conclusive.
            guard !entries.isEmpty, !current.unsettled else { return item.id }
            accepted = entries.contains { $0.run != nil }
            // Free the draft only when it is certain that nobody has the request.
            if !accepted, entries.allSatisfy({ $0.refusalConfirmed == true }) {
                draft.releaseComparison(item.id)
            }
        }
        if accepted { draft.clear() }
        return item.id
    }

    /// A lost reply does not mean a lost request. Look it up, but never send it again.
    /// `final` also refuses a request that is still on its way, so that it cannot start later.
    /// Returns true when every request was found or refused.
    @discardableResult
    func recheck(_ item: AnswerSet, in book: Comparisons? = nil, final: Bool = false) async -> Bool {
        let store = book ?? .shared
        var settled = true
        for entry in (store.items.first { $0.id == item.id } ?? item).entries where entry.run == nil && entry.refusalConfirmed != true {
            let post = post
            let reply = try? await Task.detached {
                try post(Submission(text: "", profile: "balanced", format: "receipt", autoResume: false, files: [], preview: false,
                                    requestID: entry.id, cancel: final ? true : nil), { _ in })
            }.value
            // The file may have changed while waiting, including during a background sheet lookup.
            // Never let an incoming receipt overwrite a damaged file through update/save.
            guard store.matchesDisk() else { return false }
            // Another lookup may have found the job meanwhile. A slower reply must not forget it.
            let latest = store.items.first { $0.id == item.id }?.entries.first { $0.id == entry.id }
            guard let latest else { return false }
            if latest.run != nil { continue }
            if let id = reply?.id {
                guard store.update(item.id, entry.id, run: id, issue: nil) else { return false }
            } else if latest.refusalConfirmed == true {
                continue
            } else if reply?.state == "cancelled" {
                guard store.update(item.id, entry.id, run: nil, issue: latest.issue ?? "보내지 않았습니다.", unsent: true) else { return false }
            } else {
                settled = false
                // Not there yet. Without a refusal it can still arrive, so it does not count as unsent.
                if !final, reply?.state == "absent" {
                    guard store.update(item.id, entry.id, run: nil, issue: latest.issue ?? "보내지 않았습니다.") else { return false }
                }
            }
        }
        return settled
    }

    enum Removal { case removed, unsettled, unsaved, draftUnsaved }

    /// The same action is used by the editor and the restart contract tests.
    @discardableResult
    func continueComparison(_ id: UUID, draft item: Draft, in book: Comparisons? = nil) async -> Bool {
        guard !sending, item.beginComparisonCheck(id) else { return false }
        defer { item.endComparisonCheck() }
        let store = book ?? .shared
        let warning = tr("접수 여부를 확인하지 못했습니다. 실행 Mac에 연결한 뒤 다시 시도하세요.")
        // A cached record must never authorize an offline unlock after file loss.
        store.reload()
        if let record = store.items.first(where: { $0.id == id }) {
            // Preserve the existing explicit offline override when the record is still available.
            guard item.releaseComparison(id) else { return false }
            if item.problem == warning { item.problem = "" }
            await recheck(record, in: store, final: true)
            return true
        }
        if let keys = item.comparisonRequestIDs {
            let settled = await settleComparisonRequests(keys)
            guard item.comparing == id, item.comparisonRequestIDs == keys else { return false }
            guard settled else {
                item.problem = warning
                return false
            }
        }
        // A legacy draft without a record has no recoverable receipt keys.
        guard item.releaseComparison(id) else { return false }
        if item.problem == warning { item.problem = "" }
        return true
    }

    /// Settle every open request before deleting its record. Text and files always stay.
    /// `force` skips the check. The draft then stays locked until the person decides to go on.
    func removeComparison(_ id: UUID, in book: Comparisons? = nil, force: Bool = false) async -> Removal {
        let store = book ?? .shared
        guard store.matchesDisk() else { return .unsaved }
        // Switching conversations must not make an in-flight comparison removable.
        if sending && (draft.comparing == id || drafts.values.contains(where: { $0.comparing == id })) {
            return .unsettled
        }
        if !force {
            guard let item = store.items.first(where: { $0.id == id }) else { return .unsettled }
            // 16.3.0 also saved `unsent` after a plain lookup, so a saved value is no proof of a refusal.
            if item.unsettled {
                let settled = await recheck(item, in: store, final: true)
                // A storage failure takes priority over an inconclusive receipt.
                guard store.matchesDisk() else { return .unsaved }
                guard settled else { return .unsettled }
            }
        }
        guard store.remove(id) else { return .unsaved }
        if !force {
            var seen = Set<ObjectIdentifier>()
            var failed = false
            for item in [draft] + Array(drafts.values) where item.comparing == id {
                guard seen.insert(ObjectIdentifier(item)).inserted else { continue }
                if !item.releaseComparison(id) { failed = true }
            }
            if failed { return .draftUnsaved }
        }
        return .removed
    }
}

struct ComparePicker: View {
    /// Whether the list of installed AIs has arrived. An empty list says nothing before that.
    enum Listing {
        case loading, failed, ready
        init(known: Bool, failed: Bool, reading: Bool) {
            self = known ? .ready : failed && !reading ? .failed : .loading
        }
    }
    let providers: [String]
    private let initial: [String: SoloChoice]
    let choices: (String) -> [SoloChoice]
    let title: (SoloChoice) -> String
    let files: Int
    let listing: Listing
    let retry: () -> Void
    let cancel: () -> Void
    let send: ([SoloChoice]) -> Void
    @PanelState private var picked: [String: SoloChoice]
    @PanelState private var off = Set<String>()

    init(providers: [String], initial: [String: SoloChoice], choices: @escaping (String) -> [SoloChoice],
         title: @escaping (SoloChoice) -> String, files: Int, listing: Listing, retry: @escaping () -> Void,
         cancel: @escaping () -> Void, send: @escaping ([SoloChoice]) -> Void) {
        self.providers = providers
        self.initial = initial
        self.choices = choices
        self.title = title
        self.files = files
        self.listing = listing
        self.retry = retry
        self.cancel = cancel
        self.send = send
        _picked = PanelState(initialValue: initial)
    }
    static func selection(_ picked: SoloChoice?, initial: SoloChoice?, available: [SoloChoice]) -> SoloChoice? {
        if let picked, available.contains(picked) { return picked }
        if let initial, available.contains(initial) { return initial }
        return available.first
    }
    private func selection(for provider: String) -> SoloChoice? {
        Self.selection(picked[provider], initial: initial[provider], available: choices(provider))
    }
    private var chosen: [SoloChoice] {
        providers.filter { !off.contains($0) }.compactMap { selection(for: $0) }
    }
    private func key(_ c: SoloChoice) -> String { c.model + "\n" + c.effort }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("여러 AI 답변 비교").font(.headline)
            Text("같은 요청을 AI마다 따로 보내고 답변을 나란히 봅니다.").foregroundStyle(.secondary)
            VStack(spacing: 9) {
                ForEach(providers, id: \.self) { provider in
                    HStack(spacing: 10) {
                        Toggle(isOn: Binding(get: { !off.contains(provider) }, set: { if $0 { off.remove(provider) } else { off.insert(provider) } })) {
                            HStack(spacing: 6) {
                                BrandMark(key: provider == "ANTIGRAVITY" ? "GEMINI" : provider)
                                Text(SoloChoice.label(provider)).fontWeight(.medium)
                            }.frame(width: 90, alignment: .leading)
                        }
                        PipelinePopup(tr("모델"), Binding(get: { selection(for: provider).map(key) ?? "" }, set: { value in
                            if let next = choices(provider).first(where: { key($0) == value }) { picked[provider] = next }
                        }), choices(provider).map { (key($0), title($0)) }).frame(maxWidth: .infinity).disabled(off.contains(provider))
                    }
                }
            }
            switch listing {
            case .loading:
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text("목록을 불러오는 중").foregroundStyle(.secondary)
                }
            case .failed:
                HStack(spacing: 10) {
                    Text("실행기의 모델 목록을 확인할 수 없습니다.").foregroundStyle(.orange)
                    Button("다시 시도", action: retry)
                }
            case .ready:
                if providers.count < 2 { Text("비교하려면 AI CLI가 두 개 이상 필요합니다.").foregroundStyle(.orange) }
                Text(verbatim: String(format: tr("작업 %d개가 따로 실행되어 AI별 사용량이 듭니다. 승인은 각 대화에서 직접 합니다."), chosen.count)
                     + (files > 0 ? "\n" + tr("첨부 파일도 AI마다 보냅니다.") : ""))
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Spacer()
                Button("취소", action: cancel).keyboardShortcut(.cancelAction)
                Button("비교 시작") { send(chosen) }.keyboardShortcut(.defaultAction).disabled(listing != .ready || chosen.count < 2)
            }
        }.padding(20).frame(width: 460)
    }
}

struct CompareColumns: View {
    struct Column: Identifiable {
        let entry: AnswerSet.Entry
        var job: Conversation?
        var turn: Turn?
        var deleted = false
        var id: String { entry.id }
    }
    let request: String
    let columns: [Column]
    let title: (SoloChoice) -> String
    let board: PreviewBoard
    let open: (Conversation) -> Void

    private func column(_ c: Column) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 7) {
                BrandMark(key: c.entry.solo.provider == "ANTIGRAVITY" ? "GEMINI" : c.entry.solo.provider)
                Text(verbatim: title(c.entry.solo)).fontWeight(.semibold).lineLimit(1)
                Spacer(minLength: 4)
                if c.job?.isActive == true { ProgressView().controlSize(.small) }
            }
            Text(verbatim: c.job.map { tr($0.label.isEmpty ? ($0.phase ?? "실행 중") : $0.label) } 
                 ?? tr(c.deleted ? "대화를 찾을 수 없습니다." : c.entry.issue ?? "접수 확인 중"))
                .font(.caption).foregroundStyle(c.job == nil && c.entry.issue != nil ? Color.orange : Color.secondary)
                .fixedSize(horizontal: false, vertical: true)
            Divider()
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    let answer = c.turn.map { $0.answer.isEmpty ? ($0.streamText ?? "") : $0.answer } ?? ""
                    if !answer.isEmpty { AnswerBody(text: answer, board: board).equatable() }
                    ForEach((c.turn?.files ?? []).indices, id: \.self) { i in
                        Label(c.turn!.files[i].name, systemImage: "doc").lineLimit(1).truncationMode(.middle).foregroundStyle(.secondary)
                    }
                }.frame(maxWidth: .infinity, alignment: .leading)
            }.frame(maxHeight: .infinity)
            HStack {
                if let tokens = c.turn?.tokens {
                    Text(verbatim: String(format: tr("토큰 %@"), tokens.formatted(.number.notation(.compactName)))).font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                Button("이 대화로 계속") { if let job = c.job { open(job) } }.disabled(c.job == nil)
                    .accessibilityLabel(tr("이 대화로 계속") + " · " + title(c.entry.solo))
            }
        }.padding(14).frame(minWidth: 290, maxWidth: .infinity, maxHeight: .infinity)
            .background(Color.primary.opacity(0.035), in: RoundedRectangle(cornerRadius: 10))
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(verbatim: request).lineLimit(2).help(request)
            HStack(alignment: .top, spacing: 12) { ForEach(columns) { column($0) } }
        }
    }
}

struct CompareSheet: View {
    struct Request: Identifiable { let id: UUID }
    let id: UUID
    @ObservedObject var model: Studio
    @ObservedObject var store = Comparisons.shared
    @ObservedObject private var catalog = SoloCatalog.shared
    let board: PreviewBoard
    @PanelState private var turns: [String: Turn] = [:]
    @PanelState private var error = ""
    @PanelState private var removing = false
    @PanelState private var failure: Studio.Removal? = nil
    @Environment(\.dismiss) private var dismiss

    static func title(_ choice: SoloChoice, _ catalog: SoloCatalog) -> String {
        let name = catalog.displayName(choice.provider, choice.family)
        return choice.effort == "default" ? name : name + " · " + choice.effort
    }
    private var recorded: Bool { store.items.contains { $0.id == id } }
    private func remove(force: Bool) {
        guard !removing else { return }
        removing = true
        failure = nil
        Task {
            let result = await model.removeComparison(id, in: store, force: force)
            if result == .removed {
                dismiss()
            } else {
                removing = false
                failure = result
            }
        }
    }
    /// False once every answer is final.
    private func load() async -> Bool {
        guard let item = store.items.first(where: { $0.id == id }) else { return false }
        if item.unsettled { await model.recheck(item, in: store) }
        await model.refresh(quiet: true)
        var open = false
        for run in (store.items.first { $0.id == id }?.entries ?? []).compactMap(\.run) {
            guard let job = model.byID[run] else { continue }
            if turns[run] != nil, job.finished, turns[run]?.answer.isEmpty == false { continue }
            do {
                turns[run] = try await libraryCall(["action": "timeline", "thread": job.thread]).turns?.first { $0.id == run }
                error = ""
            } catch { self.error = tr(error.localizedDescription) }
            if !job.finished && !job.stopped { open = true }
        }
        return open
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("여러 AI 답변 비교").font(.headline)
                Spacer()
                if removing { ProgressView().controlSize(.small).accessibilityLabel(tr("접수 확인 중")) }
                if recorded {
                    Button("비교 기록 삭제") { remove(force: false) }.disabled(removing)
                        .help("요청과 묶음 기록만 지웁니다. 대화는 남습니다.")
                }
                Button("닫기") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            if !error.isEmpty { Text(verbatim: tr(error)).foregroundStyle(.orange) }
            if failure == .unsettled {
                HStack(alignment: .top, spacing: 10) {
                    Text("접수 여부를 확인하지 못해 기록을 남겼습니다. 실행 Mac 연결과 실행기 버전을 확인하세요. 확인 없이 삭제하면 늦게 도착한 요청이 실행될 수 있습니다.")
                        .foregroundStyle(.orange).fixedSize(horizontal: false, vertical: true)
                    Button("확인 없이 삭제", role: .destructive) { remove(force: true) }.disabled(removing)
                }
            } else if failure == .unsaved {
                Text("비교 기록을 지우지 못했습니다. 이 Mac의 저장 공간과 권한을 확인하세요.")
                    .foregroundStyle(.orange).fixedSize(horizontal: false, vertical: true)
            } else if failure == .draftUnsaved {
                Text("비교 기록은 지웠지만 초안을 저장하지 못했습니다. 저장 공간과 권한을 확인한 뒤 해당 초안에서 ‘이 초안 계속 사용’을 다시 누르세요.")
                    .foregroundStyle(.orange).fixedSize(horizontal: false, vertical: true)
            }
            if let item = store.items.first(where: { $0.id == id }) {
                CompareColumns(request: item.request, columns: item.entries.map { entry in
                    .init(entry: entry, job: entry.run.flatMap { model.byID[$0] }, turn: entry.run.flatMap { turns[$0] },
                          deleted: !model.byID.isEmpty && entry.run.map { model.byID[$0] == nil } == true)
                }, title: { Self.title($0, catalog) }, board: board) { job in
                    dismiss()
                    model.open(job)
                }
            } else if removing || failure == .draftUnsaved {
                Spacer()
            } else {
                Text("비교 기록이 없거나 손상되어 답변을 함께 볼 수 없습니다. 접수된 대화는 작업 목록에서 열 수 있습니다.")
                    .foregroundStyle(.secondary).multilineTextAlignment(.center)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }.padding(18).frame(width: 980, height: 640)
            .task {
                await catalog.load()
                while !Task.isCancelled {
                    let open = await load()
                    try? await Task.sleep(for: .seconds(open ? 3 : 15))
                }
            }
    }
}
