import SwiftUI

/// One request answered by several AIs, each in its own conversation.
struct AnswerSet: Codable, Equatable, Identifiable {
    struct Entry: Codable, Equatable, Identifiable {
        /// The receipt key. A repeated check never starts a second job.
        let id: String
        let solo: SoloChoice
        var run: String? = nil
        var issue: String? = nil
        /// The runner confirmed that it never received this request.
        var unsent: Bool? = nil
    }
    var id = UUID()
    let request: String
    let date: Date
    var entries: [Entry]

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
        guard FileManager.default.fileExists(atPath: url.path) else { return }
        if let data = try? Data(contentsOf: url), let saved = try? JSONDecoder().decode([AnswerSet].self, from: data) {
            items = saved
        } else { damaged = true }
    }
    func holding(_ run: String) -> AnswerSet? { items.first { $0.entries.contains { $0.run == run } } }

    /// Returns false when the record could not be saved. Nothing may be sent then.
    @discardableResult func save(_ item: AnswerSet) -> Bool {
        guard !damaged else { return false }
        var next = items.filter { $0.id != item.id }
        next.insert(item, at: items.firstIndex { $0.id == item.id } ?? 0)
        next = Array(next.prefix(Self.limit))
        do {
            try JSONEncoder().encode(next).write(to: url, options: .atomic)
            try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
            items = next
            return true
        } catch { return false }
    }
    func remove(_ id: UUID) {
        let next = items.filter { $0.id != id }
        guard !damaged, (try? JSONEncoder().encode(next).write(to: url, options: .atomic)) != nil else { return }
        try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
        items = next
    }
    func update(_ id: UUID, _ entry: String, run: String?, issue: String?, unsent: Bool? = nil) {
        guard var item = items.first(where: { $0.id == id }), let i = item.entries.firstIndex(where: { $0.id == entry }) else { return }
        item.entries[i].run = run
        item.entries[i].issue = issue
        item.entries[i].unsent = unsent
        if !save(item) { items = items.map { $0.id == id ? item : $0 } }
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
        // If the app ends halfway, the draft still knows that some AIs may have the request.
        draft.comparing = item.id
        guard draft.save() else {
            draft.comparing = nil
            store.remove(item.id)
            return nil
        }
        sending = true
        defer { sending = false }
        var accepted = false
        for entry in item.entries {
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
                if reply.id != nil { accepted = true }
                store.update(item.id, entry.id, run: reply.id, issue: reply.id == nil ? reply.message : nil)
            } catch {
                store.update(item.id, entry.id, run: nil, issue: error.localizedDescription)
            }
        }
        if !accepted {
            await recheck(item, in: store, final: true)
            let entries = store.items.first { $0.id == item.id }?.entries ?? []
            accepted = entries.contains { $0.run != nil }
            // Free the draft only when it is certain that nobody has the request.
            if !accepted, entries.allSatisfy({ $0.unsent == true }) {
                draft.comparing = nil
                draft.save()
            }
        }
        if accepted { draft.clear() }
        return item.id
    }

    /// A lost reply does not mean a lost request. Look it up, but never send it again.
    /// `final` also refuses a request that is still on its way, so that it cannot start later.
    func recheck(_ item: AnswerSet, in book: Comparisons? = nil, final: Bool = false) async {
        let store = book ?? .shared
        for entry in (store.items.first { $0.id == item.id } ?? item).entries where entry.run == nil {
            let post = post
            let reply = try? await Task.detached {
                try post(Submission(text: "", profile: "balanced", format: "receipt", autoResume: false, files: [], preview: false,
                                    requestID: entry.id, cancel: final ? true : nil), { _ in })
            }.value
            if let id = reply?.id {
                store.update(item.id, entry.id, run: id, issue: nil)
            } else if reply?.state == "cancelled" || !final && reply?.state == "absent" {
                store.update(item.id, entry.id, run: nil, issue: entry.issue ?? "보내지 않았습니다.", unsent: true)
            }
        }
    }
}

struct ComparePicker: View {
    let providers: [String]
    let choices: (String) -> [SoloChoice]
    let title: (SoloChoice) -> String
    let files: Int
    let cancel: () -> Void
    let send: ([SoloChoice]) -> Void
    @PanelState private var picked: [String: SoloChoice]
    @PanelState private var off = Set<String>()

    init(providers: [String], initial: [String: SoloChoice], choices: @escaping (String) -> [SoloChoice],
         title: @escaping (SoloChoice) -> String, files: Int, cancel: @escaping () -> Void, send: @escaping ([SoloChoice]) -> Void) {
        self.providers = providers
        self.choices = choices
        self.title = title
        self.files = files
        self.cancel = cancel
        self.send = send
        _picked = PanelState(initialValue: initial)
    }
    private var chosen: [SoloChoice] { providers.filter { !off.contains($0) }.compactMap { picked[$0] } }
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
                        PipelinePopup(tr("모델"), Binding(get: { picked[provider].map(key) ?? "" }, set: { value in
                            if let next = choices(provider).first(where: { key($0) == value }) { picked[provider] = next }
                        }), choices(provider).map { (key($0), title($0)) }).frame(maxWidth: .infinity).disabled(off.contains(provider))
                    }
                }
            }
            if providers.count < 2 { Text("비교하려면 AI CLI가 두 개 이상 필요합니다.").foregroundStyle(.orange) }
            Text(verbatim: String(format: tr("작업 %d개가 따로 실행되어 AI별 사용량이 듭니다. 승인은 각 대화에서 직접 합니다."), chosen.count)
                 + (files > 0 ? "\n" + tr("첨부 파일도 AI마다 보냅니다.") : ""))
                .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            HStack {
                Spacer()
                Button("취소", action: cancel).keyboardShortcut(.cancelAction)
                Button("비교 시작") { send(chosen) }.keyboardShortcut(.defaultAction).disabled(chosen.count < 2)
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
    @Environment(\.dismiss) private var dismiss

    static func title(_ choice: SoloChoice, _ catalog: SoloCatalog) -> String {
        let name = catalog.displayName(choice.provider, choice.family)
        return choice.effort == "default" ? name : name + " · " + choice.effort
    }
    /// False once every answer is final.
    private func load() async -> Bool {
        guard let item = store.items.first(where: { $0.id == id }) else { return false }
        if item.entries.contains(where: { $0.run == nil }) { await model.recheck(item) }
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
                Text("답변 비교").font(.headline)
                Spacer()
                Button("비교 기록 삭제") {
                    dismiss()
                    store.remove(id)
                }.help("요청과 묶음 기록만 지웁니다. 대화는 남습니다.")
                Button("닫기") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            if !error.isEmpty { Text(verbatim: error).foregroundStyle(.orange) }
            if let item = store.items.first(where: { $0.id == id }) {
                CompareColumns(request: item.request, columns: item.entries.map { entry in
                    .init(entry: entry, job: entry.run.flatMap { model.byID[$0] }, turn: entry.run.flatMap { turns[$0] },
                          deleted: !model.byID.isEmpty && entry.run.map { model.byID[$0] == nil } == true)
                }, title: { Self.title($0, catalog) }, board: board) { job in
                    dismiss()
                    model.open(job)
                }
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
