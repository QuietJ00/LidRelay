import AppKit
import ImageIO
import PDFKit
import SwiftUI

struct RevisionRef: Codable, Equatable {
    let run: String, key: String, sha: String, name: String, version: Int
}
struct RevisionItem: Identifiable {
    let ref: RevisionRef
    let files: [PublishedFile]
    let index: Int
    let parent: String?
    var id: String { ref.run + "-" + String(index) + "-" + ref.sha }
    var label: String { "v\(ref.version)" }
    static func list(_ turns: [Turn], key: String) -> [RevisionItem] {
        var result: [RevisionItem] = []
        for t in turns {
            for (index, file) in t.files.enumerated() where file.key == key {
                result.append(
                    RevisionItem(
                        ref: RevisionRef(
                            run: t.id, key: key, sha: file.sha, name: file.name, version: result.count + 1),
                        files: t.files, index: index, parent: t.parent))
            }
        }
        return result
    }
}

extension PreviewBoard {
    func openVersion(_ run: String, _ index: Int, turns: [Turn]) {
        guard let t = turns.first(where: { $0.id == run }), t.files.indices.contains(index) else { return }
        result(t.files, runID: run, index: index)
        if let key = t.files[index].key {
            current.version = RevisionItem.list(turns, key: key).first { $0.ref.run == run && $0.index == index }
        }
    }
    func closeResults() {
        for i in tabs.indices.reversed() where tabs[i].origin != nil { close(i) }
    }
}

struct RevisionPanel<Content: View>: View {
    @ObservedObject var tab: PreviewTab
    @ObservedObject var board: PreviewBoard
    @ObservedObject var model: Studio
    let sending: Bool
    @ViewBuilder let content: () -> Content
    @PanelState private var against = ""
    @ObservedObject private var transfers = FileDownloads.shared
    var body: some View {
        if let selected = tab.version {
            let versions = RevisionItem.list(model.turns, key: selected.ref.key)
            let others = versions.filter { $0.id != selected.id }
            let previous =
                others.first { $0.id == against } ?? others.first { $0.ref.run == selected.parent } ?? others.last {
                    $0.ref.version < selected.ref.version
                } ?? others.first
            HStack(spacing: 12) {
                if !others.isEmpty {
                    Menu {
                        ForEach(versions.reversed()) { v in
                            Button(v.label + " · " + v.ref.name) {
                                board.openVersion(v.ref.run, v.index, turns: model.turns)
                            }
                        }
                    } label: {
                        Label(selected.label, systemImage: "clock.arrow.circlepath")
                    }.menuStyle(.borderlessButton).fixedSize()
                    Button {
                        tab.comparing.toggle()
                    } label: {
                        Label(tab.comparing ? "비교 닫기" : "비교", systemImage: "rectangle.split.2x1")
                    }.disabled(tab.loading || tab.local == nil)
                } else {
                    Text(selected.label).foregroundStyle(.secondary)
                }
                Spacer(minLength: 2)
                Button {
                    model.draft.reference = selected.ref
                    model.draft.save()
                    board.expanded = false
                } label: {
                    Label("이어서 수정", systemImage: "arrow.triangle.branch")
                }.disabled(sending || !model.queue.isEmpty || model.current?.finished != true || tab.local == nil)
                    .help("이 버전을 초안에 지정합니다. 보내기 전까지 실행하지 않습니다.")
                ChangeMenu(item:selected).id(selected.id)
                Button {
                    transfers.start([selected.index], files: selected.files, runID: selected.ref.run)
                } label: {
                    Image(systemName: "arrow.down.to.line").frame(width: 22, height: 24)
                }.disabled(transfers.active.contains(selected.ref.run)).named("현재 버전 다운로드")
            }.font(.system(size: 12, weight: .medium)).padding(.horizontal, 14).frame(height: 36)
            Divider()
            if let error = transfers.errors[selected.ref.run] { Text(tr(error)).font(.caption).foregroundStyle(.orange) }
            if tab.comparing, let previous, let local = tab.local {
                HStack {
                    Menu(tr("기준 ") + previous.label) {
                        ForEach(others) { v in Button(v.label + " · " + v.ref.name) { against = v.id } }
                    }.fixedSize().menuStyle(.borderlessButton)
                    Image(systemName: "arrow.right")
                    Text(tr("수정 대상 ") + selected.label)
                    Spacer()
                }.font(.caption).padding(.horizontal, 14).frame(height: 32)
                Comparison(before: previous, after: selected, current: local).id(previous.id)
            } else {
                content()
            }
        } else {
            content()
        }
    }
}

struct CompareError: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}
final class CompareCache {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("LidRelay-compare-" + UUID().uuidString)
    init() throws {
        try FileManager.default.createDirectory(
            at: dir, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
    }
    deinit { try? FileManager.default.removeItem(at: dir) }
    func pages(_ url: URL) throws -> URL {
        guard url.pathExtension.lowercased() == "pptx" else { return url }
        let out = dir.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: false)
        let fm = FileManager.default
        let paths = [
            "/Applications/LibreOffice.app/Contents/MacOS/soffice",
            fm.homeDirectoryForCurrentUser.appendingPathComponent(
                ".cache/codex-runtimes/codex-primary-runtime/dependencies/native/libreoffice-headless/libreoffice/LibreOfficeDev.app/Contents/MacOS/soffice"
            ).path,
        ]
        guard let bin = paths.first(where: fm.isExecutableFile(atPath:)) else {
            throw CompareError(message: "슬라이드 비교에는 LibreOffice가 필요합니다. 버전 메뉴에서 개별 미리보기를 열 수 있습니다.")
        }
        let input = out.appendingPathComponent("slides.pptx")
        try fm.copyItem(at: url, to: input)
        let profile = out.appendingPathComponent("profile")
        let user = profile.appendingPathComponent("user")
        try fm.createDirectory(at: user, withIntermediateDirectories: true)
        try
            #"<oor:items xmlns:oor="http://openoffice.org/2001/registry"><item oor:path="/org.openoffice.Office.Common/Security/Scripting"><prop oor:name="DisableMacrosExecution" oor:op="fuse"><value>true</value></prop></item></oor:items>"#
            .write(to: user.appendingPathComponent("registrymodifications.xcu"), atomically: true, encoding: .utf8)
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/bin/sandbox-exec")
        p.arguments = [
            "-p", "(version 1)(allow default)(deny network*)", bin, "-env:UserInstallation=" + profile.absoluteString,
            "--headless", "--norestore", "--convert-to", "pdf", "--outdir", out.path, input.path,
        ]
        p.standardOutput = FileHandle.nullDevice
        p.standardError = FileHandle.nullDevice
        let config = out.appendingPathComponent("fonts.conf")
        let cachePath = out.appendingPathComponent("fontcache").path.replacingOccurrences(of:"&",with:"&amp;").replacingOccurrences(of:"<",with:"&lt;")
        try "<fontconfig><dir>/System/Library/Fonts</dir><dir>/Library/Fonts</dir><cachedir>\(cachePath)</cachedir></fontconfig>".write(to: config,atomically:true,encoding:.utf8)
        p.environment = ["FONTCONFIG_FILE":config.path, "HOME": out.path, "TMPDIR": out.path + "/", "PATH": "/usr/bin:/bin", "LANG": "en_US.UTF-8"]
        try p.run()
        let limit = Date().addingTimeInterval(45)
        while p.isRunning && Date() < limit && !Task.isCancelled { Thread.sleep(forTimeInterval: 0.1) }
        if p.isRunning {
            p.terminate()
            throw CompareError(message: "슬라이드 비교를 중단했습니다.")
        }
        let pdf = out.appendingPathComponent("slides.pdf")
        guard p.terminationStatus == 0 && fm.fileExists(atPath: pdf.path) else {
            throw CompareError(message: "슬라이드 렌더링에 실패했습니다. 개별 미리보기를 이용하세요.")
        }
        return pdf
    }
}

struct Comparison: View {
    let before: RevisionItem, after: RevisionItem, current: URL
    @PanelState private var cache: CompareCache?
    @PanelState private var page = 0
    @PanelState private var side = 1
    @PanelState private var documents: [PDFDocument] = []
    @PanelState private var images: [NSImage?] = []
    @PanelState private var difference: String?
    @PanelState private var issue: String?
    var labels: [String] { [before.label, after.label] }
    var body: some View {
        VStack(spacing: 6) {
            if let issue {
                Spacer()
                Text(tr(issue)).foregroundStyle(.secondary).padding()
                Spacer()
            } else if let difference {
                ScrollView([.vertical, .horizontal]) {
                    Text(tr(difference)).font(.system(size: 12, design: .monospaced)).textSelection(.enabled).padding(14)
                }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            } else if !images.isEmpty {
                if let count = documents.map(\.pageCount).max() {
                    HStack {
                        Button {
                            page -= 1
                        } label: {
                            Image(systemName: "chevron.left")
                        }.disabled(page == 0)
                        Text("\(page+1) / \(count)").monospacedDigit()
                        Button {
                            page += 1
                        } label: {
                            Image(systemName: "chevron.right")
                        }.disabled(page + 1 >= count)
                    }.font(.caption).onChange(of: page) { _, _ in renderPage() }
                }
                GeometryReader { geo in
                    VStack {
                        if geo.size.width < 620 {
                            Picker("버전", selection: $side) {
                                Text(labels[0]).tag(0)
                                Text(labels[1]).tag(1)
                            }.labelsHidden().pickerStyle(.segmented).frame(width: 138)
                        }
                        HStack(spacing: 10) {
                            ForEach(0..<2, id: \.self) { i in
                                if geo.size.width >= 620 || side == i {
                                    VStack {
                                        if geo.size.width >= 620 {
                                            Text(labels[i]).font(.caption).foregroundStyle(.secondary)
                                        }
                                        if let im = images[i] {
                                            Image(nsImage: im).resizable().scaledToFit()
                                        } else {
                                            Text("해당 페이지 없음").foregroundStyle(.secondary)
                                        }
                                    }.frame(maxWidth: .infinity, maxHeight: .infinity)
                                }
                            }
                        }
                    }.padding(10)
                }
            } else {
                Spacer()
                ProgressView().controlSize(.small)
                Spacer()
            }
        }.frame(maxWidth: .infinity, maxHeight: .infinity).task { await load() }
    }
    private func renderPage() {
        images = documents.map { doc in
            page < doc.pageCount
                ? doc.page(at: page)?.thumbnail(of: CGSize(width: 1400, height: 1400), for: .mediaBox) : nil
        }
    }
    private func load() async {
        do {
            if before.ref.sha == after.ref.sha {
                difference = "두 버전의 파일 내용이 같습니다."
                return
            }
            let localCache = try CompareCache()
            let work = Task.detached(priority: .userInitiated) { () throws -> ([URL], String?) in
                let old = try ResultTransfer.download(
                    before.files[before.index], runID: before.ref.run, index: before.index,
                    destination: localCache.dir)
                try Task.checkCancellation()
                let urls = [old, current]
                let ext = current.pathExtension.lowercased()
                if ["pptx", "pdf"].contains(ext) { return (try urls.map(localCache.pages), nil) }
                if ["png", "jpg", "jpeg", "heic", "webp", "tiff", "bmp"].contains(ext) { return (urls, nil) }
                guard max(before.files[before.index].bytes, after.files[after.index].bytes) <= 2_000_000,
                    let a = try? String(contentsOf: old, encoding: .utf8),
                    let b = try? String(contentsOf: current, encoding: .utf8)
                else { throw CompareError(message: "이 형식 또는 크기는 버전 메뉴에서 각각 열어 확인하세요.") }
                return ([], compareLines(a, b))
            }
            let (urls, diff) = try await withTaskCancellationHandler(
                operation: { try await work.value }, onCancel: { work.cancel() })
            try Task.checkCancellation()
            cache = localCache
            if let diff {
                difference = diff
                return
            }
            if urls.first?.pathExtension.lowercased() == "pdf" {
                documents = urls.compactMap { PDFDocument(url: $0) }
                guard documents.count == 2 && documents.allSatisfy({ $0.pageCount > 0 }) else {
                    throw CompareError(message: "문서가 잠겼거나 열 수 없습니다.")
                }
                renderPage()
            } else {
                images = urls.map { url in
                    guard let src = CGImageSourceCreateWithURL(url as CFURL, nil),
                        let cg = CGImageSourceCreateThumbnailAtIndex(
                            src, 0,
                            [
                                kCGImageSourceCreateThumbnailFromImageAlways: true,
                                kCGImageSourceCreateThumbnailWithTransform: true,
                                kCGImageSourceThumbnailMaxPixelSize: 1600,
                            ] as CFDictionary)
                    else { return nil }
                    return NSImage(cgImage: cg, size: .zero)
                }
            }
        } catch { issue = error.localizedDescription }
    }
}

// Local, non-destructive editing. Keep the signed download and its revision
// identity unchanged. Edits are exported explicitly as a separate file.
struct DraftControls: View {
    let active: Bool, compact: Bool
    let toggle: () -> Void, resize: () -> Void, close: () -> Void
    var body: some View {
        HStack(spacing: 12) {
            Button(action: resize) {
                Image(systemName: compact ? "arrow.left.and.right" : "iphone")
                    .frame(width: 20, height: 20)
            }.help(compact ? "전체 너비" : "모바일 너비")
                .accessibilityLabel(compact ? "전체 너비" : "모바일 너비")
            Text(compact ? "390 pt" : "전체 너비").foregroundStyle(.secondary)
            Spacer()
            Button(action: toggle) {
                Label(active ? "스크립트 중지" : "스크립트 실행", systemImage: active ? "stop.fill" : "play.fill")
            }
            Button("닫기", action: close).keyboardShortcut(.cancelAction)
        }
    }
}

private struct DraftPreview: View {
    let file: URL
    let text: String
    @StateObject private var tab = PreviewTab()
    @PanelState private var compact = false
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        VStack(spacing: 0) {
            DraftControls(active: tab.interactiveHTML, compact: compact,
                          toggle: { tab.displayHTML(interactive: !tab.interactiveHTML) },
                          resize: { compact.toggle() }, close: { dismiss() }).padding(12)
            Divider()
            ZStack {
                if !tab.issue.isEmpty {
                    Text(tr(tab.issue)).foregroundStyle(.secondary)
                } else if let web = tab.browser {
                    LiveWeb(web: web).frame(width: compact ? 390 : nil)
                } else {
                    ProgressView().controlSize(.small)
                }
            }.frame(maxWidth: .infinity, maxHeight: .infinity)
        }.frame(minWidth: 480, idealWidth: 720, minHeight: 340, idealHeight: 500)
            .task { await tab.previewDraft(text, file: file) }
            .onDisappear { tab.dispose() }
    }
}

private struct SelectionEditor: NSViewRepresentable {
    @Binding var text: String
    @Binding var range: NSRange
    let editable: Bool
    class Coordinator: NSObject, NSTextViewDelegate {
        var owner: SelectionEditor
        init(_ owner: SelectionEditor) { self.owner = owner }
        func textDidChange(_ notification: Notification) {
            guard let view = notification.object as? NSTextView else { return }
            owner.text = view.string
            owner.range = view.selectedRange()
        }
        func textViewDidChangeSelection(_ notification: Notification) {
            guard let view = notification.object as? NSTextView, view.string == owner.text else { return }
            owner.range = view.selectedRange()
        }
    }
    func makeCoordinator() -> Coordinator { Coordinator(self) }
    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSTextView.scrollableTextView()
        let view = scroll.documentView as! NSTextView
        view.isRichText = false
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        view.allowsUndo = true
        view.textContainerInset = NSSize(width: 8, height: 8)
        return scroll
    }
    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let view = scroll.documentView as? NSTextView else { return }
        context.coordinator.owner = self
        if view.string != text {
            view.delegate = nil
            view.string = text
            view.undoManager?.removeAllActions(withTarget: view)
            if NSMaxRange(range) <= view.string.utf16.count { view.setSelectedRange(range) }
        }
        view.delegate = context.coordinator
        view.isEditable = editable
    }
}

struct ArtifactEditor: View {
    @Environment(\.quickQuestion) private var query
    @PanelState private var selection = NSRange(location: 0, length: 0)
    @PanelState private var instruction = ""
    @PanelState private var editing: Task<Void, Never>?

    private func revise() {
        guard let range = Range(selection, in: text), !range.isEmpty else { return }
        let before = text, location = selection.location
        var request = query
        request.intent = "edit"
        request.text = instruction
        request.context = String(before[range])
        failure = ""
        busy = true
        editing = Task {
            defer { busy = false; editing = nil }
            do {
                let answer = try await request.answer()
                guard !Task.isCancelled, text == before else { return }
                priorSelection = before
                text = before.replacingCharacters(in: range, with: answer)
                selection = NSRange(location: location, length: answer.utf16.count)
                instruction = ""
            } catch {
                if !Task.isCancelled { failure = String(localized: "편집 요청 실패") }
            }
        }
    }

    @PanelState private var draft: String?
    @PanelState private var priorSelection: String?
    private var selectedText: String {
        guard let patch else { return text }
        return String(decoding: patch.output(), as: UTF8.self)
    }
    private var emptySelection: Bool {
        patch.map { !$0.sections.isEmpty && $0.selected.isEmpty } == true
    }

    let file: URL
    let original: String
    @Environment(\.dismiss) private var dismiss
    @PanelState private var text: String
    @PanelState private var patch: FilePatch?
    @PanelState private var busy = false
    @PanelState private var failure = ""
    @PanelState private var confirmDiscard = false

    init(file: URL, original: String) {
        self.file = file
        self.original = original
        _text = PanelState(initialValue: original)
    }

    private func compare() {
        let old = original, new = text, name = file.lastPathComponent
        busy = true
        Task {
            patch = await Task.detached(priority: .userInitiated) {
                FilePatch(name, Data(old.utf8), Data(new.utf8))
            }.value
            busy = false
        }
    }

    private func export() {
        let dialog = NSSavePanel()
        let ext = file.pathExtension
        dialog.nameFieldStringValue = file.deletingPathExtension().lastPathComponent + "-edit" + (ext.isEmpty ? "" : "." + ext)
        guard dialog.runModal() == .OK, let destination = dialog.url else { return }
        do {
            // The save panel has already confirmed a replacement.
            try (patch?.output() ?? Data(text.utf8)).write(to: destination, options: .atomic)
            dismiss()
        } catch { failure = error.localizedDescription }
    }

    var body: some View {
        VStack(spacing: 12) {
            HStack {
                Text(file.lastPathComponent).font(.headline).lineLimit(1).truncationMode(.middle)
                Spacer()
                if busy { ProgressView().controlSize(.small) }
                if ["html", "htm"].contains(file.pathExtension.lowercased()) {
                    Button("미리보기") {
                        let snapshot = selectedText
                        guard snapshot.utf8.count <= 2_097_152 else {
                            failure = String(localized: "텍스트 미리보기는 2 MB까지 지원합니다.")
                            return
                        }
                        failure = ""
                        draft = snapshot
                    }.disabled(busy || emptySelection)
                }
                if patch != nil {
                    Button("편집으로 돌아가기") { patch = nil }
                } else {
                    Button("비교", action: compare).disabled(text == original || busy || text.utf8.count > 2097152)
                }
            }
            Divider()
            if let diff = patch {
                if diff.sections.isEmpty {
                    HSplitView {
                        ScrollView { Text(verbatim: original).textSelection(.enabled).padding(8) }
                        ScrollView { Text(verbatim: text).textSelection(.enabled).padding(8) }
                    }.font(.body.monospaced())
                } else {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 12) {
                            ForEach(diff.labels.indices, id: \.self) { i in
                                Toggle(isOn: Binding(get: { patch?.selected.contains(i) == true }, set: { on in
                                    if on { patch?.selected.insert(i) } else { patch?.selected.remove(i) }
                                })) {
                                    Text(verbatim: diff.labels[i]).font(.callout.monospaced())
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                                Divider()
                            }
                        }.padding(8)
                    }
                }
            } else {
                SelectionEditor(text: Binding(get: { text }, set: { text = $0; priorSelection = nil }), range: $selection, editable: !busy)
                HStack {
                    TextField("선택 영역에 요청할 수정 사항", text: $instruction)
                        .disabled(busy)
                    if let editing {
                        Button("중지") { editing.cancel() }
                    } else {
                        Button("선택 영역 수정", action: revise)
                            .disabled(busy || selection.length == 0 || instruction.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                }
            }
            if !failure.isEmpty { Text(tr(failure)).foregroundStyle(.red).lineLimit(2) }
            HStack {
                Button("취소") {
                    if text == original { dismiss() } else { confirmDiscard = true }
                }.keyboardShortcut(.cancelAction)
                Spacer()
                if let diff = patch, !diff.sections.isEmpty, diff.selected.count < diff.sections.count {
                    Button("선택 적용") {
                        priorSelection = text
                        text = selectedText
                        patch = nil
                    }.disabled(emptySelection)
                } else if patch == nil, let previous = priorSelection {
                    Button("되돌리기") {
                        selection = NSRange(location: 0, length: 0)
                        text = previous
                        priorSelection = nil
                    }.disabled(busy)
                }
                Button("사본 저장", action: export).keyboardShortcut("s", modifiers: .command)
                    .buttonStyle(.borderedProminent)
                    .disabled(busy || text == original || emptySelection)
            }
        }.padding(18).frame(minWidth: 480, idealWidth: 660, minHeight: 340, idealHeight: 510)
            .sheet(isPresented: Binding(get: { draft != nil }, set: { if !$0 { draft = nil } })) {
                if let draft { DraftPreview(file: file, text: draft) }
            }
            .onDisappear { editing?.cancel() }
            .interactiveDismissDisabled(text != original || busy)
            .confirmationDialog("변경 내용을 버릴까요?", isPresented: $confirmDiscard) {
                Button("버리기", role: .destructive) { dismiss() }
            }
    }
}
