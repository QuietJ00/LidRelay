import AppKit
import UniformTypeIdentifiers

/// A conversation as a Markdown document the user can keep outside LidRelay.
enum Transcript {
    /// The worker sends at most this many characters of one answer.
    static let answerLimit = 48_000

    /// Longer than any run of backticks inside, so the text cannot close its own block.
    static func fence(_ text: String) -> String {
        var longest = 0, run = 0
        for character in text {
            run = character == "`" ? run + 1 : 0
            longest = max(longest, run)
        }
        return String(repeating: "`", count: max(3, longest + 1))
    }

    static func markdown(title: String, turns: [Turn]) -> String {
        let heading = title.split(whereSeparator: \.isNewline).joined(separator: " ")
        var parts = ["# " + (heading.isEmpty ? tr("작업") : heading)]
        for (index, turn) in turns.enumerated() {
            parts.append("## \(index + 1). " + tr("요청"))
            // Requests are typed text, not Markdown: keep every character as it was sent.
            let mark = fence(turn.request)
            parts.append(turn.request.isEmpty ? tr("내용 없음") : mark + "text\n" + turn.request + "\n" + mark)
            if !turn.attachments.isEmpty {
                parts.append(tr("첨부 파일") + "\n\n" + turn.attachments.map(item).joined(separator: "\n"))
            }
            for text in turn.steering ?? [] where !text.isEmpty {
                let mark = fence(text)
                parts.append("### " + tr("추가 요청") + "\n\n" + mark + "text\n" + text + "\n" + mark)
            }
            parts.append("### " + tr("답변"))
            parts.append(turn.answer.isEmpty ? tr("내용 없음") : turn.answer)
            if turn.answer.count >= answerLimit { parts.append("> " + tr("긴 답변은 앞부분만 포함됩니다.")) }
            if let issue = turn.issue, !issue.isEmpty {
                parts.append("> " + issue.split(whereSeparator: \.isNewline).joined(separator: "\n> "))
            }
            if !turn.files.isEmpty {
                parts.append(tr("결과 파일") + "\n\n" + turn.files.map { item($0.name) }.joined(separator: "\n"))
            }
        }
        return parts.joined(separator: "\n\n") + "\n"
    }

    private static func item(_ name: String) -> String {
        let name = name.split(whereSeparator: \.isNewline).joined(separator: " ")
        let mark = name.contains("`") ? "``" : "`"
        return "- " + mark + (mark.count > 1 ? " " + name + " " : name) + mark
    }

    static func fileName(_ title: String) -> String {
        let blocked = CharacterSet(charactersIn: "/:\\").union(.controlCharacters).union(.newlines)
        let clean = title.components(separatedBy: blocked).joined(separator: " ")
            .trimmingCharacters(in: CharacterSet(charactersIn: ". ").union(.whitespaces))
        return (clean.isEmpty ? "LidRelay" : String(clean.prefix(60))) + ".md"
    }

    @MainActor static func export(_ conversation: Conversation, model: Studio) async {
        do {
            let reply = try await libraryCall(["action": "timeline", "thread": conversation.thread])
            guard let turns = reply.turns, !turns.isEmpty else {
                model.error = tr("내보낼 대화가 없습니다.")
                return
            }
            let panel = NSSavePanel()
            panel.nameFieldStringValue = fileName(conversation.title)
            panel.allowedContentTypes = [UTType(filenameExtension: "md") ?? .plainText]
            panel.message = tr("대화를 이 Mac에 Markdown 파일로 저장합니다. 결과 파일은 이름만 포함됩니다.")
            guard panel.runModal() == .OK, let url = panel.url else { return }
            try Data(markdown(title: conversation.title, turns: turns).utf8).write(to: url, options: .atomic)
        } catch { model.error = error.localizedDescription }
    }
}
