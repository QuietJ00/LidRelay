import ImageIO
import PDFKit
import SwiftUI
import WebKit

@MainActor final class FeedbackTarget: NSObject, WKScriptMessageHandler {
    private var frame: WKFrameInfo?
    func observeEmbeddedPage(_ config: WKWebViewConfiguration) {
        let controller = config.userContentController
        controller.add(self, contentWorld: .defaultClient, name: "localFrame")
        controller.addUserScript(
            WKUserScript(
                source: "if(window!==top) window.webkit.messageHandlers.localFrame.postMessage(1)",
                injectionTime: .atDocumentEnd, forMainFrameOnly: false, in: .defaultClient))
    }
    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage)
    {
        if !message.frameInfo.isMainFrame { frame = message.frameInfo }
    }
    func detach() { frame = nil }
    private func read(_ script: String, _ web: WKWebView) async -> String {
        await withCheckedContinuation { completion in
            web.evaluateJavaScript(script, in: frame, in: .defaultClient) { result in
                completion.resume(returning: (try? result.get() as? String) ?? "")
            }
        }
    }
    var firstLine = 1
    weak var editor: NSTextView?
    weak var pdf: PDFView?
    static func sourceExcerpt(_ source: NSString, _ range: NSRange, firstLine: Int = 1) -> String {
        guard range.location != NSNotFound, NSMaxRange(range) <= source.length else { return "" }
        let line = source.substring(to: range.location).reduce(firstLine) { $0 + ($1.isNewline ? 1 : 0) }
        let excerpt = source.substring(with: NSRange(location: range.location, length: min(range.length, 800)))
        return String(format: tr("%d행"), line) + (excerpt.isEmpty ? "" : " · " + excerpt)
    }
    func selection(_ tab: PreviewTab) async -> String {
        if let text = editor, tab.browser == nil || tab.showCode {
            return Self.sourceExcerpt(text.string as NSString, text.selectedRange(), firstLine: firstLine)
        }
        if let pdf, let doc = pdf.document, let page = pdf.currentSelection?.pages.first ?? pdf.currentPage {
            let excerpt = String((pdf.currentSelection?.string ?? "").prefix(800))
            return String(format: tr("%d페이지"), doc.index(for:page)+1) + (excerpt.isEmpty ? "" : " · " + excerpt)
        }
        if let web = tab.browser, !tab.showCode {
            return await read("String(window.getSelection()).slice(0,800)", web)
        }
        return ""
    }
    func element(_ point: CGPoint, in web: WKWebView) async -> String {
        let script = """
            (()=>{let e=document.elementFromPoint(\(point.x),\(point.y));
            if(!e)return '';
            e=e.closest('button,a,[role],input,textarea,select,label')||e;
            let tag=e.localName;
            let label=/^(input|textarea|select)$/.test(tag)?'':(e.innerText||'').trim().slice(0,80);
            return tag+(e.id?'#'+e.id.slice(0,60):'')+Array.from(e.classList).slice(0,2).map(c=>'.'+c.slice(0,40)).join('')+' '+label})()
            """
        return await read(script, web)
    }
    static func area(_ rect: CGRect, _ size: CGSize) -> String {
        let percent = [
            rect.minX / size.width, rect.minY / size.height, rect.maxX / size.width, rect.maxY / size.height,
        ].map { String(Int(($0 * 100).rounded())) + "%" }
        return String(format: tr("좌상단 (%@, %@) → 우하단 (%@, %@)"), percent[0], percent[1], percent[2], percent[3])
    }
}

struct ReviewImage: View {
    let url: URL
    @ObservedObject var tab: PreviewTab
    @PanelState private var bitmap: CGImage?
    @PanelState private var failed = false
    var body: some View {
        ZStack {
            if let bitmap {
                Image(decorative: bitmap, scale: 1).resizable().scaledToFit()
                    .overlay { RegionPick(tab: tab) }
            } else if failed {
                Text("이미지를 읽지 못했습니다.").foregroundStyle(.secondary)
            } else {
                ProgressView().controlSize(.small)
            }
        }.frame(maxWidth: .infinity, maxHeight: .infinity)
            .task(id: url) {
                let image = await Task.detached(priority: .utility) { () -> CGImage? in
                    guard let source = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
                    let options =
                        [
                            kCGImageSourceCreateThumbnailFromImageAlways: true,
                            kCGImageSourceCreateThumbnailWithTransform: true,
                            kCGImageSourceThumbnailMaxPixelSize: 2400,
                        ] as CFDictionary
                    return CGImageSourceCreateThumbnailAtIndex(source, 0, options)
                }.value
                guard !Task.isCancelled else { return }
                bitmap = image
                failed = image == nil
            }
    }
}
struct RegionPick: View {
    @ObservedObject var tab: PreviewTab
    @PanelState private var rect = CGRect.zero
    var body: some View {
        if tab.picking {
            GeometryReader { geo in
                ZStack(alignment: .topLeading) {
                    Color.clear.contentShape(Rectangle())
                    Rectangle().fill(Color.accentColor.opacity(0.15)).overlay(
                        Rectangle().stroke(Color.accentColor, lineWidth: 1.5)
                    )
                    .frame(width: rect.width, height: rect.height).offset(x: rect.minX, y: rect.minY)
                }.gesture(
                    DragGesture(minimumDistance: 0).onChanged { g in
                        let r = CGRect(
                            x: g.startLocation.x, y: g.startLocation.y, width: g.translation.width,
                            height: g.translation.height
                        ).standardized
                        rect = r.intersection(CGRect(origin: .zero, size: geo.size))
                    }.onEnded { g in
                        let target = rect
                        rect = .zero
                        tab.picking = false
                        if target.width > 3 && target.height > 3 {
                            tab.anchor = FeedbackTarget.area(target, geo.size)
                            tab.commenting = true
                        } else if let web = tab.browser {
                            Task {
                                let name = await tab.target.element(g.startLocation, in: web)
                                tab.anchor = name.isEmpty ? "웹 요소" : name
                                tab.commenting = true
                            }
                        }
                    })
            }.onHover { inside in if inside { NSCursor.crosshair.push() } else { NSCursor.pop() } }
        }
    }
}
extension PreviewTab {
    var imageFile: Bool {
        ["png", "jpg", "jpeg", "webp", "heic", "tiff", "bmp"].contains(local?.pathExtension.lowercased() ?? "")
    }
    var slides: Bool { ["ppt", "pptx", "key"].contains(local?.pathExtension.lowercased() ?? "") }
    var reference: String { local?.lastPathComponent ?? browser?.url?.host ?? title }
    var note: String {
        let point = slides ? tr("슬라이드 ") + slide : anchor
        let context = point.isEmpty ? reference : reference + " · " + point
        return "[" + context + "]\n" + comment.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
struct FeedbackBar: View {
    @ObservedObject var tab: PreviewTab
    let allowAttachments: Bool
    let insert: (String, URL?) -> Void
    @FocusState private var typing: Bool
    @PanelState private var editing = false
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if tab.commenting {
                HStack {
                    if tab.slides {
                        Text("슬라이드")
                        TextField("번호", text: $tab.slide).frame(width: 55)
                            .onChange(of: tab.slide) { _, v in tab.slide = String(v.filter { $0.isNumber }.prefix(4))
                            }
                    } else {
                        Text(tab.anchor.isEmpty ? tab.reference : tr(tab.anchor)).lineLimit(2).truncationMode(.tail).help(
                            tab.anchor)
                    }
                    Spacer()
                    if allowAttachments && tab.local != nil && tab.origin == nil {
                        Toggle("파일도 첨부", isOn: $tab.includeFile).toggleStyle(.checkbox).controlSize(.small)
                            .fixedSize()
                    }
                    Button {
                        tab.commenting = false
                    } label: {
                        Image(systemName: "xmark").frame(width: 22, height: 22)
                    }.named("접기")
                }.font(.caption).foregroundStyle(.secondary)
                HStack(alignment: .bottom, spacing: 9) {
                    TextField("수정할 내용을 입력하세요", text: $tab.comment, axis: .vertical)
                        .lineLimit(1...4).textFieldStyle(.plain).focused($typing)
                        .padding(8).background(Color.primary.opacity(0.055), in: RoundedRectangle(cornerRadius: 8))
                    Button("초안에 추가") {
                        insert(tab.note, allowAttachments && tab.includeFile ? tab.local : nil)
                        tab.comment = ""
                        tab.anchor = ""
                        tab.commenting = false
                        tab.includeFile = false
                    }.buttonStyle(.borderedProminent).controlSize(.small).padding(.bottom, 4)
                        .disabled(
                            tab.comment.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                || (tab.slides && (Int(tab.slide) ?? 0) < 1))
                }.onAppear { typing = true }
            } else {
                HStack(spacing: 14) {
                    if tab.picking {
                        Text(tab.imageFile ? "이미지 위를 드래그하세요" : "요소 클릭 또는 영역 드래그").foregroundStyle(.secondary)
                        Spacer()
                        Button("취소") { tab.picking = false }
                    } else {
                        Button {
                            Task {
                                tab.anchor = await tab.target.selection(tab)
                                tab.commenting = true
                            }
                        } label: {
                            Label(tab.slides ? "슬라이드 피드백" : "피드백", systemImage: "text.bubble")
                        }.help("선택한 문장이나 코드에 의견 달기")
                        if let file = tab.local, let source = tab.source {
                            Button { editing = true } label: {
                                Label("직접 편집", systemImage: "pencil")
                            }.sheet(isPresented: $editing) {
                                ArtifactEditor(file: file, original: source)
                            }
                        }
                        if tab.imageFile || (tab.browser != nil && !tab.showCode) {
                            Button {
                                tab.picking = true
                            } label: {
                                Label(tab.imageFile ? "영역 지정" : "요소 선택", systemImage: "scope")
                            }
                        }
                    }
                }.font(.system(size: 12, weight: .medium)).frame(height: 22)
            }
        }.padding(.horizontal, 14).padding(.vertical, 9).frame(maxWidth: .infinity, alignment: .leading)
    }
}
