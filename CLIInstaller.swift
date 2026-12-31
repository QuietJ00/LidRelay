import AppKit

enum CLIInstaller: String, CaseIterable {
    case codex, claude, agy

    var source: String {
        switch self {
        case .codex: return "https://releases.openai.com/codex/install.sh"
        case .claude: return "https://downloads.claude.ai/claude-code-releases/bootstrap.sh"
        case .agy: return "https://antigravity.google/cli/install.sh"
        }
    }
    var digest: String {
        switch self {
        case .codex: return "a1b306ce2341477eb7d1394055936020e2e1e2889ef02381b2265b57b37b991d"
        case .claude: return "2c5506d110560bf618bbe88f678f2c2a0047c86a9c6585fc84976120b1de0b44"
        case .agy: return "588bcc376fb7c3ba60f3720bccb3c431644e1e19aebffb32db2be857dcbd15d5"
        }
    }
    var target: String {
        #if LOCAL_ONLY
        return tr(Endpoint.hostLabel)
        #else
        return tr(Endpoint.hostLabel) + " · " + (Endpoint.host ?? "—")
        #endif
    }

    var payload: String {
        #"""
        set -eu
        umask 077
        cd "$HOME"
        export PATH="$HOME/.local/bin:/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin:/usr/local/bin"
        unset CODEX_INSTALL_DIR CODEX_HOME CODEX_RELEASE BASH_ENV ENV
        tool="$HOME/.local/bin/\#(rawValue)"
        if [ -e "$tool" ] || [ -L "$tool" ] || command -v \#(rawValue) >/dev/null; then
            echo "Existing \#(rawValue) detected. Check your installation before retrying." >&2
            exit 1
        fi
        stage=$(/usr/bin/mktemp -d /tmp/lidrelay-cli.XXXXXXXX)
        trap '/bin/rm -f "$stage/setup"; /bin/rmdir "$stage"' EXIT
        echo "LidRelay | \#(source)"
        /usr/bin/curl -q --proto '=https' --fail --show-error --max-time 90 --max-filesize 1048576 --output "$stage/setup" '\#(source)'
        actual=$(/usr/bin/shasum -a 256 "$stage/setup")
        if [ "${actual%% *}" != '\#(digest)' ]; then
            echo "Installer changed. Update LidRelay before retrying." >&2
            exit 1
        fi
        \#(self == .codex ? "/bin/sh" : "/bin/bash") "$stage/setup"
        test -x "$tool"
        "$tool" --version
        echo "To sign in, run: $tool"
        """#
    }

    func script(host: String?) -> String? {
        func quoted(_ value: String) -> String {
            "'" + value.replacingOccurrences(of: "'", with: "'\"'\"'") + "'"
        }
        let command: String
        #if LOCAL_ONLY
        guard host == nil else { return nil }
        command = "/bin/sh -c " + quoted(payload)
        #else
        guard let host, Endpoint.validated(host) == host else { return nil }
        let args = Endpoint.connectionArguments(host).filter { $0 != "-T" }
        command = "/usr/bin/ssh -tt " + args.map(quoted).joined(separator:" ") +
            " " + quoted("/bin/sh -c " + quoted(payload))
        #endif
        return """
        #!/bin/sh
        set -eu
        trap '/usr/bin/touch "$0.done"' EXIT
        \(command)
        /usr/bin/touch "$0.ok"
        """
    }

    enum Failure: Error { case missingHost, failed, timeout }

    @MainActor func launch() async throws {
        #if LOCAL_ONLY
        let body = script(host:nil)
        #else
        let body = script(host:Endpoint.host)
        #endif
        guard let body else { throw Failure.missingHost }
        let fm = FileManager.default
        let dir = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory:true)
        try fm.createDirectory(at:dir, withIntermediateDirectories:false, attributes:[.posixPermissions:0o700])
        defer { try? fm.removeItem(at:dir) }
        let file = dir.appendingPathComponent("LidRelay-Install.command")
        try Data(body.utf8).write(to:file, options:.withoutOverwriting)
        try fm.setAttributes([.posixPermissions:0o700], ofItemAtPath:file.path)
        let terminal = URL(fileURLWithPath:"/System/Applications/Utilities/Terminal.app")
        _ = try await NSWorkspace.shared.open([file], withApplicationAt:terminal, configuration:.init())
        let deadline = ContinuousClock.now + .seconds(1800)
        while !fm.fileExists(atPath:file.path + ".done") {
            guard ContinuousClock.now < deadline else { throw Failure.timeout }
            try await Task.sleep(nanoseconds:500_000_000)
        }
        guard fm.fileExists(atPath:file.path + ".ok") else { throw Failure.failed }
    }
}
