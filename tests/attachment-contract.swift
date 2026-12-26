import Foundation

/// Source folders and uploads. Uses synthetic files in a temporary folder only.
func checkAttachmentContract() throws {
    let fm = FileManager.default
    let base = fm.temporaryDirectory.appendingPathComponent("lidrelay-attach-" + UUID().uuidString)
    let root = base.appendingPathComponent("내 프로젝트")
    defer { try? fm.removeItem(at: base) }
    func put(_ path: String, _ data: Data) throws {
        let url = root.appendingPathComponent(path)
        try fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try data.write(to: url)
    }
    func issue(_ body: () throws -> Void) -> String {
        do { try body(); return "" } catch { return error.localizedDescription }
    }
    let media = Data((0..<2_500_000).map { UInt8(truncatingIfNeeded: $0 &* 31) })
    try put("app/(shop)/[slug]/page.tsx", Data("export default 1".utf8))
    try put("자료/측정 결과.csv", Data("a,b".utf8))
    try put("public/clip.mp4", media)
    try put("node_modules/x/index.js", Data("1".utf8))
    try put("tokens.css", Data("a{}".utf8))
    let source = try SourceFolder(root)
    precondition(source.names == ["app/(shop)/[slug]/page.tsx", "public/clip.mp4", "자료/측정 결과.csv"], "\(source.names)")
    // Every exclusion says why.
    precondition(source.excluded.count == 2 && source.excluded.allSatisfy { $0.contains(" — ") }, "\(source.excluded)")

    let output = base.appendingPathComponent("bundle")
    try source.write(to: output)
    let bytes = try Data(contentsOf: output)
    precondition(bytes.starts(with: Data("LR2\n".utf8)) && bytes.suffix(media.count) == media)
    let end = bytes[4...].firstIndex(of: 10)!
    let header = try JSONSerialization.jsonObject(with: bytes[4..<end]) as! [String: Any]
    precondition((header["sources"] as! [String: String])["자료/측정 결과.csv"] == "a,b")
    precondition(bytes.count == end + 1 + media.count)

    // A file that changes after the review must not be sent half old and half new.
    try put("public/clip.mp4", media.dropLast(9))
    let partial = base.appendingPathComponent("partial")
    precondition(issue { try source.write(to: partial) }.contains("clip.mp4"))
    precondition(!fm.fileExists(atPath: partial.path))

    // The message names the file and never repeats the value.
    let key = "sk-" + String(repeating: "a", count: 30)
    try put("config.js", Data("const k='\(key)'".utf8))
    let message = issue { _ = try SourceFolder(root) }
    precondition(message.contains("config.js") && !message.contains(key), message)
    try put("config.js", Data("task-list-item-checkbox-for-every-row".utf8))
    precondition(issue { _ = try SourceFolder(root) }.isEmpty)

    // The worker may exit before a large upload ends. This used to terminate the app.
    let process = Process(), input = uploadPipe()
    process.executableURL = URL(fileURLWithPath: "/usr/bin/true")
    process.standardInput = input
    try process.run()
    process.waitUntilExit()
    try input.fileHandleForReading.close()
    precondition(!issue { try input.fileHandleForWriting.write(contentsOf: media) }.isEmpty)
    print("PASS source folders, exclusions and interrupted uploads")
}
