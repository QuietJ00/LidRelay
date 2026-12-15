import AppKit

enum Endpoint {
    #if LOCAL_ONLY
    static let name = "LidRelay Local"
    static let hostLabel = "이 Mac"
    static let device = "laptopcomputer"
    static let command = "lidrelay-local"
    static let storage = name
    #else
    static let name = "LidRelay"
    static let hostLabel = "원격 Mac"
    static let device = "macmini"
    static let command = "lidrelay"
    // Pin the destination for the process lifetime so queued work never changes hosts.
    static let host = savedHost
    static var savedHost: String? { validated(UserDefaults.standard.string(forKey: "sshHost") ?? "") }
    static let storage = name + "/" + (host ?? "_setup")
    static func validated(_ value: String) -> String? {
        guard value.range(of: #"\A[A-Za-z0-9][A-Za-z0-9._-]{0,127}\z"#, options: .regularExpression) != nil else { return nil }
        return value
    }

    @MainActor static func configure(initial: Bool = false) {
        NSApp.activate(ignoringOtherApps: true)
        let alert = NSAlert()
        alert.messageText = tr("작업을 실행할 Mac")
        alert.informativeText = tr("터미널에서 연결을 확인한 SSH 호스트 별칭을 입력하세요. 사용자와 키는 ~/.ssh/config에서 읽습니다. 변경하면 앱을 종료합니다.")
        if initial { alert.informativeText = tr("터미널에서 연결을 확인한 SSH 호스트 별칭을 입력하세요. 계정과 키는 ~/.ssh/config에서 읽습니다.") }
        let field = NSTextField(string: savedHost ?? "")
        field.placeholderString = "예: studio"
        field.frame.size = NSSize(width: 300, height: 24)
        alert.accessoryView = field
        alert.window.initialFirstResponder = field
        alert.addButton(withTitle: initial ? "연결" : "저장 후 종료")
        alert.addButton(withTitle: tr("취소"))
        while alert.runModal() == .alertFirstButtonReturn {
            if let value = validated(field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)) {
                guard value != savedHost else { return }
                UserDefaults.standard.set(value, forKey: "sshHost")
                if !initial { NSApp.terminate(nil) }
                return
            }
            alert.informativeText = tr("영문 또는 숫자로 시작하는 SSH 별칭을 입력하세요. 점, 밑줄, 하이픈을 사용할 수 있습니다.")
        }
    }
    #endif

    static func prepare(_ process: Process, mode: String) -> String? {
        let valid = #"\A(session|jobs|upgrade (json|zip)|plan|models|toolchain|capabilities|projects|action|submit|download|usage( (CLAUDE|CODEX|ANTIGRAVITY)(,(CLAUDE|CODEX|ANTIGRAVITY))*)?|(?:screen|baseline) dev-[0-9]{8}-[0-9]{6}-[a-f0-9]{6} (?:[0-9]|1[01])|(?:recording|detail|stream) dev-[0-9]{8}-[0-9]{6}-[a-f0-9]{6})\z"#
        guard mode.range(of: valid, options: .regularExpression) != nil else { return "잘못된 작업 요청" }
        #if LOCAL_ONLY
        let base = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".local/share/lidrelay-local")
        let python = base.appendingPathComponent("doc-runtime/bin/python")
        let script = mode == "submit" ? "menu-submit.py" : "lidrelay-runner"
        guard mode != "submit" || FileManager.default.isExecutableFile(atPath: python.path),
              FileManager.default.isReadableFile(atPath: base.appendingPathComponent(script).path)
        else { return "로컬 실행기 설치 필요 · bash setup.sh local" }
        process.currentDirectoryURL = base
        process.executableURL = mode == "submit" ? python : base.appendingPathComponent(script)
        process.arguments = mode == "submit" ? ["-I", "-B", "menu-submit.py"] :
            ["menu"] + mode.split(separator: " ").map(String.init)
        #else
        guard let host else { return "설정에서 SSH 호스트를 지정하세요" }
        let base = "~/.local/share/lidrelay"
        let remote = mode == "submit" ? "\(base)/doc-runtime/bin/python -I -B \(base)/menu-submit.py" :
            "\(base)/lidrelay-runner menu " + mode
        process.executableURL = URL(fileURLWithPath: "/usr/bin/ssh")
        process.arguments = ["-T", "-oBatchMode=yes", "-oConnectTimeout=5", "-oConnectionAttempts=1",
            "-oServerAliveInterval=6", "-oServerAliveCountMax=2", "-oStrictHostKeyChecking=yes",
            "-oForwardAgent=no", "-oClearAllForwardings=yes", "--", host, remote]
        #endif
        return nil
    }
}
