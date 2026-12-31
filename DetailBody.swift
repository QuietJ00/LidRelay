import SwiftUI

struct DetailBody: View {
    let d: RunDetail

    private func attachmentLabel(_ note: String) -> String {
        guard let separator = note.range(of: " · ", options: .backwards) else { return note }
        return String(note[..<separator.upperBound]) + tr(String(note[separator.upperBound...]))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(d.name)
                    .font(.system(size: 15, weight: .semibold))
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 4)
                Text(tr(d.label)).fixedSize()
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(tint(d.label))
            }
            if let notes = d.attachmentNotes, !notes.isEmpty {
                DisclosureGroup {
                    Text(verbatim: notes.map(attachmentLabel).joined(separator: "\n"))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                } label: {
                    Label(tr("첨부 처리 내역"), systemImage: "paperclip")
                        .font(.callout.weight(.medium))
                }
            }
            if let pages = d.visualCoverage, !pages.isEmpty { VisualCoverage(pages: pages) }
            if let files = d.files, !files.isEmpty {
                Divider()
                ResultFiles(runID:d.id, files:files, wholeProject:d.wholeProject == true)
            }
            if let issue = d.filesError {
                Label(trReply(issue), systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(.orange)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Divider()
            VStack(alignment: .leading, spacing: 7) {
                if let iso=d.approvedAt,let date=ISO8601DateFormatter().date(from:iso) {
                    row("승인 시각",stamp(date,"yyyy-MM-dd HH:mm:ss"))
                    row("기존 판정",d.originalLabel ?? "—")
                }
                if let parent=d.parent {row("이전 작업",parent)}
                if let child=d.child {row("재작업 ID",child)}
                row("현재 단계", d.phase)
                row(d.agent == true ? "실행 순서" : "회차", "\(d.cycle) / \(d.max)")
                row("시작", d.started)
                row("경과", d.elapsed)
                if let w = d.wake, !w.isEmpty { row("재개 예정", w) }
            }
            if !d.reason.isEmpty {
                Divider()
                section(d.approvedAt != nil ? "승인 전 기록" : d.label=="사람 검토 필요" ? "검토가 필요한 이유" : "상태 안내", d.reason)
            }
            let direct = d.review == "자동 · 단일 응답"
            if !d.verification.isEmpty || direct || (d.agent != true && !d.review.isEmpty) {
                Divider()
                VStack(alignment: .leading, spacing: 7) {
                    if !d.verification.isEmpty { row("검증 결과", verificationText) }
                    if direct { row(tr("작업 분배"), tr(d.review)) }
                    else if d.agent != true && !d.review.isEmpty { row("독립 검토", d.review) }
                }
            }
            if let course = d.course, let mode = course.mode, mode != "pending" {
                Divider()
                VStack(alignment: .leading, spacing: 7) {
                    row(tr("처리 방식"), tr(mode == "single" ? "AI 하나로 처리" : mode == "peers" ? "모든 AI가 함께 처리하고 서로 확인" : course.escalated == true ? "작업 중 독립 검토 추가" : "독립 검토 포함"))
                    if let text = course.reason, !text.isEmpty { row(tr("판정 이유"), tr(text)) }
                    if let split = course.split {
                        row(tr("작업 분배"), tr(split == "parallel" ? "나눠서 동시에 진행" : split == "in_order" ? "나눠서 순서대로 진행" : "나누지 않고 진행"))
                        if let text = course.splitReason, !text.isEmpty { row(tr("분배 이유"), tr(text)) }
                    }
                    if let text = course.hardest, !text.isEmpty { row(tr("틀리기 쉬운 부분"), text) }
                    if let text = course.checked, !text.isEmpty { row(tr("작성 AI의 자체 확인"), text) }
                    if mode == "peers" { caption("작업에 참여하지 않은 AI가 남지 않아 독립 검토는 하지 않았습니다.") }
                    if mode == "single" { caption("다른 AI의 내용 검토 없이 끝낸 작업입니다. 검토가 필요하면 요청에 \"교차 검토\"라고 적으세요.") }
                }
            }
            if let report = d.mission { Divider(); MissionSummary(report: report) }
            if let checks = d.platformChecks, !checks.isEmpty {
                Divider()
                Button { AppPreferences.shared.show(run: d.id) } label: {
                    Label("개발 환경 확인", systemImage:"wrench.and.screwdriver")
                }.buttonStyle(.plain).font(.caption).foregroundStyle(.secondary)
                PlatformReport(id: d.id, hasRecording: d.hasRecording == true, results: checks, screens: d.screenNames ?? [], baselines: d.baselines ?? [])
            }
            if let tokens = d.tokens, tokens > 0 {
                HStack { Text("보고된 토큰"); Spacer(); Text(tokens.formatted()).monospacedDigit() }.font(.caption).foregroundStyle(.secondary)
            }
            if !d.stages.isEmpty {
                Divider()
                VStack(alignment: .leading, spacing: 0) {
                    caption("단계별 실행").padding(.bottom, 6)
                    ForEach(Array(d.stages.enumerated()), id: \.offset) { i, s in
                        if i > 0 { Divider() }
                        stageRow(s).padding(.top, i == 0 ? 2 : 9).padding(.bottom, i == d.stages.count-1 ? 0 : 9)
                    }
                }
            }
            Divider()
            VStack(alignment: .leading, spacing: 10) {
                if let r = d.result, !r.isEmpty {
                    VStack(alignment: .leading, spacing: 3) {
                        caption("결과 경로")
                        Text(r)
                            .font(.system(size: 11, design: .monospaced))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                VStack(alignment: .leading, spacing: 3) {
                    caption("작업 ID")
                    Text(d.id)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var verificationText: String {
        if d.verification.hasPrefix("passed: 파일 생성 및 다시 열기 확인") {
            return "파일 생성 및 열기 확인 완료 · 사실 검증 제외"
        }
        return d.verification.replacingOccurrences(of:"^passed: ",with:"",options:.regularExpression)
    }

    private func caption(_ t: String) -> some View {
        Text(tr(t)).font(.system(size: 11, weight: .medium)).foregroundStyle(.secondary)
    }

    private func row(_ k: String, _ v: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(tr(k)).font(.system(size: 12, weight: .medium)).foregroundStyle(.secondary)
                .frame(width: tr("현재 단계") == "현재 단계" ? 64 : 104, alignment: .leading)
            Text(tr(v)).font(.system(size: 12)).monospacedDigit()
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
    }

    private func section(_ k: String, _ v: String) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            caption(k)
            Text(trLines(v)).font(.system(size: 12)).monospacedDigit()
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func stageRow(_ s: RunStage) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(alignment: .firstTextBaseline) {
                Text(tr(s.name) + " · " + String(format: tr("%d회차"), s.cycle))
                    .font(.system(size: 13, weight: .medium))
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 8)
                Text(tr(s.status))
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(tint(s.status))
            }
            Text([s.provider, s.provider == "CLAUDE" ? SoloChoice.title(s.model) : s.model, s.effort].compactMap { $0 }.joined(separator: " · "))
                .font(.system(size: 11, design: .monospaced))
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            StageUsage(stage: s)
            if let warning = s.capabilityWarning { Text(tr(warning)).font(.caption).foregroundStyle(.orange) }
            if let skills = s.skills, !skills.isEmpty {
                Text(skills.map { "/" + $0 }.joined(separator: "  ")).font(.caption).foregroundStyle(.secondary)
            }
            if let team = s.helpers {
                Text(String(format: tr("하위 분석 %d/%d건 완료"), team["completed"] ?? 0, team["planned"] ?? 0))
                    .font(.caption).foregroundStyle(.secondary)
            }
            Text(String(format: tr("소요 %@ · 재시도 %d회"), s.duration, s.retries))
                .font(.system(size: 12))
                .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func tint(_ s: String) -> Color {
        let l = s.lowercased()
        if l=="ai 검토 완료" {return .blue}
        if l=="검증 완료" || l=="사용자 승인 완료" {return Look.done}
        if l.contains("필요") || l.contains("미완료") {return .orange}
        if l.contains("실패") || l.contains("오류") || l.contains("fail") || l.contains("error") { return .red }
        if l.contains("검토") || l.contains("대기") || l.contains("review") || l.contains("wait") { return .orange }
        if l.contains("완료") || l.contains("성공") || l.contains("done") || l.contains("pass") { return Look.done }
        if l.contains("진행") || l.contains("실행 중") || l.contains("run") { return Look.accent }
        return .secondary
    }
}

struct StageUsage: View {
    let stage: RunStage
    var body: some View {
        ForEach(Array((stage.usage ?? []).enumerated()), id: \.offset) { _, item in
            if let model = item.reported, model != stage.model {
                Text(verbatim: tr("응답 모델") + " " + model)
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            let parts = [
                item.input.map { tr("입력") + " " + $0.formatted() },
                item.cached.map { tr("캐시") + " " + $0.formatted() },
                item.output.map { tr("출력") + " " + $0.formatted() }
            ].compactMap { $0 }
            if !parts.isEmpty {
                Text(verbatim: parts.map { $0.replacingOccurrences(of: " ", with: "\u{00a0}") }.joined(separator: " · "))
                    .font(.caption).monospacedDigit().foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

struct VisualCoverage: View {
    let pages: [VisualPage]
    @PanelState var expanded = false
    var body: some View {
        DisclosureGroup(isExpanded: $expanded) {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 7) {
                    ForEach(pages, id: \.id) { page in
                        HStack(alignment: .firstTextBaseline, spacing: 8) {
                            Text(verbatim: page.id).monospacedDigit().frame(width: 44, alignment: .leading)
                            Text(verbatim: page.source).fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: 4)
                            Text(page.noted ? "기록 있음" : "기록 없음")
                                .fixedSize().foregroundStyle(page.noted ? Color.primary : .secondary)
                        }
                    }
                }.font(.caption).padding(.trailing, 14)
            }.frame(height: min(160, CGFloat(pages.count) * 28))
        } label: {
            HStack {
                Text("이미지 관찰 기록")
                Spacer()
                Text(verbatim: "\(pages.filter(\.noted).count) / \(pages.count)").monospacedDigit().foregroundStyle(.secondary)
            }.font(.callout.weight(.medium))
        }
    }
}
