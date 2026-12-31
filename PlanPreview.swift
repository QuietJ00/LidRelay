import SwiftUI

final class PreviewPipe: @unchecked Sendable {
    private let lock = NSLock()
    private var writer: FileHandle?
    private var closed = false

    func hold(_ handle: FileHandle) {
        lock.lock()
        defer { lock.unlock() }
        if closed { try? handle.close() } else { writer = handle }
    }

    func close() {
        lock.lock()
        defer { lock.unlock() }
        closed = true
        try? writer?.close()
        writer = nil
    }
}

struct PlanInput: Encodable, Equatable, Identifiable {
    let live = true
    let id = UUID()
    let text, profile: String
    let files: [String]
    let stamps: [String]
    let draftKey, parent, folder: String
    var solo: SoloChoice? = nil
    enum CodingKeys: CodingKey { case text, profile, files, live, solo }

    // Older runners reject this profile instead of rerouting a private plan.
    func encode(to encoder: Encoder) throws {
        var out = encoder.container(keyedBy:CodingKeys.self)
        try out.encode(text,forKey:.text)
        try out.encode(files,forKey:.files)
        try out.encode(live,forKey:.live)
        try out.encode(solo == nil ? profile : "solo",forKey:.profile)
        try out.encodeIfPresent(solo,forKey:.solo)
    }
}

struct PlanReview: View {
    struct Step: Identifiable {
        let id = UUID()
        var text: String
    }
    struct Reply: Decodable {
        let steps, questions: [String]?
        let provider, error: String?
    }
    let input: PlanInput
    let approve: (String, WorkOptions?) -> Bool
    @PanelState private var goalMode = false
    @PanelState private var config = WorkOptions()
    @Environment(\.dismiss) private var dismiss
    @PanelState private var steps: [Step] = []
    @PanelState private var original: [String] = []
    @PanelState private var questions: [String] = []
    @PanelState private var answers: [String] = []
    @PanelState private var provider = ""
    @PanelState private var error = ""
    @PanelState private var attempt = 0
    @PanelState private var loading = true
    @FocusState private var editing: UUID?

    private var approvedRequest: String {
        let items = steps.enumerated().map { "\($0.offset+1). \($0.element.text)" }
        let responses = zip(questions, answers).map { $0 + "\n→ " + $1 }
        return ([input.text, "\n[실행 계획 · 원래 요청과 권한 범위 유지]"] + items + responses).joined(separator: "\n")
    }
    private var valid: Bool {
        !loading && !steps.isEmpty && approvedRequest.utf8.count <= 30000 &&
        (steps.map(\.text) + answers).allSatisfy { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    }

    private func generate() async {
        error = ""
        loading = true
        defer { loading = false }
        guard let body = try? JSONEncoder().encode(input) else { error = "요청을 확인하세요."; return }
        let pipe = PreviewPipe()
        defer { pipe.close() }
        let (data, problem) = await withTaskCancellationHandler {
            await Task.detached { fetch("plan", body: body, preview: pipe) }.value
        } onCancel: { pipe.close() }
        guard !Task.isCancelled else { return }
        guard let data, let reply = try? JSONDecoder().decode(Reply.self, from: data) else {
            error = problem ?? "실행기 업데이트와 연결 상태를 확인하세요."
            return
        }
        guard let rows = reply.steps, !rows.isEmpty else { error = reply.error ?? "계획 생성 실패"; return }
        provider = reply.provider ?? ""
        steps = rows.map { Step(text: $0) }
        original = rows
        questions = reply.questions ?? []
        answers = Array(repeating: "", count: questions.count)
    }

    private var edited: Bool { steps.map(\.text) != original || answers.contains { !$0.isEmpty } }

    private func move(_ id: UUID, _ offset: Int) {
        guard let index = steps.firstIndex(where: { $0.id == id }), steps.indices.contains(index + offset) else { return }
        steps.swapAt(index, index + offset)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 8) {
                Text("실행 계획").font(.title3.weight(.semibold))
                if !provider.isEmpty { BrandMark(key: provider).help(provider) }
                Spacer()
                let remaining = answers.filter { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }.count
                if !steps.isEmpty {
                    Text(steps.count == 1 && remaining == 0 ? tr("1단계") : String(format: tr(remaining > 0 ? "%lld단계 · 질문 %lld개 남음" : "%lld단계"), steps.count, remaining))
                        .font(.callout).foregroundStyle(.secondary)
                }
            }
            Text(verbatim: input.text).lineLimit(2).foregroundStyle(.secondary).help(input.text)
            Divider()
            if loading {
                VStack(spacing: 12) {
                    ProgressView().controlSize(.small)
                    Text("요청과 첨부 파일명으로 계획 작성 중…").foregroundStyle(.secondary)
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if steps.isEmpty {
                VStack(spacing: 12) {
                    Text(tr(error)).foregroundStyle(.secondary)
                    Button("다시 시도") { attempt += 1 }
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 10) {
                        ForEach($steps) { $step in
                            let index = steps.firstIndex { $0.id == step.id } ?? 0
                            HStack(alignment: .firstTextBaseline, spacing: 10) {
                                Text("\(index + 1)").monospacedDigit().foregroundStyle(.secondary).frame(width: 18)
                                TextField("단계 입력", text: $step.text, axis: .vertical)
                                    .focused($editing, equals: step.id).lineLimit(1...5).textFieldStyle(.roundedBorder)
                                Menu {
                                    Button("위로 이동") { move(step.id, -1) }.disabled(index == 0)
                                    Button("아래로 이동") { move(step.id, 1) }.disabled(index == steps.count - 1)
                                    Divider()
                                    Button("삭제", role: .destructive) { steps.removeAll { $0.id == step.id } }
                                        .disabled(steps.count == 1)
                                } label: { Image(systemName: "ellipsis").frame(width: 22, height: 22) }
                                .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize()
                                .accessibilityLabel(String(format: tr("%d단계 편집"), index+1))
                            }
                        }
                        Button {
                            let step = Step(text: "")
                            steps.append(step)
                            editing = step.id
                        } label: { Label("단계 추가", systemImage: "plus") }
                        .buttonStyle(.plain).foregroundStyle(.secondary).disabled(steps.count >= 12)
                        if !questions.isEmpty {
                            Divider().padding(.vertical, 4)
                            ForEach(questions.indices, id: \.self) { i in
                                Text(verbatim: questions[i]).fontWeight(.medium)
                                TextField("답변 입력", text: $answers[i], axis: .vertical).textFieldStyle(.roundedBorder)
                            }
                        }
                    }.padding(.trailing, 16).padding(.vertical, 4)
                }
            }
            if !steps.isEmpty {
                HStack(spacing: 14) {
                    Toggle("목표 모드", isOn: $goalMode).help("계획의 각 단계를 검증 조건으로 사용")
                    if input.solo == nil { Toggle("교차 토론", isOn: $config.debate).help("AI별 제안과 반론에 최대 6회 추가 호출") }
                    Spacer()
                    if goalMode || config.debate {
                        Picker("시간", selection: $config.minutes) {
                            ForEach([15,30,60,120,240], id: \.self) { Text("\($0)분").tag($0) }
                        }.labelsHidden().frame(width: 74)
                        Picker("호출", selection: $config.calls) {
                            ForEach([8,12,20,32,48], id: \.self) { Text("\($0)회").tag($0) }
                        }.labelsHidden().frame(width: 72)
                    }
                }.controlSize(.small)
            }
            if !steps.isEmpty {
                HStack {
                    Text("작업 토큰 예산")
                    Spacer()
                    Picker("작업 토큰 예산", selection: $config.tokenThreshold) {
                        Text("제한 없음").tag(Int?.none)
                        ForEach([25000, 50000, 100000, 200000], id: \.self) { Text($0.formatted()).tag(Optional($0)) }
                    }.labelsHidden().fixedSize()
                }.controlSize(.small)
                    .help("캐시와 협업을 포함한 보고량 기준입니다. 진행 중인 호출은 초과할 수 있습니다.")
            }
            if !steps.isEmpty && (!error.isEmpty || approvedRequest.utf8.count > 30000) {
                Text(tr(error.isEmpty ? "요청과 계획을 합쳐 30KB 이내로 줄이세요." : error)).font(.caption).foregroundStyle(.orange)
            }
            Divider()
            HStack {
                Text(tr(config.debate ? "제안과 반론에 최대 6회 추가 호출" : "계획 생성 1회 · 실행 시 기본 1~4회 예상\n도구·재검토·하위 분석 별도"))
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                Spacer()
                Button("취소") { if discardConfirmed(edited) { dismiss() } }.keyboardShortcut(.cancelAction)
                Button("계획대로 실행") {
                    var settings = config
                    settings.goals = goalMode ? steps.map(\.text) : []
                    if approve(approvedRequest, goalMode || config.debate || settings.tokenThreshold != nil ? settings : nil) { dismiss() }
                    else { error = "요청 또는 첨부가 바뀌었습니다. 닫고 다시 확인하세요." }
                }.buttonStyle(.borderedProminent).disabled(!valid).keyboardShortcut(.return, modifiers: .command)
            }
        }.padding(20).frame(width: 534, height: 492).interactiveDismissDisabled(edited).task(id: attempt) { await generate() }
    }
}


struct QuickQuestion: Encodable {
    var profile = "balanced"
    var solo: SoloChoice?
    var intent = "aside", text = "", context = ""
    let live = true
    private struct Response: Decodable { let summary: String; let provider: String? }
    func answer() async throws -> String { try await answerWithProvider().0 }
    func answerWithProvider() async throws -> (String,String?) {
        guard !profile.isEmpty else { throw CocoaError(.fileReadUnknown) }
        let payload = try JSONEncoder().encode(self)
        guard context.utf8.count <= 24000, text.utf8.count <= 30000 else { throw CocoaError(.fileReadTooLarge) }
        let pipe = PreviewPipe()
        defer { pipe.close() }
        let (data, _) = await withTaskCancellationHandler {
            await Task.detached { fetch("plan", body: payload, preview: pipe) }.value
        } onCancel: { pipe.close() }
        try Task.checkCancellation()
        guard let data else { throw CocoaError(.fileReadUnknown) }
        let response = try JSONDecoder().decode(Response.self, from: data)
        return (response.summary,response.provider)
    }
    init(profile: String = "balanced", solo: SoloChoice? = nil) {
        self.profile = solo == nil ? profile : "solo"
        self.solo = solo
    }
}
private struct QuickKey: EnvironmentKey { static let defaultValue = QuickQuestion(profile: "") }
extension EnvironmentValues {
    var quickQuestion: QuickQuestion {
        get { self[QuickKey.self] }
        set { self[QuickKey.self] = newValue }
    }
}
