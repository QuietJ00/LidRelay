import SwiftUI

struct ModelHistory: Decodable, Equatable {
    struct Row: Decodable, Equatable {
        let provider: String, model: String
        let stages: Int, failed: Int, measured: Int
        let input: UInt64, cached: UInt64, output: UInt64
        let seconds: Int?

        /// Tokens are shown only when a CLI reported them.
        var tokens: String {
            measured == 0 ? "—" : (input + output).formatted(.number.notation(.compactName))
        }
        var duration: String {
            guard let seconds else { return "—" }
            return seconds < 60 ? String(format: tr("%d초"), seconds) : String(format: tr("%d분 %d초"), seconds / 60, seconds % 60)
        }
        var detail: String {
            if measured == 0 { return tr("CLI가 토큰 사용량을 보고하지 않았습니다.") }
            var parts = [String(format: tr("입력 %@ · 캐시 %@ · 출력 %@"), input.formatted(), cached.formatted(), output.formatted())]
            if measured < stages { parts.append(String(format: tr("토큰 보고 %d/%d단계"), measured, stages)) }
            return parts.joined(separator: "\n")
        }
    }
    let days: Int, runs: Int, skipped: Int, truncated: Bool
    let models: [Row]
}

/// Which models ran recently, how often they failed and what they reported using.
struct ModelHistoryView: View {
    @PanelState var history: ModelHistory?
    @PanelState private var error = ""
    @PanelState private var loading = false

    private func load() async {
        guard !loading else { return }
        loading = true
        defer { loading = false }
        do {
            let reply = try await libraryCall(["action": "history"])
            guard let next = reply.history else {
                error = tr("실행기를 업데이트하면 기록을 볼 수 있습니다.")
                return
            }
            history = next
            error = ""
        } catch { self.error = error.localizedDescription }
    }

    private func cell(_ text: String, _ width: CGFloat) -> some View {
        Text(verbatim: text).monospacedDigit().lineLimit(1).frame(width: width, alignment: .trailing)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Text("최근 30일 모델별 기록").fontWeight(.semibold)
                if let history {
                    Text(verbatim: String(format: tr("작업 %d개"), history.runs)).foregroundStyle(.secondary)
                }
                Spacer()
                if loading { ProgressView().controlSize(.small) }
                Button { Task { await load() } } label: {
                    Image(systemName: "arrow.clockwise").frame(width: 22, height: 22).contentShape(Rectangle())
                }.buttonStyle(.plain).disabled(loading).help("새로고침").accessibilityLabel("새로고침")
            }
            if !error.isEmpty { Text(verbatim: tr(error)).foregroundStyle(.orange).lineLimit(2) }
            if let history {
                if history.models.isEmpty {
                    Text("최근 30일 동안 실행한 기록이 없습니다.").foregroundStyle(.secondary)
                } else {
                    HStack(spacing: 10) {
                        Text("모델").frame(maxWidth: .infinity, alignment: .leading)
                        cell(tr("단계"), 56)
                        cell(tr("실패·중단"), 84)
                        cell(tr("평균 시간"), 92)
                        cell(tr("토큰"), 72)
                    }.font(.caption).foregroundStyle(.secondary)
                    ScrollView {
                        VStack(spacing: 4) {
                            ForEach(history.models.indices, id: \.self) { index in
                                let row = history.models[index]
                                HStack(spacing: 10) {
                                    BrandMark(key: row.provider)
                                    Text(verbatim: row.model.isEmpty ? tr("기본 모델") : row.model).lineLimit(1).truncationMode(.middle)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                    cell(row.stages.formatted(), 56)
                                    cell(row.failed.formatted(), 84).foregroundStyle(row.failed > 0 ? Color.orange : .secondary)
                                    cell(row.duration, 92)
                                    cell(row.tokens, 72)
                                }.frame(minHeight: 20).help(row.detail).accessibilityElement(children: .combine)
                            }
                        }
                    }.frame(maxHeight: 120).scrollBounceBehavior(.basedOnSize)
                }
                if history.truncated || history.skipped > 0 {
                    Text(verbatim: [history.truncated ? tr("최근 작업 2,000개만 집계했습니다.") : "",
                                    history.skipped > 0 ? String(format: tr("읽지 못한 기록 %d개"), history.skipped) : ""]
                        .filter { !$0.isEmpty }.joined(separator: " · ")).font(.caption).foregroundStyle(.secondary)
                }
            }
        }.font(.callout).task { if history == nil { await load() } }
    }
}
