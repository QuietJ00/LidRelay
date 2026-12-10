import SwiftUI

struct PlatformResult: Decodable {
    let target, status, note: String
    var label: String {
        switch status {
        case "passed": "통과"
        case "failed": "실패"
        case "partial": "일부 확인"
        default: "미실행"
        }
    }
}

struct PlatformReport: View {
    let id: String
    let results: [PlatformResult]
    let screens: [String]
    @PanelState private var showing = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("플랫폼 검사").font(.caption.weight(.medium)).foregroundStyle(.secondary)
                Spacer()
                if !screens.isEmpty {
                    Button { showing = true } label: {
                        Label("화면 \(screens.count)장", systemImage: "photo.on.rectangle")
                    }.buttonStyle(.plain).font(.caption).help("검사 이미지 보기")
                }
            }
            ForEach(results.indices, id: \.self) { index in
                let item = results[index]
                VStack(alignment: .leading, spacing: 4) {
                    HStack(alignment: .firstTextBaseline) {
                        Text(verbatim: item.target).fontWeight(.medium)
                        Spacer()
                        Text(item.label)
                            .foregroundStyle(item.status == "failed" ? Color.red : item.status == "passed" ? Color.green : Color.secondary)
                    }
                    Text(verbatim: item.note).font(.caption).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                }.font(.system(size: 12))
            }
        }.sheet(isPresented: $showing) { CheckGallery(run: id, screens: screens) }
    }
}

private struct CheckGallery: View {
    let run: String
    let screens: [String]
    @Environment(\.dismiss) private var dismiss
    @PanelState private var index = 0
    @PanelState private var bitmap: NSImage?
    @PanelState private var failed = false

    var body: some View {
        VStack(spacing: 12) {
            HStack(spacing: 12) {
                Button { index -= 1 } label: { Image(systemName: "chevron.left") }
                    .disabled(index == 0).keyboardShortcut(.leftArrow, modifiers: []).accessibilityLabel("이전 화면")
                Text("\(index + 1) / \(screens.count)").monospacedDigit()
                Button { index += 1 } label: { Image(systemName: "chevron.right") }
                    .disabled(index + 1 >= screens.count).keyboardShortcut(.rightArrow, modifiers: []).accessibilityLabel("다음 화면")
                Text(verbatim: screens[index].replacingOccurrences(of: ".png", with: ""))
                    .foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                Spacer()
                Button("닫기") { dismiss() }.keyboardShortcut(.cancelAction)
            }.buttonStyle(.plain)
            Divider()
            SwiftUI.Group {
                if let bitmap { Image(nsImage: bitmap).resizable().scaledToFit() }
                else if failed { Text("검사 화면을 불러올 수 없습니다.").foregroundStyle(.secondary) }
                else { ProgressView().controlSize(.small) }
            }.frame(maxWidth: .infinity, maxHeight: .infinity)
        }.padding(16).frame(width: 640, height: 476)
        .task(id: index) {
            bitmap = nil
            failed = false
            let command = "screen \(run) \(index)"
            let data = await Task.detached { fetch(command).0 }.value
            guard !Task.isCancelled else { return }
            bitmap = data.flatMap { NSImage(data: $0) }
            failed = bitmap == nil
        }
    }
}
