import SwiftUI
import WebKit

struct AnswerBody: View {
    let text: String
    let board: PreviewBoard
    @PanelState private var height: CGFloat = 44
    @PanelState private var failed = false

    var body: some View {
        if !failed
            && text.range(
                of: #"[|$<\x60]|\\[\[(]|\*[^*]+\*|__|~~|\]\(|(?m)^\s*(?:#{1,6} |[-*+>] |\d+\. )"#,
                options: .regularExpression) != nil
        {
            AnswerWeb(text: text, board: board, height: $height, failed: $failed)
                .frame(maxWidth: .infinity).frame(height: height)
        } else {
            Text(verbatim: text).lineSpacing(6).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
        }
    }
}

final class AnswerWebView: WKWebView {
    override func scrollWheel(with event: NSEvent) {
        if abs(event.scrollingDeltaY) > abs(event.scrollingDeltaX), let scroll = enclosingScrollView {
            scroll.scrollWheel(with: event)
        } else {
            super.scrollWheel(with: event)
        }
    }
}

struct AnswerWeb: NSViewRepresentable {
    let text: String
    let board: PreviewBoard
    @Binding var height: CGFloat
    @Binding var failed: Bool
    static var page: URL? {
        #if RENDER_TESTS
            return URL(fileURLWithPath: FileManager.default.currentDirectoryPath).appendingPathComponent(
                "Resources/Answer/index.html")
        #else
            return Bundle.main.url(forResource: "index", withExtension: "html", subdirectory: "Answer")
        #endif
    }
    func makeCoordinator() -> Handler { Handler(self) }
    func makeNSView(context: Context) -> AnswerWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.userContentController.add(context.coordinator, name: "answer")
        let web = AnswerWebView(frame: .zero, configuration: config)
        web.setValue(false, forKey: "drawsBackground")
        web.navigationDelegate = context.coordinator
        if let page = Self.page {
            web.loadFileURL(page, allowingReadAccessTo: page.deletingLastPathComponent())
        } else {
            DispatchQueue.main.async { failed = true }
        }
        return web
    }
    func updateNSView(_ web: AnswerWebView, context: Context) {}
    static func dismantleNSView(_ web: AnswerWebView, coordinator: Handler) {
        web.navigationDelegate = nil
        web.configuration.userContentController.removeScriptMessageHandler(forName: "answer")
        web.stopLoading()
    }
    @MainActor final class Handler: NSObject, WKNavigationDelegate, WKScriptMessageHandler {
        var owner: AnswerWeb
        init(_ owner: AnswerWeb) { self.owner = owner }
        func webView(
            _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
            decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
        ) {
            decisionHandler(
                action.request.url?.standardizedFileURL == AnswerWeb.page?.standardizedFileURL
                    && action.targetFrame?.isMainFrame == true ? .allow : .cancel)
        }
        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
            webView.callAsyncJavaScript(
                "return await renderAnswer(source)", arguments: ["source": owner.text], in: nil, in: .page
            ) { [weak self] result in
                if case .failure = result { self?.owner.failed = true }
            }
        }
        func webViewWebContentProcessDidTerminate(_ webView: WKWebView) { owner.failed = true }
        func webView(
            _ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error
        ) { owner.failed = true }
        func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
            owner.failed = true
        }
        func userContentController(
            _ userContentController: WKUserContentController, didReceive message: WKScriptMessage
        ) {
            guard message.frameInfo.isMainFrame, let packet = message.body as? [String: Any],
                let kind = packet["type"] as? String
            else { return }
            if kind == "height", let h = packet["value"] as? Double, h.isFinite, h > 0 {
                if h > 60000 { owner.failed = true } else if abs(owner.height - h) > 0.5 { owner.height = h }
                return
            }
            guard let value = packet["value"] as? String, value.utf8.count <= 512 * 1024 else { return }
            switch kind {
            case "copy":
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(value, forType: .string)
            case "link":
                guard let url = URL(string: value), PreviewTab.valid(url) else { return }
                let tab = owner.board.add()
                tab.address = url.absoluteString
                tab.navigate()
            case "preview":
                let tab = owner.board.add()
                let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
                do {
                    try FileManager.default.createDirectory(
                        at: dir, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
                    tab.base = dir
                    let file = dir.appendingPathComponent("미리보기.html")
                    try Data(value.utf8).write(to: file, options: .withoutOverwriting)
                    tab.read(file)
                } catch { tab.issue = "미리보기를 열 수 없습니다." }
            default: break
            }
        }
    }
}
