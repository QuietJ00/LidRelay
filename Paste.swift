import AppKit
import ImageIO
import SwiftUI
import UniformTypeIdentifiers

final class PasteFiles {
    private var generated = Set<URL>()
    weak var editor: NSTextView?
    @MainActor func dictate() -> Bool {
        guard let editor, let window = editor.window, window.makeFirstResponder(editor) else { return false }
        return NSApp.sendAction(Selector(("startDictation:")), to: nil, from: editor)
    }
    @MainActor func capture() async throws -> URL? {
        let url = DraftShelf.root.appendingPathComponent("붙여넣기-\(UUID().uuidString).png")
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        process.arguments = ["-i", "-x", "-t", "png", url.path]
        let status: Int32 = try await withCheckedThrowingContinuation { continuation in
            process.terminationHandler = { p in continuation.resume(returning: p.terminationStatus) }
            do { try process.run() } catch { continuation.resume(throwing: error) }
        }
        guard status == 0, FileManager.default.fileExists(atPath: url.path) else {
            try? FileManager.default.removeItem(at: url)
            return nil
        }
        generated.insert(url)
        return url
    }
    func prune(_ files: [URL]) {
        for file in generated.subtracting(files) {
            if !DraftShelf.records().contains(where:{$0.files.contains(file)}) {try? FileManager.default.removeItem(at: file)}
            generated.remove(file)
        }
    }
    func restore(_ urls: [URL]) {
        generated.formUnion(
            urls.filter {
                $0.deletingLastPathComponent().standardizedFileURL.path == DraftShelf.root.standardizedFileURL.path
                    && ($0.lastPathComponent.hasPrefix("붙여넣기-") || $0.lastPathComponent.hasSuffix(".mp-source.txt"))
            })
    }

    static let jpeg = NSPasteboard.PasteboardType(UTType.jpeg.identifier)
    static let types: [NSPasteboard.PasteboardType] = [.fileURL, .png, jpeg, .tiff, .pdf]
    func extract(_ board: NSPasteboard) throws -> [URL] {
        if board.types?.contains(.fileURL) == true {
            let urls =
                board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
            guard !urls.isEmpty else { throw CocoaError(.fileReadUnknown) }
            return urls
        }
        guard board.availableType(from: [.string]) == nil,
            let type = board.availableType(from: Array(Self.types.dropFirst())),
            let data = board.data(forType: type)
        else { return [] }
        let ext = type == .pdf ? "pdf" : type == Self.jpeg ? "jpg" : "png"
        let url = DraftShelf.root.appendingPathComponent(
            "붙여넣기-\(UUID().uuidString.prefix(12)).\(ext)")
        if type == .tiff {
            guard let src = CGImageSourceCreateWithData(data as CFData, nil),
                let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)
            else { throw CocoaError(.fileReadCorruptFile) }
            CGImageDestinationAddImageFromSource(dest, src, 0, nil)
            guard CGImageDestinationFinalize(dest) else {
                try? FileManager.default.removeItem(at: url)
                throw CocoaError(.fileWriteUnknown)
            }
        } else {
            try data.write(to: url, options: .withoutOverwriting)
        }
        generated.insert(url)
        return [url]
    }
}

final class RequestTextView: NSTextView {
    lazy var commands = ComposerCommands(self)
    override func viewWillMove(toWindow newWindow: NSWindow?) {
        if newWindow != window { commands.reset() }
        super.viewWillMove(toWindow:newWindow)
    }
    override func keyDown(with event:NSEvent) {
        if !hasMarkedText(), commands.handle(event) { return }
        super.keyDown(with:event)
    }
    var receive: ((NSPasteboard) -> Void)?
    var focusChanged: ((Bool) -> Void)?
    override var readablePasteboardTypes: [NSPasteboard.PasteboardType] {
        PasteFiles.types + super.readablePasteboardTypes
    }
    override func paste(_ sender: Any?) { pasteContents(.general) }
    func pasteContents(_ board: NSPasteboard) {
        guard isEditable else { return }
        if board.availableType(from: [.fileURL]) != nil
            || (board.availableType(from: [.string]) == nil && board.availableType(from: PasteFiles.types) != nil)
        {
            receive?(board)
        } else if let text = board.string(forType: .string) {
            insertText(text, replacementRange: selectedRange())
        } else {
            super.paste(nil)
        }
    }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        if isEditable, sender.draggingPasteboard.availableType(from: [.fileURL]) != nil {
            receive?(sender.draggingPasteboard)
            return true
        }
        return super.performDragOperation(sender)
    }
    override func becomeFirstResponder() -> Bool {
        let ok = super.becomeFirstResponder()
        if ok { focusChanged?(true) }
        return ok
    }
    override func resignFirstResponder() -> Bool {
        let ok = super.resignFirstResponder()
        if ok { commands.reset(); focusChanged?(false) }
        return ok
    }
}

struct RequestEditor: NSViewRepresentable {
    @Binding var text: String
    @Binding var typing: Bool
    let draft: Studio.Draft
    let scope: String
    let receive: (NSPasteboard) -> Void
    final class Coordinator: NSObject, NSTextViewDelegate {
        weak var draft: Studio.Draft?
        func textViewDidChangeSelection(_ notification: Notification) {
            (notification.object as? RequestTextView)?.commands.schedule()
            if let v = notification.object as? NSTextView, !v.hasMarkedText(), v.string == draft?.text {
                draft?.cursor = v.selectedRange().location
            }
        }
        var value: Binding<String>
        init(_ value: Binding<String>) { self.value = value }
        func textDidChange(_ notification: Notification) {
            (notification.object as? RequestTextView)?.commands.schedule()
            if let view = notification.object as? NSTextView, value.wrappedValue != view.string {
                value.wrappedValue = view.string
            }
        }
    }
    func makeCoordinator() -> Coordinator { Coordinator($text) }
    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSScrollView()
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        let view = RequestTextView(frame: scroll.contentView.bounds)
        draft.pasted.editor = view
        view.isRichText = false
        view.importsGraphics = false
        view.drawsBackground = false
        view.font = .systemFont(ofSize: 15)
        view.textColor = .textColor
        view.insertionPointColor = .textColor
        view.allowsUndo = true
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.isVerticallyResizable = true
        view.isHorizontallyResizable = false
        view.autoresizingMask = [.width]
        view.textContainer?.widthTracksTextView = true
        context.coordinator.draft = draft
        view.delegate = context.coordinator
        view.focusChanged = { [binding = $typing] active in DispatchQueue.main.async { binding.wrappedValue = active }
        }
        scroll.documentView = view
        DispatchQueue.main.async { [weak view] in
            if let view, view.isEditable { view.window?.makeFirstResponder(view) }
        }
        return scroll
    }
    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let view = scroll.documentView as? RequestTextView else { return }
        view.commands.solo = draft.solo?.provider
        view.commands.scope = scope
        view.isEditable = context.environment.isEnabled
        if !view.isEditable {view.commands.reset()}
        view.receive = receive
        if !view.hasMarkedText(), view.string != text {
            let caret = view.string.isEmpty ? min(max(0, draft.cursor), text.utf16.count) : text.utf16.count
            if !view.string.isEmpty && text.hasPrefix(view.string) && view.isEditable {
                let start = view.string.utf16.count
                view.insertText(
                    (text as NSString).substring(from: start), replacementRange: NSRange(location: start, length: 0))
            } else {
                view.string = text
                if text.isEmpty { view.undoManager?.removeAllActions(withTarget: view) }
            }
            view.setSelectedRange(NSRange(location: caret, length: 0))
            view.scrollRangeToVisible(view.selectedRange())
        }
    }
}

/// Says which file stopped an attachment. The contents never appear here.
enum SourceIssue: LocalizedError {
    case unreadable(String), secret(String), sources, assets, empty, changed(String)
    var errorDescription: String? {
        switch self {
        case .unreadable(let path): return String(format: tr("읽을 수 없는 항목이 있습니다: %@ · 권한을 확인하세요."), path)
        case .secret(let path): return String(format: tr("인증 키로 보이는 내용이 있습니다: %@ · 값을 지운 후 다시 첨부하세요."), path)
        case .sources: return tr("소스 폴더 한도를 넘었습니다. 최대 2,000개 · 텍스트 12 MiB")
        case .assets: return tr("이미지와 미디어 한도를 넘었습니다. 최대 512 MiB")
        case .empty: return tr("첨부할 수 있는 소스 파일이 없습니다.")
        case .changed(let path): return String(format: tr("확인하는 동안 바뀐 파일이 있습니다: %@ · 다시 첨부하세요."), path)
        }
    }
}

struct SourceFolder {
    let excluded: [String]
    let names: [String]
    private let header: Data
    private let assets: [(url: URL, size: Int)]
    /// The list is shown to the user first. Large media stays on disk until `write`.
    init(_ folder: URL) throws {
        let root = folder.resolvingSymlinksInPath().standardizedFileURL
        let keys: Set<URLResourceKey> = [.isPackageKey,.isDirectoryKey,.isSymbolicLinkKey,.isRegularFileKey,.fileSizeKey]
        var unreadable: String?
        func path(_ url: URL) -> String? {
            // The enumerator may spell a parent differently (/var and /private/var). Never resolve the item itself.
            let full = url.deletingLastPathComponent().resolvingSymlinksInPath().standardizedFileURL.appendingPathComponent(url.lastPathComponent).path
            guard full.hasPrefix(root.path + "/") else { return nil }
            return String(full.dropFirst(root.path.count+1)).precomposedStringWithCanonicalMapping
        }
        guard let items = FileManager.default.enumerator(at: root, includingPropertiesForKeys: Array(keys),
            options: [.skipsHiddenFiles], errorHandler: { url,_ in unreadable = path(url) ?? url.lastPathComponent; return false })
        else { throw SourceIssue.unreadable(folder.lastPathComponent) }
        var sources = [String:String](), size = 0, total = 0
        var omitted = [String](), media = [String:(url: URL, size: Int)]()
        func omit(_ relative: String, _ reason: String) { omitted.append(relative + " — " + tr(reason)) }
        let binary = Set("tflite onnx wasm mp4 webm mp3 wav jpg jpeg png webp gif woff woff2 zip".split(separator:" ").map(String.init))
        let extensions = Set("rb py js jsx ts tsx mjs cjs go rs swift java kt kts c cc cpp h hpp cs html css scss vue svelte sh sql md txt json yaml yml toml xml proto dart gradle pbxproj xcscheme storyboard xib csproj sln php r m mm graphql prisma cmake csv tsv geojson sha256 command svg".split(separator:" ").map(String.init))
        for case let url as URL in items {
            let name = url.lastPathComponent
            let info = try url.resourceValues(forKeys: keys)
            guard let relative = path(url) else { throw SourceIssue.changed(name) }
            let ext = url.pathExtension.lowercased()
            func skip(_ reason: String) { omit(relative, reason); if info.isDirectory == true { items.skipDescendants() } }
            if info.isSymbolicLink == true { skip("링크"); continue }
            if relative.utf8.count > 180 { skip("경로가 너무 김"); continue }
            // Keep these two patterns equal to runner/src/rules.rs.
            if name.precomposedStringWithCanonicalMapping.range(of: #"^[\p{L}\p{N}_@(\[][\p{L}\p{N} ._@+()\[\]-]*$"#,options:.regularExpression) == nil {
                skip("지원하지 않는 이름"); continue
            }
            if name.lowercased().range(of: #"secret|credential|password|private[_-]?key|token|^google-services.json$"#,options:.regularExpression) != nil {
                skip("민감정보로 보이는 이름"); continue
            }
            if name.lowercased().range(of: #"^(vendor|node_modules|dist|build|coverage|fixtures_private|package-lock.json|pnpm-lock.yaml|yarn.lock)$"#,options:.regularExpression) != nil {
                skip("생성된 파일"); continue
            }
            if info.isDirectory == true {
                if ext != "xcodeproj" && (info.isPackage == true || ["app","framework","bundle","xcarchive","xcassets","xcuserdata","xcworkspace"].contains(ext)) {
                    skip("패키지")
                }
                continue
            }
            let isAsset = binary.contains(ext)
            guard info.isRegularFile == true, isAsset || extensions.contains(ext) || ["Gemfile","Dockerfile","Makefile","Info.plist","go.mod","go.sum"].contains(name),
                  url.resolvingSymlinksInPath().standardizedFileURL.path.hasPrefix(root.path + "/")
            else { skip("지원하지 않는 형식"); continue }
            guard sources[relative] == nil, media[relative] == nil else { throw SourceIssue.changed(relative) }
            guard sources.count + media.count < 2000 else { throw SourceIssue.sources }
            let length = info.fileSize ?? 0
            if isAsset {
                total += length
                guard total <= 512*1024*1024 else { throw SourceIssue.assets }
                guard FileManager.default.isReadableFile(atPath: url.path) else { throw SourceIssue.unreadable(relative) }
                media[relative] = (url, length)
                continue
            }
            guard size + length <= 12*1024*1024 else { throw SourceIssue.sources }
            guard let bytes = try? Data(contentsOf:url) else { throw SourceIssue.unreadable(relative) }
            size += bytes.count
            guard size <= 12*1024*1024 else { throw SourceIssue.sources }
            let text = String(decoding: bytes, as: UTF8.self)
            guard text.utf8.elementsEqual(bytes), !bytes.contains(0) else { omit(relative, "UTF-8 텍스트가 아님"); continue }
            guard text.range(of:#"-----BEGIN [A-Z ]*PRIVATE KEY-----|(?:(?<![A-Za-z0-9])sk-|(?:\\[nrt]|\\u[0-9a-fA-F]{4}|%[0-9a-fA-F]{2})sk-|sk-(?:proj-|ant-))[A-Za-z0-9_-]{20,}|github_pat_[A-Za-z0-9_]{20,}|gh[pousr]_[A-Za-z0-9]{25,}|AIza[A-Za-z0-9_-]{30,}"#,options:.regularExpression) == nil else { throw SourceIssue.secret(relative) }
            sources[relative] = text
        }
        if let unreadable { throw SourceIssue.unreadable(unreadable) }
        guard !sources.isEmpty else { throw SourceIssue.empty }
        excluded = omitted.sorted()
        names = (Array(sources.keys) + Array(media.keys)).sorted()
        let order = media.keys.sorted()
        assets = order.map { media[$0]! }
        let data = try JSONSerialization.data(withJSONObject:["sources":sources,"assets":order.map { [$0, media[$0]!.size] as [Any] }])
        guard data.count <= 32*1024*1024 else { throw SourceIssue.sources }
        guard data.count + total + 5 <= 512*1024*1024 else { throw SourceIssue.assets }
        header = Data("LR2\n".utf8) + data + Data([10])
    }

    /// Copy in small blocks and remove the partial file when anything changed meanwhile.
    func write(to url: URL) throws {
        try header.write(to: url, options: .withoutOverwriting)
        do {
            let output = try FileHandle(forWritingTo: url)
            defer { try? output.close() }
            try output.seekToEnd()
            for (source, size) in assets {
                guard let input = try? FileHandle(forReadingFrom: source) else { throw SourceIssue.unreadable(source.lastPathComponent) }
                defer { try? input.close() }
                var left = size
                while left > 0 {
                    let count = try autoreleasepool { () throws -> Int in
                        guard let block = try input.read(upToCount: min(left, 1_048_576)), !block.isEmpty else { return 0 }
                        try output.write(contentsOf: block)
                        return block.count
                    }
                    guard count > 0 else { throw SourceIssue.changed(source.lastPathComponent) }
                    left -= count
                }
                guard try input.read(upToCount: 1)?.isEmpty ?? true else { throw SourceIssue.changed(source.lastPathComponent) }
            }
        } catch {
            try? FileManager.default.removeItem(at: url)
            throw error
        }
    }
}
