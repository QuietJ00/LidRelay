import CryptoKit
import SwiftUI
import UniformTypeIdentifiers

enum ResultTransfer {
    struct Failure: LocalizedError {
        let message: String
        var errorDescription: String? { message }
    }

    static func download(_ file: PublishedFile, runID: String, index: Int, destination: URL) throws -> URL {
        let manager = FileManager.default
        let parts = file.name.components(separatedBy: "/")
        guard runID.utf8.count == 26,
            runID.range(of: "^dev-[0-9]{8}-[0-9]{6}-[a-f0-9]{6}$", options: .regularExpression) != nil,
            parts.allSatisfy({ !$0.isEmpty && !$0.hasPrefix(".") && !$0.contains(":") && !$0.contains("\\") }),
            file.bytes >= 0, file.bytes <= 512 * 1024 * 1024
        else {
            throw Failure(message: "파일 이름이나 크기를 확인하세요.")
        }
        let request = try JSONSerialization.data(withJSONObject: ["id": runID, "index": index, "sha": file.sha])
        var folder = destination.resolvingSymlinksInPath()
        for part in [Endpoint.name, runID] + parts.dropLast() {
            folder.appendPathComponent(part, isDirectory: true)
            do { try manager.createDirectory(at: folder, withIntermediateDirectories: false) } catch CocoaError
                .fileWriteFileExists
            {}
            let values = try folder.resourceValues(forKeys: [.isSymbolicLinkKey, .isDirectoryKey])
            guard values.isDirectory == true, values.isSymbolicLink == false else {
                throw Failure(message: "다운로드 폴더를 확인하세요.")
            }
        }
        let temporary = folder.appendingPathComponent("." + UUID().uuidString)
        defer { try? manager.removeItem(at: temporary) }
        let fd = open(temporary.path, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW, 0o600)
        guard fd >= 0 else { throw Failure(message: "임시 파일을 만들 수 없습니다.") }
        let handle = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        var sha = SHA256()
        var size = 0
        let (result, issue) = fetch(
            "download", body: request,
            receive: { block in
                size += block.count
                guard size <= file.bytes else { throw Failure(message: "크기 초과") }
                try handle.write(contentsOf: block)
                sha.update(data: block)
            })
        try handle.close()
        guard result != nil else { throw Failure(message: issue ?? "파일을 받을 수 없습니다.") }
        let digest = sha.finalize().map { String(format: "%02x", $0) }.joined()
        guard size == file.bytes, digest == file.sha else {
            throw Failure(message: "파일 검증에 실패했습니다. 새로고침 후 다시 시도하세요.")
        }
        let target = folder.appendingPathComponent(parts.last!)
        for number in 1...999 {
            var url = target
            if number > 1 {
                let ext = target.pathExtension
                let stem = target.deletingPathExtension().lastPathComponent
                url = folder.appendingPathComponent(stem + " (\(number))" + (ext.isEmpty ? "" : "." + ext))
            }
            do {
                try manager.linkItem(at: temporary, to: url)
                return url
            } catch CocoaError.fileWriteFileExists { continue }
        }
        throw Failure(message: "같은 이름의 파일이 너무 많습니다.")
    }
}

@MainActor
final class FileDownloads: ObservableObject {
    static let shared = FileDownloads()
    @Published var active = Set<String>()
    struct Saved {
        let file: PublishedFile
        let url: URL
        let stamp: String
        init(_ file: PublishedFile, _ url: URL) {
            self.file = file
            self.url = url
            stamp = DraftShelf.stamp(url)
        }
        func current(_ candidate: PublishedFile) -> URL? {
            file == candidate && !stamp.isEmpty && stamp == DraftShelf.stamp(url) ? url : nil
        }
    }
    @Published private var saved: [String: Saved] = [:]
    func current(_ run: String, _ index: Int, _ file: PublishedFile) -> URL? {
        saved[run + "-" + String(index)]?.current(file)
    }
    @Published var errors: [String: String] = [:]

    func start(_ indices: [Int], files: [PublishedFile], runID: String) {
        guard active.insert(runID).inserted else { return }
        errors[runID] = nil
        Task {
            defer { active.remove(runID) }
            do {
                let folder = try FileManager.default.url(
                    for: .downloadsDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
                for index in indices {
                    let key = runID + "-" + String(index)
                    let file = files[index]
                    if indices.count > 1, saved[key]?.current(file) != nil { continue }
                    let url = try await Task.detached(priority: .userInitiated) {
                        try ResultTransfer.download(file, runID: runID, index: index, destination: folder)
                    }.value
                    saved[key] = Saved(file, url)
                }
            } catch { errors[runID] = error.localizedDescription }
        }
    }
}

struct ResultFiles: View {
    let runID: String
    let files: [PublishedFile]
    var preview: ((Int) -> Void)? = nil
    @ObservedObject private var transfer = FileDownloads.shared
    @PanelState private var expanded = false
    private var busy: Bool { transfer.active.contains(runID) }

    private var savedFiles: [URL] {
        files.indices.compactMap { transfer.current(runID, $0, files[$0]) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(files.first?.working == true ? "진행본" : "결과물").font(.system(size: 12, weight: .semibold))
                if files.count > 1 { Text("\(files.count)").monospacedDigit().foregroundStyle(.secondary) }
                Spacer()
                if busy {
                    ProgressView().controlSize(.mini)
                    Text("다운로드 중").foregroundStyle(.secondary)
                } else if files.count > 1 && savedFiles.count == files.count {
                    Button("Finder에서 보기") { NSWorkspace.shared.activateFileViewerSelecting(savedFiles) }
                        .foregroundStyle(Color.accentColor)
                } else if files.count > 1 {
                    Button("모두 다운로드") { transfer.start(Array(files.indices), files: files, runID: runID) }
                        .foregroundStyle(Color.accentColor)
                }
            }.font(.system(size: 11))
            ForEach(files.indices.prefix(expanded ? files.count : 3), id: \.self) { index in
                fileRow(index)
            }
            if files.count > 3 {
                Button(expanded ? tr("접기") : String(format: tr("파일 %d개 더 보기"), files.count-3)) { expanded.toggle() }
                    .font(.caption).foregroundStyle(.secondary)
            }
            if let issue = transfer.errors[runID] {
                Text(issue).font(.caption).foregroundStyle(.orange).fixedSize(horizontal: false, vertical: true)
            }
        }.textSelection(.disabled)
    }

    private func fileRow(_ index: Int) -> some View {
        let file = files[index]
        let url = transfer.current(runID, index, file)
        let ext = (file.name as NSString).pathExtension.lowercased()
        let symbol: String
        switch ext {
        case "py", "rb", "swift", "ts", "js", "tsx", "html", "css", "json", "sh":
            symbol = "chevron.left.forwardslash.chevron.right"
        case "png", "jpg", "jpeg", "webp": symbol = "photo"
        case "pptx": symbol = "rectangle.on.rectangle"
        case "xlsx", "csv", "tsv": symbol = "tablecells"
        case "zip": symbol = "doc.zipper"
        default: symbol = "doc.text"
        }
        let size = ByteCountFormatter.string(fromByteCount: Int64(file.bytes), countStyle: .file)
        return HStack(spacing: 9) {
            let identity = HStack(spacing: 9) {
                Image(systemName: symbol).font(.system(size: 17, weight: .medium)).frame(width: 30, height: 30)
                    .foregroundStyle(.secondary)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 3) {
                    Text(file.name).font(.system(size: 12, weight: .medium)).lineLimit(2).truncationMode(.middle)
                        .fixedSize(horizontal: false, vertical: true).help(file.name)
                    Text((ext.isEmpty ? "" : ext.uppercased() + "  ·  ") + size + (url == nil ? "" : "  ·  저장 완료"))
                        .font(.system(size: 11)).foregroundStyle(.secondary)
                }.frame(maxWidth: .infinity, alignment: .leading)
            }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            if let preview {
                Button {
                    preview(index)
                } label: {
                    identity
                }.help("오른쪽에서 열기").accessibilityLabel(file.name + " 미리보기")
            } else {
                identity
            }
            if let url {
                Button {
                    NSWorkspace.shared.activateFileViewerSelecting([url])
                } label: {
                    Image(systemName: "folder").frame(width: 26, height: 28).contentShape(Rectangle())
                }.help("Finder에서 보기").accessibilityLabel("Finder에서 보기")
            }
            Button {
                transfer.start([index], files: files, runID: runID)
            } label: {
                Image(systemName: "arrow.down.to.line").font(.system(size: 15, weight: .medium))
                    .frame(width: 28, height: 30).contentShape(Rectangle())
            }.foregroundStyle(Color.primary).disabled(busy)
                .help(url == nil ? "다운로드 폴더에 저장" : "새 사본 다운로드")
                .accessibilityLabel(file.name + " 다운로드")
        }.buttonStyle(.plain).padding(.horizontal, 10).padding(.vertical, 9)
            .background(Color.primary.opacity(0.035), in: RoundedRectangle(cornerRadius: 11))
            .overlay(RoundedRectangle(cornerRadius: 11).stroke(Color.primary.opacity(0.10), lineWidth: 0.8))
    }
}
