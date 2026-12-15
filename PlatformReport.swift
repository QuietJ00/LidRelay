import SwiftUI
import CoreImage
import WebKit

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
    let hasRecording: Bool
    @PanelState private var replay = false
    let results: [PlatformResult]
    let screens: [String]
    let baselines: [Bool]
    @PanelState private var showing = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("플랫폼 검사").font(.caption.weight(.medium)).foregroundStyle(.secondary)
                Spacer()
                if hasRecording {
                    Button { replay = true } label: {
                        Label("동작 녹화", systemImage: "play.rectangle")
                    }.buttonStyle(.plain).font(.caption).sheet(isPresented: $replay) { ProbeRecording(run: id) }
                }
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
                        Text(tr(item.label))
                            .foregroundStyle(item.status == "failed" ? Color.red : item.status == "passed" ? Color.green : Color.secondary)
                    }
                    Text(verbatim: item.note).font(.caption).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                }.font(.system(size: 12))
            }
        }.sheet(isPresented: $showing) { CheckGallery(run: id, screens: screens, baselines: baselines) }
    }
}

private struct CheckGallery: View {
    let run: String
    let screens: [String]
    let baselines: [Bool]
    @Environment(\.dismiss) private var dismiss
    @PanelState private var index = 0
    @PanelState private var bitmap: NSImage?
    @PanelState private var failed = false
    @PanelState private var original: NSImage?
    @PanelState private var difference: NSImage?
    @PanelState private var viewMode = 0
    @PanelState private var split = 0.5

    var body: some View {
        VStack(spacing: 12) {
            HStack(spacing: 12) {
                Button { index -= 1 } label: { Image(systemName: "chevron.left") }
                    .disabled(index == 0).keyboardShortcut(.leftArrow, modifiers: []).accessibilityLabel("이전 화면")
                Text("\(index + 1) / \(screens.count)").monospacedDigit()
                Button { index += 1 } label: { Image(systemName: "chevron.right") }
                    .disabled(index + 1 >= screens.count).keyboardShortcut(.rightArrow, modifiers: []).accessibilityLabel("다음 화면")
                Text(verbatim: (screens.indices.contains(index) ? screens[index] : "").replacingOccurrences(of: ".png", with: ""))
                    .foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                Spacer()
                Button("닫기") { dismiss() }.keyboardShortcut(.cancelAction)
            }.buttonStyle(.plain)
            Divider()
            SwiftUI.Group {
                if let bitmap {
                    if viewMode == 2, let difference {
                        Image(nsImage: difference).resizable().scaledToFit()
                    } else if viewMode == 1, let original {
                        Image(nsImage: bitmap).resizable().scaledToFit().overlay {
                            GeometryReader { frame in
                                let x = frame.size.width * split
                                Image(nsImage: original).resizable().scaledToFit()
                                    .mask(alignment:.leading) { Rectangle().frame(width:x) }
                                Rectangle().fill(Color.accentColor).frame(width:2).offset(x:x)
                            }
                        }
                    } else { Image(nsImage: bitmap).resizable().scaledToFit() }
                }
                else if failed { Text("검사 화면을 불러올 수 없습니다.").foregroundStyle(.secondary) }
                else { ProgressView().controlSize(.small) }
            }.frame(maxWidth: .infinity, maxHeight: .infinity)
            if original != nil {
                HStack(spacing: 14) {
                    Picker("비교", selection: $viewMode) {
                        Text("현재").tag(0)
                        Text("이전과 비교").tag(1)
                        if difference != nil { Text("차이 강조").tag(2) }
                    }.labelsHidden().pickerStyle(.segmented).fixedSize()
                    if viewMode == 1 {
                        Text("이전")
                        Slider(value:$split, in: 0...1)
                        Text("현재")
                    }
                }.font(.caption).controlSize(.small)
            }
        }.padding(16).frame(width: 640, height: 476)
        .task(id: index) {
            guard screens.indices.contains(index) else { dismiss(); return }
            bitmap = nil
            original = nil
            difference = nil
            viewMode = 0
            failed = false
            let command = "screen \(run) \(index)"
            let data = await Task.detached { fetch(command).0 }.value
            guard !Task.isCancelled else { return }
            bitmap = data.flatMap { NSImage(data: $0) }
            failed = bitmap == nil
            guard let data, baselines.indices.contains(index), baselines[index], !failed else { return }
            let previous = "baseline \(run) \(index)"
            let pair = await Task.detached { () -> (Data?, Data?) in
                guard let before = fetch(previous).0, let a = CIImage(data: before), let b = CIImage(data: data),
                      a.extent == b.extent, b.extent.width * b.extent.height <= 8000000 else { return (nil,nil) }
                let diff = a.applyingFilter("CIDifferenceBlendMode", parameters:[kCIInputBackgroundImageKey:b])
                let context = CIContext(options:[.cacheIntermediates:false])
                return (before, context.pngRepresentation(of: diff, format:.RGBA8, colorSpace:CGColorSpaceCreateDeviceRGB()))
            }.value
            guard !Task.isCancelled else { return }
            original = pair.0.flatMap(NSImage.init(data:))
            difference = pair.1.flatMap(NSImage.init(data:))
        }
    }
}

private struct ProbeRecording: View {
    let run: String
    @Environment(\.dismiss) private var dismiss
    @PanelState private var clip: Data?
    @PanelState private var error = ""
    var body: some View {
        VStack {
            HStack {
                Text("390 × 844").font(.caption.monospacedDigit())
                Spacer()
                Button("사본 저장") {
                    guard let clip else { return }
                    let panel = NSSavePanel()
                    panel.nameFieldStringValue = "walkthrough.webm"
                    if panel.runModal() == .OK, let url = panel.url {
                        do { try clip.write(to: url, options: .withoutOverwriting) }
                        catch let issue { error = issue.localizedDescription }
                    }
                }.disabled(clip == nil)
                Button("닫기") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            if !error.isEmpty { Text(error).foregroundStyle(.secondary) }
            if let clip { OfflineVideo(clip: clip) }
            else if error.isEmpty { ProgressView() }
        }.padding(16).frame(width: 360, height: 570).task {
            let result = await Task.detached { fetch("recording " + run) }.value
            if let data = result.0, !data.isEmpty { clip = data }
            else { error = result.1 ?? tr("녹화를 열 수 없습니다.") }
        }
    }
}

private struct OfflineVideo: NSViewRepresentable {
    let clip: Data
    func makeNSView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.defaultWebpagePreferences.allowsContentJavaScript = false
        let web = WKWebView(frame: .zero, configuration: config)
        web.loadHTMLString("""
            <meta http-equiv="Content-Security-Policy" content="default-src 'none';media-src data:;style-src 'unsafe-inline'">
            <style>body{background:#111;margin:0}video{width:100%;height:100%}</style>
            <video controls playsinline src="data:video/webm;base64,\(clip.base64EncodedString())"></video>
            """, baseURL: nil)
        return web
    }
    func updateNSView(_ web: WKWebView, context: Context) {}
}
