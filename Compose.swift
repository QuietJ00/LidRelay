import AppKit
import SwiftUI

struct Submission: Encodable {
    struct Attachment: Encodable {
        let name: String
        let url: URL
        let bytes: Int
        let stamp: String
        enum CodingKeys: String, CodingKey { case name, bytes }
        func stream(_ pipe: FileHandle, didWrite: (Int) -> Void = { _ in }) throws {
            let fd = open(url.path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK)
            guard fd >= 0 else { throw Issue(detail: "첨부를 열 수 없습니다.") }
            let file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
            defer { try? file.close() }
            var statInfo = stat()
            guard fstat(fd, &statInfo) == 0, statInfo.st_mode & S_IFMT == S_IFREG, statInfo.st_size == bytes,
                  DraftShelf.stamp(statInfo) == stamp else {
                throw Issue(detail: "첨부가 변경됐습니다.")
            }
            var count = bytes
            while count > 0 {
                guard let chunk = try file.read(upToCount: min(1024 * 1024, count)), !chunk.isEmpty else {
                    throw Issue(detail: "첨부 읽기가 중단됐습니다.")
                }
                // The worker accepts a complete byte count at EOF. Withhold
                // the final block until both the descriptor and path still match.
                if chunk.count == count {
                    guard try file.read(upToCount: 1)?.isEmpty ?? true,
                          fstat(fd, &statInfo) == 0, DraftShelf.stamp(statInfo) == stamp,
                          DraftShelf.stamp(url) == stamp else {
                        throw Issue(detail: "첨부가 변경됐습니다.")
                    }
                }
                try pipe.write(contentsOf: chunk)
                count -= chunk.count
                didWrite(chunk.count)
            }
        }
    }
    let text: String
    let profile: String
    let format: String
    let autoResume: Bool
    let files: [Attachment]
    let preview: Bool
    var folderID: String? = nil
    var parentID: String? = nil
    var requestID: String? = nil
    var reference: RevisionRef? = nil
    var permission: PermissionMode = .manual
    var options: WorkOptions? = nil
    /// With a receipt check: refuse the request unless it already became a job.
    var cancel: Bool? = nil

    private func createRepository() throws -> Receipt {
        guard files.isEmpty, format == "auto" else {
            throw Issue(detail: "결과물을 자동 선택으로 설정하고 첨부 파일을 해제하세요.")
        }
        let result = try GitHubRepo.create(text)
        return Receipt(id: nil, message: "비공개 저장소 생성 완료", repository: result, state: nil)
    }

    func send(progress: @escaping @Sendable (Int) -> Void = { _ in }) throws -> Receipt {
        if requestID == nil, parentID == nil, folderID == nil, format != "agent",
            text.range(
                of:
                    #"^\s*(깃허브|github)(에)?\s+(테스트용\s+)?비공개\s+(레포(지토리)?|저장소)(를)?\s*([A-Za-z0-9_.'"-]+(을|를)?\s+)?(생성|만들)(해|어)?\s*(줘|주세요)?[.!]?\s*$"#,
                options: [.regularExpression, .caseInsensitive]) != nil
        {
            return try createRepository()
        }
        var header = Data("MP2 ".utf8)
        header.append(try JSONEncoder().encode(self))
        header.append(10)
        let (data, problem) = fetch(
            // A receipt check must still run after the upload was stopped.
            "submit", body: header, uploadKey: format == "receipt" ? nil : requestID,
            upload: { pipe in
                let total = files.reduce(0) { $0 + $1.bytes }
                var sent = 0
                var previous = -1
                for attachment in files {
                    try attachment.stream(pipe) { n in
                        sent += n
                        let percent = 100 * sent / max(1, total)
                        if percent != previous {
                            previous = percent
                            progress(percent)
                        }
                    }
                }
            })
        guard let data else {
            throw Issue(detail: tr(problem ?? "연결 오류") + tr(" · 재전송 전 작업 목록을 확인하세요."))
        }
        return try JSONDecoder().decode(Receipt.self, from: data)
    }

    static func read(_ urls: [URL], stamps: [String]? = nil) throws -> [Attachment] {
        var remaining = 512 * 1024 * 1024
        return try urls.enumerated().map { index, url in
            // URL resource values may describe a previous save at the same path.
            // Read type, size and identity from a single filesystem snapshot.
            var info = stat()
            guard url.isFileURL, lstat(url.path, &info) == 0, info.st_mode & S_IFMT == S_IFREG else {
                throw Issue(detail: tr("일반 파일을 선택하세요.  ") + url.lastPathComponent)
            }
            guard let size = Int(exactly: info.st_size), size >= 0, size <= remaining else {
                throw Issue(detail: "첨부 파일의 합계 용량은 최대 512MiB입니다.")
            }
            remaining -= size
            let stamp = DraftShelf.stamp(info)
            guard !stamp.isEmpty, stamps == nil || (stamps?.count == urls.count && stamps?[index] == stamp) else {
                throw Issue(detail: "첨부가 변경됐습니다.")
            }
            return Attachment(name: url.lastPathComponent, url: url, bytes: size, stamp: stamp)
        }
    }
    struct Issue: LocalizedError {
        let detail: String
        var errorDescription: String? { detail }
    }
    struct Receipt: Decodable {
        let id: String?
        let message: String
        let repository: String?
        let state: String?
    }
}

struct ComposeView: View {
    let store: Store
    @ObservedObject var model: Studio
    @ObservedObject var draft: Studio.Draft
    @ObservedObject private var soloCatalog = SoloCatalog.shared
    @ObservedObject private var comparisons = Comparisons.shared
    var previewFile: ((URL) -> Void)? = nil
    private var text: String {
        get { draft.text }
        nonmutating set { draft.text = newValue }
    }
    private var files: [URL] {
        get { draft.files }
        nonmutating set { draft.files = newValue }
    }
    private var profile: String {
        get { draft.profile }
        nonmutating set { draft.profile = newValue }
    }
    private var autoResume: Bool { draft.resume }
    @PanelState private var immediate = true
    private var queuing: Bool { model.current?.finished == false || !model.queue.isEmpty }
    @PanelState private var sending = false
    @PanelState private var progress = 0
    @PanelState private var targeted = false
    @PanelState private var inputWidth: CGFloat = 480
    @PanelState private var measuredHeight: CGFloat = 0
    private var requestBytes: Int { text.utf8.count }
    private func measure() {
        let font = NSFont.systemFont(ofSize: 15)
        let size = NSSize(width: max(180, inputWidth - 35), height: 185)
        let sample = String(text.prefix(1800)) + " "
        let bounds = (sample as NSString).boundingRect(
            with: size, options: [.usesLineFragmentOrigin, .usesFontLeading], attributes: [.font: font])
        measuredHeight = ceil(bounds.height) + 29
    }
    private var editorHeight: CGFloat {
        let initial: CGFloat = model.selected == nil ? 98 : 62
        let maxHeight: CGFloat = model.selected == nil ? 167 : 127
        return min(maxHeight, max(initial, measuredHeight))
    }
    @PanelState private var message = ""
    @PanelState private var receipt: String?
    @PanelState private var repository: URL?
    @PanelState private var typing = false
    @PanelState private var capturing = false
    private func capture() {
        guard !capturing else { return }
        capturing = true
        let target = draft
        Task {
            defer { capturing = false; target.pasted.prune(target.files) }
            do {
                if let file = try await target.pasted.capture(), model.draft === target { attach([file]) }
            } catch { message = String(localized: "화면을 캡처할 수 없습니다") }
        }
    }
    private func paste(_ board: NSPasteboard) {
        guard !sending, draft.pending == nil else { return }
        defer { draft.pasted.prune(files) }
        do { attach(try draft.pasted.extract(board)) } catch { message = "클립보드에서 파일을 읽지 못했습니다." }
    }

    private func attach(_ urls: [URL]) {
        guard !sending, draft.pending == nil else { return }
        if let folder = urls.first(where: { $0.hasDirectoryPath }) {
            let originalSelection = model.selected
            guard draft.forkID == nil, urls.count == 1, !files.contains(where: { $0.lastPathComponent.hasSuffix(".mp-source.txt") }) else {
                message = tr("소스 폴더 하나를 별도로 첨부하세요.")
                return
            }
            let owner = draft
            receipt = nil
            message = tr("소스 파일 확인 중…")
            Task {
                do {
                    let source = try await Task.detached(priority:.userInitiated) { try SourceFolder(folder) }.value
                    guard owner === model.draft, model.selected == originalSelection, !sending, !model.sending,
                          draft.pending == nil, draft.forkID == nil else { message = ""; return }
                    let alert = NSAlert()
                    alert.messageText = String(format: tr("%@ · 파일 %d개"), folder.lastPathComponent, source.names.count)
                    alert.informativeText = source.excluded.isEmpty ? tr("숨김 파일 제외 · 민감한 자료가 없는지 확인하세요.") : String(format: tr("숨김 파일 외 %d개 항목 제외 · 목록을 확인하세요."), source.excluded.count)
                    let scroll = NSScrollView(frame:NSRect(x:0,y:0,width:320,height:140))
                    let list = NSTextView(frame:scroll.bounds)
                    list.isEditable = false
                    if originalSelection != nil { alert.informativeText += "\n" + tr("기존 소스 폴더 작업에서 누락된 자료만 보충합니다.") }
                    list.string = (source.excluded.map { tr("제외") + " · " + $0 } + source.names).joined(separator:"\n")
                    scroll.documentView = list
                    scroll.hasVerticalScroller = true
                    alert.accessoryView = scroll
                    alert.addButton(withTitle:tr("첨부"))
                    alert.addButton(withTitle:tr("취소"))
                    message = ""
                    guard alert.runModal() == .alertFirstButtonReturn, owner === model.draft,
                          model.selected == originalSelection, !model.sending, draft.pending == nil, draft.forkID == nil,
                          !files.contains(where: { $0.lastPathComponent.hasSuffix(".mp-source.txt") }) else { return }
                    let url = DraftShelf.root.appendingPathComponent("소스-\(UUID().uuidString.prefix(8)).mp-source.txt")
                    message = tr("소스 파일 준비 중…")
                    try await Task.detached(priority:.userInitiated) { try source.write(to:url) }.value
                    message = ""
                    guard owner === model.draft, model.selected == originalSelection, draft.pending == nil else {
                        try? FileManager.default.removeItem(at:url)
                        return
                    }
                    attach([url])
                    if files.contains(url) { draft.pasted.restore([url]) } else { try? FileManager.default.removeItem(at:url) }
                } catch { message = error.localizedDescription }
            }
            return
        }
        var updated = files
        for url in urls where url.isFileURL && !updated.contains(url) { updated.append(url) }
        guard updated.count <= 64 else {
            receipt = nil
            message = tr("최대 64개까지 첨부할 수 있습니다.")
            return
        }
        receipt = nil
        do { _ = try Submission.read(updated) } catch {
            message = error.localizedDescription
            return
        }
        files = updated
        message = ""
    }

    private func choose() {
        let picker = NSOpenPanel()
        picker.allowsMultipleSelection = true
        picker.canChooseDirectories = draft.forkID == nil
        picker.prompt = tr("첨부")
        if picker.runModal() == .OK { attach(picker.urls) }
    }

    @PanelState private var plan: PlanInput?

    private func reviewPlan() {
        draft.checkFiles()
        guard canSend, !queuing else { return }
        plan = PlanInput(text: text, profile: profile, files: files.map(\.lastPathComponent), stamps: draft.stamps,
                         draftKey: draft.key, parent: model.current?.id ?? "", folder: model.folder, solo: draft.solo)
    }

    private func submit() { _ = sendRequest(nil) }

    @PanelState private var picking = false

    private func scheduleRequest() {
        var rule = ScheduleRule()
        rule.text = text
        rule.profile = draft.profile
        rule.solo = draft.solo
        rule.folder = model.folder
        message = files.isEmpty ? "" : tr("첨부 파일은 예약에 포함되지 않습니다.")
        model.scheduling = .init(rule: rule)
    }

    private func compareAnswers(_ choices: [SoloChoice]) {
        picking = false
        sending = true
        message = ""
        Task {
            let id = await model.compare(choices)
            sending = false
            store.refreshAfterChange()
            await model.refresh()
            if let id { model.comparing = .init(id: id) }
        }
    }

    /// False keeps the reviewed plan open, because nothing was sent.
    private func sendRequest(_ reviewed: String?, options: WorkOptions? = nil) -> Bool {
        guard canSend else { return false }
        if let choice = draft.solo, soloCatalog.known && !soloCatalog.supports(choice) {
            message = tr("선택한 모델을 사용할 수 없습니다. 모델 목록을 새로고침하세요.")
            return false
        }
        if queuing { draft.permission = .manual }
        if draft.permission == .turbo && !PermissionMode.confirmTurbo() { return false }
        if let reviewed { draft.text = reviewed }
        draft.options = reviewed == nil ? nil : options
        if draft.forkID != nil || draft.solo != nil {
            var config = draft.options ?? WorkOptions()
            config.solo = draft.solo
            config.fork = draft.forkID != nil
            draft.options = config
        }
        progress = 0
        repository = nil
        sending = true
        model.sending = true
        message = ""
        receipt = nil
        draft.parent = draft.forkID ?? model.current?.id
        draft.folder = model.folder.isEmpty ? nil : model.folder
        draft.waitFor =
            queuing
            ? (files.isEmpty ? (immediate && model.current?.finished == false ? "steer" : "after") : "files") : nil
        draft.pending = UUID().uuidString.lowercased().replacingOccurrences(of: "-", with: "")
        guard draft.save() else {
            draft.pending = nil
            sending = false
            model.sending = false
            return false
        }
        Task {
            defer {
                sending = false
                model.sending = false
            }
            if let id = await model.deliver(
                draft, probe: false, progress: { n in DispatchQueue.main.async { progress = n } })
            {
                receipt = id
                store.refreshAfterChange()
                await model.refresh(show: id.isEmpty ? nil : id)
            }
        }
        return true
    }

    private var blockedByReference: Bool { draft.reference != nil && queuing && draft.hasContent }

    private var canSend: Bool {
        model.current?.stopped != true && (draft.reference == nil || !queuing) && !sending && !model.sending && draft.invalid.isEmpty
            && draft.pending == nil && draft.comparing == nil
            && requestBytes <= (queuing && files.isEmpty ? 12000 : 30000)
            && (model.selected == nil || model.current != nil)
            && !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private var attachments: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 7) {
                ForEach(files, id: \.self) { url in
                    HStack(spacing: 7) {
                        Image(systemName: draft.invalid.contains(url) ? "exclamationmark.triangle" : "doc").font(
                            .system(size: 13)
                        ).foregroundStyle(draft.invalid.contains(url) ? Color.orange : Color.secondary)
                        Button {
                            if draft.invalid.contains(url) {
                                let panel = NSOpenPanel()
                                if panel.runModal() == .OK, let next = panel.url, let i = files.firstIndex(of: url) {
                                    var list = files
                                    list.remove(at: i)
                                    if !list.contains(next) { list.insert(next, at: i) }
                                    do { _ = try Submission.read(list) } catch {
                                        message = error.localizedDescription
                                        return
                                    }
                                    if next == url { draft.stamps[i] = DraftShelf.stamp(next) }
                                    files = list
                                    draft.checkFiles()
                                    draft.problem = ""
                                }
                            } else {
                                previewFile?(url)
                            }
                        } label: {
                            Text(url.lastPathComponent).font(.system(size: 12, weight: .medium))
                                .lineLimit(1).truncationMode(.middle).frame(maxWidth: 154).help(url.lastPathComponent)
                        }.buttonStyle(.plain).help("옆에서 미리보기")
                        Button {
                            files.removeAll { $0 == url }
                            message = ""
                        } label: {
                            Image(systemName: "xmark.circle.fill").font(.system(size: 13)).foregroundStyle(.secondary)
                                .frame(width: 18, height: 23)
                        }.buttonStyle(.plain).help("첨부 해제").accessibilityLabel(url.lastPathComponent + tr(" 첨부 해제"))
                    }.padding(.leading, 10).padding(.trailing, 6).frame(height: 31)
                        .background(Color.primary.opacity(0.055), in: RoundedRectangle(cornerRadius: 8))
                }
            }.padding(.horizontal, 14)
        }.scrollBounceBehavior(.basedOnSize).frame(height: 39)
    }

    private var editor: some View {
        VStack(spacing: 0) {
            ZStack(alignment: .topLeading) {
                if text.isEmpty {
                    Text(
                        targeted
                            ? "여기에 파일을 놓으세요"
                            : model.selected == nil
                                ? "작업 내용을 입력하거나 파일을 놓으세요"
                                : model.current?.stopped == true ? "새 작업 초안" : (model.current?.finished == true ? "이어서 요청할 내용을 입력하세요" : "진행 중인 작업에 추가로 요청하세요")
                    )
                    .foregroundStyle(.secondary).padding(.leading, 17).padding(.top, 16)
                    .allowsHitTesting(false)
                }
                RequestEditor(text: $draft.text, typing: $typing, draft: draft, scope: model.current?.folder ?? model.folder, receive: paste)
                    .padding(.horizontal, 12).padding(.top, 15).padding(.bottom, 8)
            }.font(.system(size: 15)).frame(height: editorHeight)
                .background(
                    GeometryReader { geo in
                        Color.clear.onChange(of: geo.size.width, initial: true) { _, w in
                            inputWidth = w
                            measure()
                        }
                    })
            if let ref = draft.reference {
                HStack(spacing: 6) {
                    Image(systemName: "arrow.triangle.branch")
                    Text("v\(ref.version) · " + ref.name).lineLimit(1).truncationMode(.middle)
                    Button {
                        draft.reference = nil
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                    }.buttonStyle(.plain).named("버전 지정 해제")
                    Spacer()
                }.font(.caption).foregroundStyle(.secondary).padding(.horizontal, 17).padding(.vertical, 3)
            }
            if let id = draft.forkID {
                HStack {
                    Label(tr("분기 · ") + String(id.suffix(6)), systemImage: "arrow.triangle.branch")
                    Button { draft.forkID = nil; draft.options?.fork = false } label: { Image(systemName: "xmark") }
                        .disabled(draft.pending != nil).named("분기 해제")
                }.font(.caption).foregroundStyle(.secondary).buttonStyle(.plain)
            }
            if !files.isEmpty { attachments }
            HStack(spacing: 10) {
                if queuing && files.isEmpty && (model.current?.stopped != true || !model.queue.isEmpty) {
                    Button(action: choose) { Image(systemName: "paperclip") }.buttonStyle(.plain).named("완료 후 첨부")
                    QueueBar(model: model, immediate: $immediate)
                } else {
                    Menu {
                        Button("파일 첨부", action: choose)
                        Button {
                            ComputerUse.show(QuickQuestion(profile:draft.profile,solo:draft.solo))
                        } label: { Label("컴퓨터 사용",systemImage:"cursorarrow.rays") }
                        Button("화면 캡처", action: capture).disabled(capturing)
                        Button("받아쓰기") {
                            if !draft.pasted.dictate() { message = String(localized: "시스템 설정에서 받아쓰기를 확인하세요") }
                        }
                        Divider()
                        TemplateMenu(templates: .shared, text: $draft.text) { message = $0 }
                        Divider()
                        Button("이 요청 예약…", action: scheduleRequest).disabled(text.isEmpty)
                        Button("여러 AI 답변 비교…") { picking = true }.disabled(!model.canCompare)
                    } label: {
                        HStack(spacing: 5) {
                            Image(systemName: "paperclip").font(.system(size: 13, weight: .medium))
                            if inputWidth > 410 { Text(files.isEmpty ? tr("파일 첨부") : String(format: tr("첨부 %d개"), files.count)) }
                        }.contentShape(Rectangle())
                    } primaryAction: { choose() }
                    .menuStyle(.borderlessButton).fixedSize().disabled(capturing || draft.pending != nil || sending)
                        .help("파일 선택 (⌘O)").accessibilityLabel("파일 첨부")
                        .background {
                            // On the menu itself, the shortcut would show up beside every item.
                            Button(action: choose) { EmptyView() }
                                .buttonStyle(.plain).keyboardShortcut("o", modifiers: .command).frame(width: 0, height: 0)
                                .accessibilityHidden(true).disabled(capturing || draft.pending != nil || sending)
                        }
                }
                if !queuing && !sending && requestBytes <= 27000 {
                    Divider().frame(height: 14)
                    PermissionPicker(mode:$draft.permission,compact:inputWidth < 390)
                        .disabled(draft.pending != nil)
                }
                if !queuing || !files.isEmpty || (model.current?.stopped == true && model.queue.isEmpty) { Spacer(minLength: 4) }
                if sending {
                    Text(files.isEmpty || progress == 100 ? tr("접수 중") : String(format: tr("전송 중 %d%%"), progress))
                        .font(.caption).monospacedDigit().foregroundStyle(.secondary)
                } else if !queuing && requestBytes > 27000 {
                    Text("\(requestBytes) / 30,000 B").monospacedDigit().font(.caption2)
                        .foregroundStyle(requestBytes > 30000 ? Color.red : .secondary)
                }
                if !queuing {
                    ExecutionPicker(draft:draft, width:inputWidth, canPlan:canSend && !queuing, review:reviewPlan)
                        .background {
                            Button(action:reviewPlan) { EmptyView() }
                                .buttonStyle(.plain).keyboardShortcut(.return, modifiers:[.command,.shift]).frame(width:0,height:0)
                                .accessibilityHidden(true).disabled(!canSend || queuing)
                        }
                }
                if let job = model.current, let attempt = job.attemptID,
                   !job.finished, !sending, ["running", "waiting_reset"].contains(job.status),
                   text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && files.isEmpty {
                    Button {
                        model.mutate("stopRun", thread: job.id, name: attempt)
                    } label: {
                        Image(systemName: "stop.fill")
                            .font(.system(size: 12, weight: .bold))
                            .foregroundStyle(Color(nsColor: .windowBackgroundColor))
                            .frame(width: 30, height: 30).background(Color.primary, in: Circle())
                    }.buttonStyle(.plain).help("작업 중지").accessibilityLabel("작업 중지")
                } else if model.current?.stopped != true {
                Button(action: submit) {
                    ZStack {
                        Circle().fill(Color.primary.opacity(0.1))
                        Circle().fill(Look.button).opacity(canSend ? 1 : 0).scaleEffect(canSend ? 1 : 0.6)
                        if sending {
                            ProgressView().controlSize(.mini).accessibilityLabel("전송 중")
                        } else {
                            Image(systemName: "arrow.up").font(.system(size: 15, weight: .bold)).foregroundStyle(
                                canSend ? Color.white : Color.secondary)
                        }
                    }.frame(width: 30, height: 30).contentShape(Circle()).animation(.snappy(duration: 0.25), value: canSend)
                }.buttonStyle(SoftPress()).disabled(!canSend).keyboardShortcut(.return, modifiers: .command).help(
                    "보내기 (⌘↩)"
                ).accessibilityLabel("보내기")
                }
            }.font(.system(size: 12, weight: .medium))
                .padding(.leading, 17).padding(.trailing, 12).frame(height: 48)
        }
        .background(Look.raised, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay {
            let edge = RoundedRectangle(cornerRadius: 18, style: .continuous)
            edge.strokeBorder(Look.line)
            edge.strokeBorder(Look.light, lineWidth: targeted ? 2 : 1.25).opacity(targeted ? 1 : typing ? 0.75 : 0)
        }
        .shadow(color: Look.accent.opacity(typing || targeted ? 0.2 : 0), radius: 16, y: 3)
        .shadow(color: .black.opacity(0.07), radius: 9, y: 3)
        .animation(.easeOut(duration: 0.25), value: typing).animation(.easeOut(duration: 0.2), value: targeted)
        .dropDestination(for: URL.self) { urls, _ in
            attach(urls)
            return !urls.isEmpty
        } isTargeted: {
            targeted = $0
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            editor.disabled(draft.pending != nil || sending)
            if model.uploading == draft.key && !files.isEmpty && !draft.stopped {
                HStack {
                    Text("첨부 파일을 보내는 중입니다.").foregroundStyle(.secondary)
                    Spacer()
                    Button("전송 중지") { draft.stopSending() }
                        .help("이미 접수된 작업은 목록에 남습니다.")
                }.font(.caption).padding(.top, 6)
            } else if draft.pending != nil {
                HStack {
                    Text(draft.stopped ? "전송 중지 확인 중" : draft.waitFor == "files" ? "작업 완료 후 연결 시 전송" : "접수 확인 대기 · 연결 시 재확인").foregroundStyle(
                        .secondary)
                    Spacer()
                    Button("대기 취소") { draft.cancelPending() }.help("이 기기의 재시도만 취소합니다. 이미 접수된 작업은 계속됩니다.")
                }.font(.caption).padding(.top, 6).disabled(model.sending)
            } else if model.current?.stopped == true && draft.hasContent {
                HStack {
                    Text("중단된 작업입니다.").foregroundStyle(.secondary)
                        #if ENVIRONMENT_CONTRACT
                        .measureControl("stopped")
                        #endif
                    Spacer()
                    Button("초안을 새 작업으로 이동") { model.moveStoppedDraft() }
                        .disabled(model.sending)
                        #if ENVIRONMENT_CONTRACT
                        .measureControl("move")
                        #endif
                }.font(.caption).padding(.top, 6)
            } else if queuing && !files.isEmpty {
                Text("보내면 현재 작업 완료 후 이 Mac에서 전송합니다.").font(.caption).foregroundStyle(.secondary)
            } else if queuing && requestBytes > 12000 {
                Text("대기 요청은 첨부 없이 텍스트 12KB까지 가능합니다.").font(.caption).foregroundStyle(.orange)
            }

            if let id = draft.comparing, !sending {
                let recorded = comparisons.items.contains { $0.id == id }
                HStack(spacing: 10) {
                    SwiftUI.Group {
                        if recorded {
                            Text("비교를 보내다가 중단되었습니다. 이미 받은 AI가 있을 수 있습니다.")
                        } else if draft.comparisonRequestIDs != nil {
                            Text("비교 기록이 없거나 손상되었습니다. 이 초안을 계속 사용하기 전에 저장된 요청 ID로 접수 여부를 확인합니다.")
                        } else {
                            Text("비교 기록이 없거나 손상되어 AI가 요청을 받았는지 확인할 수 없습니다.")
                        }
                    }.foregroundStyle(.orange).fixedSize(horizontal: false, vertical: true)
                    if recorded {
                        Button("비교 보기") {
                            comparisons.reload()
                            guard comparisons.items.contains(where: { $0.id == id }) else { return }
                            model.comparing = .init(id: id)
                        }
                    }
                    if draft.checkingComparison {
                        ProgressView().controlSize(.small).accessibilityLabel(tr("접수 확인 중"))
                    }
                    Button("이 초안 계속 사용") {
                        let item = draft
                        Task { await model.continueComparison(id, draft: item, in: comparisons) }
                    }.disabled(draft.checkingComparison || model.sending)
                }.font(.caption).buttonStyle(.link).padding(.top, 6)
                    .task(id: id) {
                        while !Task.isCancelled {
                            comparisons.reload()
                            do { try await Task.sleep(for: .seconds(2)) }
                            catch { return }
                        }
                    }
            }
            if blockedByReference {
                Text("현재 작업이 끝난 후 이 버전으로 이어갈 수 있습니다.").font(.caption).foregroundStyle(.secondary)
            }
            if !draft.invalid.isEmpty { Text("변경되거나 사라진 파일을 눌러 다시 선택하세요.").font(.caption).foregroundStyle(.orange) }
            if !draft.problem.isEmpty { Text(tr(draft.problem)).font(.caption).foregroundStyle(.orange) }
            if !message.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    if let repository {
                        Link(tr("비공개 저장소 열기 · ") + repository.lastPathComponent, destination: repository)
                    } else {
                        Label(tr(message), systemImage: "exclamationmark.circle")
                            .font(.callout).foregroundStyle(.orange)
                    }

                }.padding(.top, 8)
            }

            if !queuing && requestBytes > 30000 {
                Text("요청은 30,000바이트까지 보낼 수 있습니다. 긴 내용은 파일로 첨부하세요.").font(.caption).foregroundStyle(.red).padding(
                    .top, 8)
            }
        }.padding(.top, 7).padding(.bottom, 22)
            .frame(maxWidth: .infinity).fixedSize(horizontal: false, vertical: true)
            .sheet(item: $plan) { original in
                PlanReview(input: original) { request, config in
                    draft.checkFiles()
                    guard canSend, !queuing, draft.key == original.draftKey, text == original.text,
                          profile == original.profile, draft.solo == original.solo, draft.stamps == original.stamps,
                          files.map(\.lastPathComponent) == original.files, model.folder == original.folder,
                          (model.current?.id ?? "") == original.parent else { return false }
                    return sendRequest(request, options: config)
                }
            }
            .sheet(isPresented: $picking) {
                let providers = soloCatalog.providers
                ComparePicker(providers: providers,
                              initial: Dictionary(uniqueKeysWithValues: providers.compactMap { p in soloCatalog.initial(p).map { (p, $0) } }),
                              choices: { soloCatalog.choices($0) }, title: { CompareSheet.title($0, soloCatalog) },
                              files: files.count,
                              listing: .init(known: soloCatalog.known, failed: soloCatalog.failed, reading: soloCatalog.reading),
                              retry: { Task { await soloCatalog.load(force: true) } },
                              cancel: { picking = false }, send: compareAnswers)
                    .id(providers)
                    .task { await soloCatalog.load() }
            }
            .onChange(of:soloCatalog.preferred, initial:true) { _, value in
                if model.selected == nil, !draft.hasContent, draft.pending == nil, draft.solo != value {
                    draft.solo = value
                }
            }
            .onAppear {
                draft.checkFiles()
                measure()
            }
            .onChange(of: text) { _, _ in
                measure()
                if !text.isEmpty {
                    receipt = nil
                    repository = nil
                    message = ""
                }
            }
    }
}
