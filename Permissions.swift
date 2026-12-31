import SwiftUI

enum PermissionMode: String, CaseIterable, Codable {
    case manual, auto, turbo
    var label: String {
        switch self {
        case .manual: tr("수동")
        case .auto: tr("자동")
        case .turbo: "Turbo"
        }
    }
    var icon: String {
        switch self {
        case .manual: "hand.raised"
        case .auto: "shield.lefthalf.filled"
        case .turbo: "bolt.fill"
        }
    }
    @MainActor static func confirmTurbo() -> Bool {
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = tr("이 작업에서 Turbo를 사용할까요?")
        alert.informativeText =
            String(format: tr("작업이 끝날 때까지 웹 조회와 GitHub 요청을 모두 자동 허용합니다. %@ 로그인 계정으로 저장소 생성, 파일 변경, 외부 전송이 이루어질 수 있습니다. 신뢰하는 작업에만 사용하세요."), tr(Endpoint.hostLabel))
            + " " + tr("코드 작업의 프로젝트 명령도 네트워크가 차단된 격리 환경에서 승인 없이 실행합니다.")
        alert.addButton(withTitle: tr("취소"))
        alert.addButton(withTitle: tr("Turbo 허용")).hasDestructiveAction = true
        return alert.runModal() == .alertSecondButtonReturn
    }
}

struct PermissionPicker: View {
    @Binding var mode: PermissionMode
    let compact: Bool
    var body: some View {
        Menu {
            Text("이번 작업의 외부 요청")
            ForEach(PermissionMode.allCases, id: \.self) { option in
                Button {
                    mode = option
                } label: {
                    Label(
                        option.label
                            + tr(["manual": "  ·  매번 확인", "auto": "  ·  지정한 자료 조회 허용", "turbo": "  ·  MCP 외 요청 허용"][
                                option.rawValue, default: ""]), systemImage: mode == option ? "checkmark" : option.icon
                    )
                }
            }
        } label: {
            HStack(spacing: 5) {
                Image(systemName: mode.icon)
                if !compact || mode != .manual { Text((compact ? "" : tr("승인") + ": ") + mode.label) }
                if !compact { Image(systemName: "chevron.down").font(.system(size: 9, weight: .semibold)) }
            }.frame(height: 26).contentShape(Rectangle())
        }.buttonStyle(.plain).menuStyle(.button).menuIndicator(.hidden).fixedSize()
            .foregroundStyle(mode == .turbo ? Color.orange : Color.secondary)
            .accessibilityLabel(tr("권한 · ") + mode.label)
            .help(Text(tr("이번 작업의 외부 요청 권한 · ") + mode.label))
    }
}

struct RequestSummary {
    let title: String, target: String, context: String, isRead: Bool, canAuto: Bool
    var fields: [String] = []
    var onceOnly = false
    var isInstall = false
    var isDownload = false
    var androidMode: String?
    var isCommand = false
    init(_ raw: String) {
        let data = (try? JSONSerialization.jsonObject(with: Data(raw.utf8))) as? [String: Any] ?? [:]
        let method = data["method"] as? String ?? ""
        let path = data["path"] as? String ?? ""
        let parts = path.split(separator: "/").map(String.init)
        if data["tool"] as? String == "download" {
            isDownload = true
            onceOnly = true
            canAuto = false
            isRead = true
            title = tr("이 파일을 받을까요?")
            let name = data["name"] as? String ?? ""
            let limit = (data["limit"] as? Int ?? 0) / 1_048_576
            target = name + " · " + tr("최대") + " " + String(limit) + " MiB"
            context = data["url"] as? String ?? ""
            let hash = data["sha256"] as? String ?? ""
            fields = [hash.isEmpty ? tr(name.lowercased().hasSuffix(".safetensors") ? "게시자 SHA-256과 모델 구조 확인" : "공개 해시 미지정 · 형식 검사 후 SHA-256 기록") : "SHA-256 · " + hash,
                      tr("이 작업에서만 읽기 전용으로 사용합니다.")]
        } else if data["tool"] as? String == "android" {
            let mode = data["mode"] as? String ?? ""
            androidMode = mode
            isInstall = mode == "install"
            title = tr(isInstall ? "SDK 설치 후 APK를 빌드할까요?" : "디버그 APK를 빌드할까요?")
            target = tr(Endpoint.hostLabel) + " · Android SDK " + String(data["sdk"] as? Int ?? 0)
                + " · Build Tools " + (data["buildTools"] as? String ?? "")
            context = tr(mode == "compat" ? "복사본의 SDK를 35에서 36으로 변경합니다." : "프로젝트 복사본에서 빌드하고 APK 서명을 확인합니다.")
            fields = [tr("빌드 도구 다운로드 후 프로젝트 코드는 오프라인에서 실행됩니다.")]
            isRead = false
            onceOnly = true
            canAuto = false
        } else if data["tool"] as? String == "homebrew" {
            isInstall = true
            title = tr("개발 도구를 설치하고 계속할까요?")
            target = tr(Endpoint.hostLabel) + " · Homebrew"
            context = tr("패키지와 의존성이 변경됩니다. 설치 스크립트가 실행될 수 있습니다.")
            fields = (data["packages"] as? [String] ?? []).map { $0.replacingOccurrences(of:":",with:" · ") }
            if let upgrades = data["upgrades"] as? [String:String] {
                fields += upgrades.keys.sorted().map { tr("업데이트") + " · " + $0 + " → " + (upgrades[$0] ?? "") }
            }
            isRead = false
            onceOnly = true
            canAuto = false
        } else if data["tool"] as? String == "shell" {
            title = tr("프로젝트 명령을 실행할까요?")
            target = data["summary"] as? String ?? ""
            context = tr("격리 환경 · 네트워크 차단 · 이 작업의 다음 명령도 허용")
            fields = [data["command"] as? String ?? ""]
            if let seconds = data["seconds"] as? Int {
                fields.append(String(format: tr("최대 %d초"), seconds))
            }
            fields.append(tr("저장 위치: 이 작업의 결과 폴더"))
            isRead = false
            onceOnly = true
            canAuto = false
            isCommand = true
        } else if data["tool"] as? String == "mcp" {
            title = tr("외부 도구를 실행할까요?")
            target = [data["server"], data["name"]].compactMap { $0 as? String }.joined(separator: " · ")
            context = tr("MCP · 계정 데이터가 변경될 수 있습니다. 매번 승인합니다.")
            isRead = false
            onceOnly = true
            canAuto = false
            if let args = data["arguments"] as? [String: Any], !args.isEmpty,
               let bytes = try? JSONSerialization.data(withJSONObject: args, options: [.sortedKeys]) {
                fields = [String(decoding: bytes, as: UTF8.self)]
            }
        } else if data["tool"] as? String == "browser" {
            title = tr("격리 브라우저에서 확인할까요?")
            target = (data["url"] ?? data["file"]) as? String ?? ""
            context = tr("화면 캡처 · 로그인 및 추가 네트워크 요청 차단")
            isRead = method == "GET"
            canAuto = false
            if let steps = data["steps"] as? [[String: String]] {
                fields = steps.map { item in item.keys.sorted().map { key in key + " " + (item[key] ?? "") }.joined(separator: " · ") }
            }
        } else if data["tool"] as? String == "web", let url = data["url"] as? String {
            title = tr("웹페이지를 읽을까요?")
            target = url
            context = tr("공개 웹 · 읽기 전용")
            isRead = true
            canAuto = true
        } else if data["tool"] as? String == "github" {
            let repo = parts.count >= 3 && parts.first == "repos"
            let tail = parts.dropFirst(3).joined(separator: "/")
            isRead = method == "GET"
            canAuto = isRead && repo
            target = repo ? parts[1] + "/" + parts[2] : ((data["body"] as? [String: Any])?["name"] as? String ?? path)
            if isRead {
                if tail.hasPrefix("git/trees/") {
                    title = tr("저장소 파일 목록을 읽을까요?")
                    context = "GitHub · " + String(tail.dropFirst(10)) + tr(" · 읽기 전용")
                } else {
                    title = tr(tail.hasPrefix("contents/") ? "파일 내용을 읽을까요?" : "GitHub 정보를 조회할까요?")
                    context = "GitHub" + tr(" · 읽기 전용") + (tail.isEmpty ? "" : " · " + tail)
                }
            } else {
                if let body = data["body"] as? [String: Any] {
                    let names = [
                        "private": "공개 범위", "name": "이름", "description": "설명", "message": "메시지", "branch": "브랜치",
                        "title": "제목", "body": "내용", "content": "파일 내용",
                    ]
                    fields = body.keys.sorted().compactMap { key -> String? in
                        guard let value = body[key], key != "name" || path != "user/repos" else { return nil }
                        let label = tr(names[key] ?? key)
                        if key == "private", let flag = value as? Bool { return label + "  " + tr(flag ? "비공개" : "공개") }
                        if key == "content", let text = value as? String {
                            return label + "  " + String(text.utf8.count) + " B (Base64)"
                        }
                        let text = String(describing: value)
                        return label + "  " + String(text.prefix(150)) + (text.count > 150 ? "…" : "")
                    }
                }
                title = tr(path == "user/repos" ? "비공개 저장소를 만들까요?" : "GitHub에 변경을 적용할까요?")
                context = "GitHub · " + method + (tail.isEmpty ? "" : " · " + tail)
            }
        } else {
            title = tr("외부 요청을 허용할까요?")
            target = tr("요청 세부 내용을 확인하세요.")
            context = ""
            isRead = false
            canAuto = false
        }
    }
}

struct PermissionCard: View {
    let id: String
    let request: PendingRequest
    let completed: () -> Void
    @PanelState private var sending = false
    @PanelState private var error = ""
    @PanelState private var expanded = false
    private func decide(_ allow: Bool, _ mode: PermissionMode? = nil) {
        guard !sending, mode != .turbo || PermissionMode.confirmTurbo() else { return }
        var packet = ["id": id, "text": request.nonce, "action": allow ? "allow" : "deny"]
        if let mode { packet["permission"] = mode.rawValue }
        guard let body = try? JSONEncoder().encode(packet) else { return }
        sending = true
        error = ""
        Task {
            let (data, problem) = await Task.detached { fetch("action", body: body) }.value
            let reply = data.flatMap { try? JSONDecoder().decode(DetailScreen.Reply.self, from: $0) }
            if reply?.ok == true {
                completed()
            } else {
                error = tr(reply?.error ?? problem ?? "새로고침 후 요청 상태를 확인하세요.")
                sending = false
            }
        }
    }
    var body: some View {
        let summary = RequestSummary(request.description)
        let install = summary.isInstall
        VStack(alignment: .leading, spacing: 11) {
            HStack(spacing: 9) {
                Image(systemName: summary.isDownload ? "arrow.down.circle" : summary.isCommand ? "terminal" : summary.isRead ? "doc.text.magnifyingglass" : "arrow.up.right.square")
                    .foregroundStyle(summary.isRead ? Color.secondary : Color.orange)
                Text(summary.title).font(.system(size: 14, weight: .semibold)).fixedSize(
                    horizontal: false, vertical: true)
                Spacer(minLength: 0)
                if sending { ProgressView().controlSize(.small) }
            }
            VStack(alignment: .leading, spacing: 4) {
                Text(verbatim: summary.target).font(.system(size: 13, weight: .medium)).textSelection(.enabled)
                Text(verbatim: summary.context).font(.system(size: 12)).foregroundStyle(.secondary).textSelection(
                    .enabled)
            }.fixedSize(horizontal: false, vertical: true)
            if !summary.fields.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(summary.fields.prefix(5), id: \.self) { field in
                        Text(verbatim: field).font(.callout).fixedSize(horizontal: false, vertical: true)
                            .textSelection(.enabled)
                    }
                    if summary.fields.count > 5 { Text("그 외 \(summary.fields.count - 5)개 항목").font(.caption) }
                }
            }
            if summary.androidMode == "install" {
                Link("Android SDK 라이선스 약관", destination: URL(string: "https://developer.android.com/studio/terms")!)
                    .font(.callout)
            }
            DisclosureGroup("요청 세부 정보", isExpanded: $expanded) {
                Text(verbatim: request.description).font(.system(size: 11, design: .monospaced)).textSelection(
                    .enabled
                )
                .fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading).padding(
                    .top, 5)
            }.font(.caption).foregroundStyle(.secondary)
            if install, let reason = request.impact, reason.hasPrefix("설치 확인 실패") {
                Text(trReply(reason)).font(.caption).foregroundStyle(.orange)
            }
            if !error.isEmpty { Text(tr(error)).font(.caption).foregroundStyle(.orange) }
            Divider()
            HStack(spacing: 10) {
                Button("거절") { decide(false) }.buttonStyle(.plain).foregroundStyle(.secondary).help(
                    Text(tr(summary.isCommand ? "실행하지 않고 작업을 마무리합니다." : "요청을 거절하고 작업을 종료합니다.")))
                #if ENVIRONMENT_CONTRACT
                .measureControl("deny")
                #endif
                Spacer(minLength: 2)
                if !summary.onceOnly {
                Menu {
                    if summary.canAuto {
                        Button(summary.context.hasPrefix("GitHub") ? "Auto · 이 저장소 코드 조회 허용" : "Auto · 이 주소 조회 허용") {
                            decide(true, .auto)
                        }
                    }
                    Button("Turbo · 이 작업 모두 허용…") { decide(true, .turbo) }
                } label: {
                    HStack(spacing: 4) {
                        Text("자동 허용")
                        Image(systemName: "chevron.down").font(.system(size: 9))
                    }
                }.menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize()
                }
                Button(summary.isDownload ? tr("다운로드 후 계속") : summary.androidMode != nil ? tr(install ? "약관 동의 및 설치" : "빌드 허용") : install ? tr("설치 후 계속") : tr(summary.isCommand ? "실행 허용" : "한 번 허용")) { decide(true) }.buttonStyle(.borderedProminent)
                #if ENVIRONMENT_CONTRACT
                .measureControl("allow")
                #endif
            }.font(.system(size: 12, weight: .medium)).controlSize(.regular).disabled(sending)
        }.padding(15).frame(maxWidth: 530, alignment: .leading)
            .background(Color.primary.opacity(0.035), in: RoundedRectangle(cornerRadius: 14))
            .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(Color.primary.opacity(0.12)))
    }
}
