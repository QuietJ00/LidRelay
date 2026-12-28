import SwiftUI

/// Requests the user saved to send again. They stay on this Mac, beside the drafts.
@MainActor final class RequestTemplates: ObservableObject {
    struct Item: Codable, Equatable, Identifiable {
        var id = UUID()
        var name: String
        var text: String
    }
    static let limit = 50
    static let shared = RequestTemplates(DraftShelf.root.deletingLastPathComponent().appendingPathComponent("Templates.json"))

    @Published private(set) var items: [Item] = []
    private let url: URL
    /// An unreadable file is never overwritten.
    private(set) var damaged = false

    init(_ url: URL) {
        self.url = url
        guard FileManager.default.fileExists(atPath: url.path) else { return }
        if let data = try? Data(contentsOf: url), let saved = try? JSONDecoder().decode([Item].self, from: data) {
            items = saved
        } else { damaged = true }
    }

    static func title(_ text: String) -> String {
        let line = text.split(whereSeparator: \.isNewline).first.map(String.init) ?? ""
        let clean = line.trimmingCharacters(in: .whitespaces)
        return clean.count > 40 ? String(clean.prefix(40)) + "…" : clean
    }

    /// Returns a reason when the request was not saved.
    func add(_ text: String) -> String? {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return tr("저장할 요청을 입력하세요.") }
        guard !items.contains(where: { $0.text == text }) else { return tr("이미 저장한 요청입니다.") }
        guard items.count < Self.limit else { return tr("템플릿은 50개까지 저장할 수 있습니다.") }
        return store([Item(name: Self.title(text), text: text)] + items)
    }

    func remove(_ id: UUID) -> String? { store(items.filter { $0.id != id }) }

    private func store(_ next: [Item]) -> String? {
        guard !damaged else { return tr("템플릿 파일을 읽을 수 없어 저장하지 않았습니다.") }
        do {
            try JSONEncoder().encode(next).write(to: url, options: .atomic)
            try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
            items = next
            return nil
        } catch { return tr("템플릿을 저장할 수 없습니다.") }
    }
}

struct TemplateMenu: View {
    @ObservedObject var templates: RequestTemplates
    @Binding var text: String
    let report: (String) -> Void

    static func inserted(_ template: String, into text: String) -> String {
        text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? template : text + "\n\n" + template
    }

    var body: some View {
        Menu("요청 템플릿") {
            ForEach(templates.items) { item in
                Button { text = Self.inserted(item.text, into: text) } label: { Text(verbatim: item.name) }
            }
            if !templates.items.isEmpty { Divider() }
            Button("현재 요청 저장") { report(templates.add(text) ?? "") }
                .disabled(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            if !templates.items.isEmpty {
                Menu("삭제") {
                    ForEach(templates.items) { item in
                        Button(role: .destructive) { report(templates.remove(item.id) ?? "") } label: { Text(verbatim: item.name) }
                    }
                }
            }
        }
    }
}
