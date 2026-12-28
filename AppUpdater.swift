import AppKit
import CryptoKit

struct UpdateRecord: Codable {
    let app: String, build: Int, sha256: String, signature: Data
    var message: Data { Data("\(app)\n\(build)\n\(sha256)".utf8) }
    func valid(for id: String, current: Int) -> Bool {
        guard app == id, build > current, sha256.range(of:"^[0-9a-f]{64}$",options:.regularExpression) != nil,
              let raw = Data(base64Encoded:"dcnSVHnCj6kbApeXdw/laiw/jbykDjALB+evOirPUI8="),
              let key = try? Curve25519.Signing.PublicKey(rawRepresentation:raw) else { return false }
        return key.isValidSignature(signature,for:message)
    }
    func matches(_ data: Data) -> Bool {
        SHA256.hash(data:data).map { String(format:"%02x",$0) }.joined() == sha256
    }
}

@MainActor final class AppUpdater: ObservableObject {
    static let shared = AppUpdater()
    @Published var busy = false
    @Published var status = ""
    @Published private var staged: URL?
    private var daily: Timer?
    var ready: Bool { staged != nil }
    private var executableHash = ""
    private var manualInstall = false
    private nonisolated static let root = "https://github.com/QuietJ00/LidRelay/releases/latest/download/"
    enum Issue: Error { case invalid, unavailable }

    private nonisolated static func get(_ id: String, archive: Bool) async throws -> Data? {
        let limit = archive ? 64*1024*1024 : 4096
        #if PERSONAL_CHANNEL
        let (bytes,_) = fetch(archive ? "upgrade zip" : "upgrade json")
        guard let bytes, bytes.count <= limit else { throw Issue.invalid }
        return bytes.isEmpty ? nil : bytes
        #else
        let url = URL(string:root + id + (archive ? ".zip" : ".json"))!
        let session = URLSession(configuration:.ephemeral)
        defer { session.finishTasksAndInvalidate() }
        let (file,answer) = try await session.download(from:url)
        guard let http = answer as? HTTPURLResponse, http.url?.scheme=="https" else { throw Issue.unavailable }
        if http.statusCode==404 { return nil }
        guard http.statusCode==200, let n = try file.resourceValues(forKeys:[.fileSizeKey]).fileSize,
              n <= limit else { throw Issue.invalid }
        return try Data(contentsOf:file)
        #endif
    }

    private nonisolated static func prepare(_ id:String, _ target:URL, _ build:Int) async throws -> (URL, String)? {
        guard let metadata = try await get(id,archive:false) else { throw Issue.unavailable }
        let info = try JSONDecoder().decode(UpdateRecord.self,from:metadata)
        guard info.valid(for:id,current:0) else { throw Issue.invalid }
        guard info.build > build else { return nil }
        guard let data = try await get(id,archive:true), info.matches(data) else { throw Issue.invalid }
        let fm = FileManager.default
        let temp = target.deletingLastPathComponent().appendingPathComponent(".lr-" + UUID().uuidString)
        try fm.createDirectory(at:temp,withIntermediateDirectories:false,attributes:[.posixPermissions:0o700])
        do {
            let zip = temp.appendingPathComponent("update.zip")
            try data.write(to:zip,options:.withoutOverwriting)
            func run(_ command:String,_ arguments:[String]) throws {
                let p = Process()
                p.executableURL = URL(fileURLWithPath:command)
                p.arguments = arguments
                try p.run()
                p.waitUntilExit()
                if p.terminationStatus != 0 { throw Issue.invalid }
            }
            try run("/usr/bin/ditto",["-x","-k",zip.path,temp.path])
            try fm.removeItem(at:zip)
            let candidate = temp.appendingPathComponent(target.lastPathComponent)
            guard candidate.resolvingSymlinksInPath().path == candidate.standardizedFileURL.path,
                  let plist = NSDictionary(contentsOf:candidate.appendingPathComponent("Contents/Info.plist")),
                  plist["CFBundleIdentifier"] as? String == id,
                  plist["CFBundleVersion"] as? String == String(info.build) else { throw Issue.invalid }
            try run("/usr/bin/codesign",["--verify","--deep","--strict",candidate.path])
            let binary = try Data(contentsOf:candidate.appendingPathComponent("Contents/MacOS/LidRelay"))
            return (candidate, SHA256.hash(data:binary).map { String(format:"%02x",$0) }.joined())
        } catch {
            try? fm.removeItem(at:temp)
            throw error
        }
    }
    func check(manual: Bool = false) {
        guard !busy, staged == nil, let id=Bundle.main.bundleIdentifier,
              let build=Int(Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? "") else { return }
        busy = true
        status = ""
        Task {
            defer { busy = false }
            do {
                guard let (candidate, digest) = try await Self.prepare(id,Bundle.main.bundleURL,build) else {
                    status = manual ? tr("최신 버전입니다.") : ""
                    return
                }
                if manual {
                    let prompt = NSAlert()
                    prompt.messageText = tr("종료할 때 업데이트를 설치할까요?")
                    prompt.addButton(withTitle:tr("설치"))
                    prompt.addButton(withTitle:tr("취소"))
                    if prompt.runModal() != .alertFirstButtonReturn {
                        try? FileManager.default.removeItem(at:candidate.deletingLastPathComponent())
                        status = ""
                        return
                    }
                }
                if !manual && !UserDefaults.standard.bool(forKey:"automaticUpdates") {
                    try? FileManager.default.removeItem(at:candidate.deletingLastPathComponent())
                    return
                }
                executableHash = digest
                staged = candidate
                manualInstall = manual
                status = tr("설치 준비 완료 · 앱 종료 시 적용")
                cancelAutomatic()
            } catch Issue.unavailable { status = tr("배포된 업데이트 정보를 찾을 수 없습니다.") }
            catch { status = tr("연결 또는 서명 검증 실패 · 기존 앱을 유지합니다.") }
        }
    }
    func cancelAutomatic() {
        if let staged, !manualInstall, !UserDefaults.standard.bool(forKey:"automaticUpdates") {
            try? FileManager.default.removeItem(at:staged.deletingLastPathComponent())
            self.staged = nil
            status = ""
        }
    }
    func installOnExit() {
        guard let staged, let id = Bundle.main.bundleIdentifier,
              let helper = Bundle.main.url(forAuxiliaryExecutable:"InstallUpdate") else { return }
        let p = Process()
        p.executableURL = helper
        p.arguments = [staged.path, Bundle.main.bundleURL.path, id, String(ProcessInfo.processInfo.processIdentifier), executableHash]
        let info = NSDictionary(contentsOf: staged.appendingPathComponent("Contents/Info.plist"))
        UserDefaults.standard.set(Int(info?["CFBundleVersion"] as? String ?? ""), forKey: Self.pendingKey)
        try? p.run()
    }
    static let pendingKey = "pendingUpdateBuild"
    /// The update installs after the app has quit, so the next launch is the first chance to report a failure.
    static func failedInstall(_ defaults: UserDefaults, build: Int) -> Bool {
        guard let pending = defaults.object(forKey: pendingKey) as? Int else { return false }
        defaults.removeObject(forKey: pendingKey)
        return build < pending
    }
    func start() {
        let build = Int(Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? "") ?? 0
        let failed = Self.failedInstall(.standard, build: build)
        if failed { status = tr("지난 종료 때 업데이트를 적용하지 못했습니다. 다시 확인하세요.") }
        // After a failure wait for the user, or the same update would fail at every quit.
        if !failed && UserDefaults.standard.bool(forKey: "automaticUpdates") { check() }
        // The app often stays open for weeks.
        daily = Timer.scheduledTimer(withTimeInterval: 24 * 3600, repeats: true) { _ in
            Task { @MainActor in
                if UserDefaults.standard.bool(forKey: "automaticUpdates") { AppUpdater.shared.check() }
            }
        }
    }
}
