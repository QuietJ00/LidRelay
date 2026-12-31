import SwiftUI

struct WorkOptions: Codable {
    var solo: SoloChoice?
    var goals: [String] = []
    var tokenThreshold: Int?
    var minutes = 60, calls = 20
    var debate = false, fork = false
}

struct MissionReport: Decodable {
    struct Goal: Decodable { let title: String, evidence: String? }
    struct Opinion: Decodable { let name, idea: String; let reply: String? }
    let items: [Goal]?, opinions: [Opinion]?
    let used, limit, minutes: Int?
    let profile, reason: String?
    var note: String? = nil
}

struct MissionSummary: View {
    let report: MissionReport
    var body: some View {
        VStack(alignment: .leading, spacing: 9) {
            if let reason = report.reason {
                HStack {
                    Text("Auto").foregroundStyle(.secondary)
                    Text(report.profile?.capitalized ?? "")
                    Spacer()
                    Text(tr(reason == "complex" ? "복합 요청" : reason == "short" ? "간단한 요청" : "일반 요청"))
                        .foregroundStyle(.secondary)
                }
            }
            if let items = report.items, !items.isEmpty {
                DisclosureGroup {
                    ForEach(items.indices, id: \.self) { i in
                        VStack(alignment: .leading, spacing: 3) {
                            Label(items[i].title, systemImage: items[i].evidence == nil ? "circle" : "checkmark.circle")
                            if let evidence = items[i].evidence {
                                Text(verbatim: evidence).foregroundStyle(.secondary).textSelection(.enabled)
                            }
                        }.frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 3)
                    }
                } label: {
                    HStack {
                        Text("목표 검증")
                        Spacer()
                        Text("\(items.filter { $0.evidence != nil }.count) / \(items.count)").monospacedDigit()
                    }
                }
            }
            if let note = report.note { Text(tr(note)).foregroundStyle(.secondary) }
            if let notes = report.opinions, !notes.isEmpty {
                DisclosureGroup("교차 토론") {
                    ForEach(notes, id: \.name) { note in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(note.name).fontWeight(.medium)
                            Text(verbatim: note.idea)
                            if let reply = note.reply { Text(verbatim: reply).foregroundStyle(.secondary) }
                        }.frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 5).textSelection(.enabled)
                    }
                }
            }
            if let used = report.used, let limit = report.limit {
                Text("모델 호출 \(used)/\(limit) · 한도 \(report.minutes ?? 0)분").foregroundStyle(.secondary)
            }
        }.font(.callout).fixedSize(horizontal: false, vertical: true)
    }
}
