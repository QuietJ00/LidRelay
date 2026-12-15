import Foundation

enum GitHubRepo {
    static func name(_ request: String) -> String? {
        let pattern = #"(?i)^\s*(?:깃허브|github)(?:에)?\s+(?:테스트용\s+)?비공개\s+(?:레포(?:지토리)?|저장소)(?:를)?\s+["']?([A-Za-z0-9][A-Za-z0-9_.-]{0,99})["']?(?:을|를)?\s+(?:생성|만들)(?:해|어)?\s*(?:줘|주세요)?[.!]?\s*$"#
        guard let match = try? NSRegularExpression(pattern: pattern).firstMatch(
            in: request, range: NSRange(request.startIndex..., in: request)),
              let part = Range(match.range(at: 1), in: request) else { return nil }
        let result = String(request[part])
        return result.hasSuffix(".") || result.lowercased().hasSuffix(".git") ? nil : result
    }

    private static func api(_ arguments: [String]) throws -> [String: Any] {
        let fm = FileManager.default
        let paths = [fm.homeDirectoryForCurrentUser.appendingPathComponent(".local/bin/gh").path,
                     "/opt/homebrew/bin/gh", "/usr/local/bin/gh"]
        guard let path = paths.first(where: { fm.isExecutableFile(atPath: $0) }) else {
            throw Submission.Issue(detail: "GitHub CLI 설치가 필요합니다.")
        }
        let process = Process()
        let output = Pipe()
        var env = ProcessInfo.processInfo.environment
        env["GH_HOST"] = "github.com"
        env["GH_PROMPT_DISABLED"] = "1"
        env["GH_NO_UPDATE_NOTIFIER"] = "1"
        env["GH_TOKEN"] = nil
        env["GITHUB_TOKEN"] = nil
        process.environment = env
        process.executableURL = URL(fileURLWithPath: path)
        process.arguments = ["api", "--hostname", "github.com"] + arguments
        process.standardInput = FileHandle.nullDevice
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        try process.run()
        let data = output.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0,
              let result = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw Submission.Issue(detail: "GitHub 요청 실패 · 계정 권한과 중복 이름을 확인하세요.")
        }
        return result
    }

    static func create(_ request: String) throws -> String {
        guard let repo = name(request) else {
            throw Submission.Issue(detail: "예시  깃허브에 비공개 레포 my-project 만들어줘")
        }
        guard let user = try? api(["user"])["login"] as? String,
              user.range(of: #"^[A-Za-z0-9-]+$"#, options: .regularExpression) != nil else {
            throw Submission.Issue(detail: "GitHub 인증이 필요합니다.")
        }
        let created = try api(["--method", "POST", "user/repos", "-f", "name=\(repo)",
                               "-F", "private=true", "-F", "auto_init=false"])
        let verified = try api(["repos/\(user)/\(repo)"])
        guard let id = created["id"] as? NSNumber, verified["id"] as? NSNumber == id,
              verified["private"] as? Bool == true, verified["visibility"] as? String == "private",
              verified["full_name"] as? String == "\(user)/\(repo)" else {
            throw Submission.Issue(detail: "저장소 생성 후 공개 범위를 확인하지 못했습니다.")
        }
        return "https://github.com/\(user)/\(repo)"
    }
}
