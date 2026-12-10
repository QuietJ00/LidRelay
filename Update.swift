import AppKit
import Darwin
let fm = FileManager.default
let source = URL(fileURLWithPath: CommandLine.arguments[1])
let target = URL(fileURLWithPath: CommandLine.arguments[2])
let id = CommandLine.arguments[3]
func fail(_ message: String) -> Never {
    fputs(message + "\n", stderr)
    exit(1)
}
func build(_ url: URL) -> Int {
    guard (try? url.resourceValues(forKeys: [.isSymbolicLinkKey]).isSymbolicLink) == false,
          let info = NSDictionary(contentsOf: url.appendingPathComponent("Contents/Info.plist")),
          info["CFBundleIdentifier"] as? String == id,
          info["CFBundleExecutable"] as? String == "LidRelay",
          let number = info["CFBundleVersion"] as? String, let n = Int(number)
    else { fail("LidRelay 설치본을 확인할 수 없습니다. 교체를 중단합니다.") }
    return n
}
let newBuild = build(source)
let existing = fm.fileExists(atPath: target.path)
if existing && build(target) > newBuild { fail("설치된 버전이 더 최신입니다.") }
let running = NSRunningApplication.runningApplications(withBundleIdentifier: id).filter {
    $0.bundleURL?.standardizedFileURL.path == target.standardizedFileURL.path
}
let restart = !running.isEmpty
func launch() -> Bool {
    let proc = Process()
    proc.executableURL = URL(fileURLWithPath: "/usr/bin/open")
    proc.arguments = [target.path]
    do { try proc.run(); proc.waitUntilExit(); return proc.terminationStatus == 0 }
    catch { return false }
}
for app in running { _ = app.terminate() }
let deadline = Date().addingTimeInterval(6)
while running.contains(where: { !$0.isTerminated }) && Date() < deadline {
    RunLoop.current.run(until: Date().addingTimeInterval(0.1))
}
if running.contains(where: { !$0.isTerminated }) { fail("앱을 종료한 뒤 다시 시도하세요.") }
// Both paths share the same volume. Swap the verified bundle in one operation.
func exchange() -> Bool {
    renamex_np(source.path, target.path, UInt32(existing ? RENAME_SWAP : RENAME_EXCL)) == 0
}
guard exchange() else {
    if restart { _ = launch() }
    fail("설치본을 교체하지 못했습니다. 기존 파일은 유지됩니다.")
}
if restart && !launch() {
    if exchange() { _ = launch() }
    fail("앱 재시작에 실패했습니다. 설치 경로를 확인하세요.")
}
NSWorkspace.shared.noteFileSystemChanged(target.path)
print("LidRelay build \(newBuild) · \(target.path)")
