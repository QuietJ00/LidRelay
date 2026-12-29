import AppKit
import SwiftUI

typealias PanelState<Value> = SwiftUI.State<Value>
func tr(_ key:String) -> String { NSLocalizedString(key,comment:"") }
struct SoloChoice: Codable {
    let provider,model,effort:String
    let fast:Bool?
    static func label(_ k:String) -> String { ["CODEX":"GPT","ANTIGRAVITY":"Gemini","CLAUDE":"Claude"][k] ?? k }
}
struct BrandMark: View {
    let key:String
    var body: some View { Image(systemName:"sparkles").foregroundStyle(.secondary) }
}
private final class PipeStop: @unchecked Sendable {
    private let lock = NSLock()
    private var handle:FileHandle?
    init(_ file:FileHandle) { handle = file }
    func stop() {
        lock.lock()
        defer { lock.unlock() }
        try? handle?.close()
        handle = nil
    }
}
struct QuickQuestion: Encodable {
    var profile = "balanced"
    var solo:SoloChoice?
    var text = "", context = ""
    let live = true, intent = "aside"
    private struct Response: Decodable { let summary:String; let provider:String? }
    func answerWithProvider() async throws -> (String,String?) {
        let body = try JSONEncoder().encode(self)
        guard text.utf8.count <= 30000,context.utf8.count <= 24000 else { throw CocoaError(.fileReadTooLarge) }
        let input = Pipe(), stop = PipeStop(input.fileHandleForWriting)
        defer { stop.stop() }
        let data = try await withTaskCancellationHandler {
            try await Task.detached { () throws -> Data in
                let p = Process(), out = Pipe()
                let path = ".local/share/lidrelay"
                let dir = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(path)
                p.currentDirectoryURL = dir
                p.executableURL = dir.appendingPathComponent("lidrelay-runner")
                p.arguments = ["menu","plan"]
                p.standardInput = input
                p.standardOutput = out
                p.standardError = FileHandle.nullDevice
                try p.run()
                try input.fileHandleForWriting.write(contentsOf:body + Data([10]))
                let data = try out.fileHandleForReading.readToEnd() ?? Data()
                p.waitUntilExit()
                return data
            }.value
        } onCancel: { stop.stop() }
        try Task.checkCancellation()
        let reply = try JSONDecoder().decode(Response.self,from:data)
        return (reply.summary,reply.provider)
    }
}

final class Host: NSObject, NSApplicationDelegate {
    var capture:Capture?
    let activity = ProcessInfo.processInfo.beginActivity(options:[.userInitiated,.latencyCritical],reason:"LidRelay desktop stream")
    func applicationDidFinishLaunching(_ note:Notification) {
        guard CommandLine.arguments.count == 3, let ch = Channel(CommandLine.arguments[1]) else { exit(1) }
        let c = Capture(ch)
        capture = c
        c.listen()
        if CommandLine.arguments[2] == "test" { c.benchmark();return }
        ch.status("starting")
        present()
        Task { await c.start() }
    }
    func applicationShouldHandleReopen(_ sender:NSApplication,hasVisibleWindows flag:Bool) -> Bool {
        if capture != nil { present() }
        return true
    }
    @MainActor func present() {
        let file = Bundle.main.bundleURL.deletingLastPathComponent().appendingPathComponent("selection.json")
        struct Choice: Decodable { let profile:String; let solo:SoloChoice? }
        var q = QuickQuestion()
        if let data = try? Data(contentsOf:file), let config = try? JSONDecoder().decode(Choice.self,from:data) {
            q.profile = config.profile
            q.solo = config.solo
        }
        DesktopSession.shared.show(q)
    }
}
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let delegate = Host()
app.delegate = delegate
app.run()
