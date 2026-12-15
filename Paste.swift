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

struct SourceFolder {
    let payload: Data
    let names: [String]
    init(_ folder: URL) throws {
        let root = folder.resolvingSymlinksInPath().standardizedFileURL
        let keys: Set<URLResourceKey> = [.isPackageKey,.isDirectoryKey,.isSymbolicLinkKey,.isRegularFileKey,.fileSizeKey]
        guard let items = FileManager.default.enumerator(at: root, includingPropertiesForKeys: Array(keys),
            options: [.skipsHiddenFiles]) else { throw CocoaError(.fileReadNoPermission) }
        var sources = [String:String](), size = 0
        let extensions = Set("rb py js jsx ts tsx mjs cjs go rs swift java kt kts c cc cpp h hpp cs html css scss vue svelte sh sql md txt json yaml yml toml xml proto dart gradle pbxproj xcscheme storyboard xib csproj sln php r m mm graphql prisma cmake".split(separator:" ").map(String.init))
        for case let url as URL in items {
            let name = url.lastPathComponent
            let info = try url.resourceValues(forKeys: keys)
            if info.isDirectory == true && url.pathExtension.lowercased() != "xcodeproj" && (info.isPackage == true || ["app","framework","bundle","xcarchive","xcassets","xcuserdata","xcworkspace"].contains(url.pathExtension.lowercased())) {
                items.skipDescendants()
                continue
            }
            guard info.isSymbolicLink != true, name.range(of: #"^[a-zA-Z0-9_][a-zA-Z0-9_.@+-]*$"#, options:.regularExpression) != nil,
                name.lowercased().range(of: #"secret|credential|password|private[_-]?key|token|^(vendor|node_modules|dist|build|coverage|fixtures_private|google-services.json|package-lock.json|pnpm-lock.yaml|yarn.lock)$"#,options:.regularExpression) == nil
            else { items.skipDescendants(); continue }
            guard info.isRegularFile == true, extensions.contains(url.pathExtension.lowercased()) || ["Gemfile","Dockerfile","Makefile","Info.plist","go.mod","go.sum"].contains(name) else { continue }
            let resolved = url.resolvingSymlinksInPath().standardizedFileURL.path
            guard resolved.hasPrefix(root.path + "/") else { continue }
            let relative = String(resolved.dropFirst(root.path.count+1))
            guard relative.utf8.count <= 180 else { continue }
            size += info.fileSize ?? 0
            guard sources.count < 2000, size <= 12*1024*1024 else { throw CocoaError(.fileReadTooLarge) }
            let bytes = try Data(contentsOf:url)
            guard let text = String(data: bytes,encoding:.utf8), !bytes.contains(0) else { continue }
            guard text.range(of:#"-----BEGIN [A-Z ]*PRIVATE KEY-----|sk-(proj-|ant-)?[A-Za-z0-9_-]{20,}|github_pat_[A-Za-z0-9_]{20,}|gh[pousr]_[A-Za-z0-9]{25,}|AIza[A-Za-z0-9_-]{30,}"#,options:.regularExpression) == nil else { throw CocoaError(.fileReadNoPermission) }
            sources[relative] = text
        }
        guard !sources.isEmpty else { throw CocoaError(.fileReadUnsupportedScheme) }
        names = sources.keys.sorted()
        payload = try JSONEncoder().encode(sources)
    }
}
