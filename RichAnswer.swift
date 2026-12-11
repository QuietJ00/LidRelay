import SwiftUI
import WebKit

struct AnswerBody: View, Equatable {
    static func ==(a:Self,b:Self)->Bool {a.text==b.text && a.board===b.board}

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
            Text(verbatim: text).onChange(of:text) { _,_ in if failed {failed=false} }.lineSpacing(6).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
        }
    }
}

final class AnswerWebView: WKWebView {
    private var vertical:Bool?
    override func scrollWheel(with event: NSEvent) {
        if event.phase == .began || event.phase == .mayBegin {vertical=nil}
        let x=abs(event.scrollingDeltaX),y=abs(event.scrollingDeltaY)
        if (vertical==nil || (event.phase.isEmpty && event.momentumPhase.isEmpty)) && max(x,y)>0 {
            vertical = y>=x
        }
        defer {if event.momentumPhase == .ended || event.phase == .cancelled {vertical=nil}}
        if vertical != false, let scroll = enclosingScrollView {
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
    func updateNSView(_ web: AnswerWebView, context: Context) {
        context.coordinator.owner=self
        context.coordinator.render(web)
    }
    static func dismantleNSView(_ web: AnswerWebView, coordinator: Handler) {
        coordinator.ready=false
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
            ready=true
            render(webView)
        }
        var ready=false
        private var rendering=false
        private var last:String?
        func render(_ web:WKWebView) {
            guard ready,!rendering,last != owner.text else {return}
            let value=owner.text
            rendering=true
            web.callAsyncJavaScript("return await renderAnswer(source)",arguments:["source":value],in:nil,in:.page) {
                [weak self,weak web] result in
                guard let self,let web,self.ready else {return}
                self.rendering=false;self.last=value
                if case .failure = result, self.owner.text==value { self.owner.failed=true;return }
                self.render(web)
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
