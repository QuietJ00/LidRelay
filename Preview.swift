import PDFKit
import Quartz
import SwiftUI
import WebKit

@MainActor final class PreviewTab: NSObject, ObservableObject, Identifiable, WKNavigationDelegate {
    let id = UUID()
    @Published var title = tr("새 탭")
    @Published var address = ""
    @Published var issue = ""
    @Published var loading = false
    @Published var local: URL?
    private var slidesCache: CompareCache?
    @Published var displayPDF: URL?
    @Published var excerpt: EvidenceExcerpt?
    var evidenceRun: String?
    func loadEvidence(_ run: String, id: String, line: String, offset: Int? = nil) {
        worker?.cancel()
        issue = ""
        evidenceRun = run
        title = id
        loading = true
        worker = Task { [weak self] in
            do {
                var request = ["action":"extract","thread":run,"id":id,"line":line]
                if let offset { request["offset"] = String(offset) }
                let reply = try await libraryCall(request)
                try Task.checkCancellation()
                guard let self, !self.closed else { return }
                self.excerpt = reply.extract
                self.title = reply.extract?.name ?? id
                self.loading = false
            } catch { if !Task.isCancelled { self?.failed(error) } }
        }
    }
    @Published var source: String?
    @Published var showCode = false
    @Published var browser: WKWebView?
    private var titleObservation: NSKeyValueObservation?
    let target = FeedbackTarget()
    @Published var commenting = false
    @Published var picking = false
    @Published var comment = ""
    @Published var anchor = ""
    @Published var slide = ""
    @Published var includeFile = false
    @Published var version: RevisionItem?
    @Published var comparing = false
    var liveRun: String?
    var origin: String?
    var base: URL?
    var worker: Task<Void, Never>?
    let android = AndroidSession()
    var closed = false
    func dispose() {
        android.stop()
        closed = true
        worker?.cancel()
        browser?.stopLoading()
        target.detach()
        browser?.configuration.userContentController.removeScriptMessageHandler(
            forName: "localFrame", contentWorld: .defaultClient)
        browser = nil
        // Clear the URL first so closing a text tab cannot fall through to Quick Look.
        displayPDF = nil
        slidesCache = nil
        local = nil
        source = nil
        if let base { try? FileManager.default.removeItem(at: base) }
    }
    deinit { if let base { try? FileManager.default.removeItem(at: base) } }
    /// Use the committed URL, never an unsubmitted edit in the address field.
    var alternativeHome: (String, String)? {
        guard let url = browser?.url, url.scheme == "https", url.port == nil,
              url.path.isEmpty || url.path == "/", url.query == nil, url.fragment == nil else { return nil }
        switch url.host?.lowercased() {
        case "www.naver.com", "naver.com": return ("네이버 모바일 홈", "https://m.naver.com/")
        case "m.naver.com": return ("네이버 PC 홈", "https://www.naver.com/")
        default: return nil
        }
    }
    func fitPage() async {
        guard local == nil, let web = browser, let url = web.url else { return }
        let script = "Math.max(document.documentElement.scrollWidth, document.body?.scrollWidth || 0)"
        guard let width = try? await web.evaluateJavaScript(script, in: nil, contentWorld: .defaultClient) as? NSNumber,
              web === browser, web.url == url, !closed, width.doubleValue > 0, web.bounds.width > 0 else { return }
        web.pageZoom = min(1, max(0.25, web.bounds.width / width.doubleValue))
    }
    func navigate() {
        var value = address.trimmingCharacters(in: .whitespacesAndNewlines)
        if !value.contains("://") {
            value = (value.hasPrefix("localhost:") || value.hasPrefix("127.0.0.1:") ? "http://" : "https://") + value
        }
        guard local == nil, let url = URL(string: value), Self.valid(url) else {
            issue = "HTTP 또는 HTTPS 주소를 확인하세요."
            return
        }
        issue = ""
        address = url.absoluteString
        title = url.host ?? tr("웹")
        if browser == nil { browser = makeWeb() }
        browser?.load(URLRequest(url: url))
    }
    static func valid(_ url: URL) -> Bool {
        ["https", "http"].contains(url.scheme?.lowercased() ?? "") && url.host?.isEmpty == false && url.user == nil
            && url.password == nil
    }
    private func makeWeb() -> WKWebView {
        let config = WKWebViewConfiguration()
        if local != nil {
            target.observeEmbeddedPage(config)
        } else if let version = Bundle(path: "/Applications/Safari.app")?
            .object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String {
            // Bare WebKit is served the legacy Google layout even in desktop mode.
            config.applicationNameForUserAgent = "Version/\(version) Safari/605.1.15"
        }
        config.websiteDataStore = .nonPersistent()
        config.preferences.javaScriptCanOpenWindowsAutomatically = false
        let web = WKWebView(frame: .zero, configuration: config)
        web.navigationDelegate = self
        web.allowsBackForwardNavigationGestures = true
        if local == nil {
            titleObservation = web.observe(\.title, options: [.new]) { [weak self] view, _ in
                Task { @MainActor in if let title = view.title, !title.isEmpty { self?.title = title } }
            }
        }
        return web
    }
    func webView(
        _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
        decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
        guard let url = action.request.url else {
            decisionHandler(.cancel)
            return
        }
        if local != nil {
            decisionHandler(
                url.absoluteString == "about:blank" || url.absoluteString == "about:srcdoc" ? .allow : .cancel)
            return
        }
        guard Self.valid(url) else {
            decisionHandler(.cancel)
            return
        }
        if action.targetFrame == nil {
            decisionHandler(.cancel)
            if action.navigationType == .linkActivated { webView.load(action.request) }
            return
        }
        decisionHandler(.allow)
    }
    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        loading = true
        issue = ""
    }
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        loading = false
        if local == nil {
            address = webView.url?.absoluteString ?? address
            title = webView.title.flatMap { $0.isEmpty ? nil : $0 } ?? webView.url?.host ?? tr("웹")
        }
    }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error)
    { failed(error) }
    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { failed(error) }
    func failed(_ error: Error) {
        loading = false
        if (error as NSError).code != NSURLErrorCancelled { issue = error.localizedDescription }
    }
    @Published private(set) var interactiveHTML = false
    func displayHTML(interactive: Bool) {
        guard !closed, local != nil, let web = browser, let text = source else { return }
        interactiveHTML = interactive
        let policy =
            "default-src 'none'; script-src \(interactive ? "'unsafe-inline'" : "'none'"); style-src 'unsafe-inline'; img-src data: blob:; font-src data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-src 'none'"
        let doc = "<meta http-equiv=\"Content-Security-Policy\" content=\"" + policy + "\">" + text
        let safe = doc.replacingOccurrences(of: "&", with: "&amp;").replacingOccurrences(
            of: "\"", with: "&quot;")
        web.loadHTMLString(
            "<style>body{margin:0;background:white}iframe{border:0;width:100%;height:100%}</style><iframe sandbox=\"\(interactive ? "allow-scripts" : "")\" srcdoc=\""
                + safe + "\"></iframe>", baseURL: nil)
    }
    private func loadOffline() async throws {
        let web = makeWeb()
        let rules = try await WKContentRuleListStore.default().compileContentRuleList(
            forIdentifier: "LidRelayOffline1",
            encodedContentRuleList:
                #"[{"trigger":{"url-filter":"^[a-z]+://"},"action":{"type":"block"}}]"#)
        guard !closed else { return }
        guard let rules else { throw CocoaError(.fileReadUnknown) }
        web.configuration.userContentController.add(rules)
        browser = web
        displayHTML(interactive: false)
    }

    func previewDraft(_ text: String, file: URL) async {
        guard !closed, browser == nil, local == nil, file.isFileURL,
              ["html","htm"].contains(file.pathExtension.lowercased()), text.utf8.count <= 2_097_152 else {
            issue = String(localized: "미리보기를 열 수 없습니다.")
            return
        }
        local = file
        source = text
        loading = true
        do { try await loadOffline() } catch { failed(error) }
    }

    func read(_ url: URL, published: Bool = false) {
        title = url.lastPathComponent
        if url.isFileURL && url.pathExtension.lowercased() == "apk" {
            local = url
            loading = false
            return
        }
        loading = true
        worker = Task {
            do {
                if published, url.pathExtension.lowercased() == "pptx",
                   let cache = try? CompareCache() {
                    guard url.isFileURL,
                          try url.resourceValues(forKeys:[.isRegularFileKey]).isRegularFile == true,
                          try url.resourceValues(forKeys:[.isSymbolicLinkKey]).isSymbolicLink != true
                    else { throw CocoaError(.fileReadUnsupportedScheme) }
                    let conversion = Task.detached(priority:.userInitiated) { try cache.pages(url) }
                    let pdf = try? await withTaskCancellationHandler {
                        try await conversion.value
                    } onCancel: { conversion.cancel() }
                    guard !closed else { return }
                    slidesCache = cache
                    displayPDF = pdf
                    local = url
                    loading = false
                    return
                }
                let text = try await Task.detached(priority: .userInitiated) { () throws -> String? in
                    guard try url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true else {
                        throw CocoaError(.fileReadUnsupportedScheme)
                    }
                    let ext = url.pathExtension.lowercased()
                    guard
                        "html htm css swift py sh zsh rb java js jsx mjs cjs ts tsx vue svelte go rs c cpp h hpp sql md markdown txt log csv tsv json jsonl yaml yml xml toml kt php r"
                            .split(separator: " ").contains(Substring(ext))
                            || ["Makefile", "Dockerfile", "Gemfile"].contains(url.lastPathComponent)
                    else { return nil }
                    let f = try FileHandle(forReadingFrom: url)
                    defer { try? f.close() }
                    let data = try f.read(upToCount: 2_097_153) ?? Data()
                    guard data.count <= 2_097_152 else {
                        throw ResultTransfer.Failure(message: "텍스트 미리보기는 2 MB까지 지원합니다.")
                    }
                    guard let s = String(data: data, encoding: .utf8) else {
                        throw ResultTransfer.Failure(message: "UTF-8 형식의 텍스트만 표시할 수 있습니다.")
                    }
                    return s
                }.value
                guard !closed else { return }
                local = url
                source = text
                if text != nil, ["html", "htm"].contains(url.pathExtension.lowercased()) {
                    try await loadOffline()
                } else {
                    loading = false
                }
            } catch { failed(error) }
        }
    }
}

@MainActor final class PreviewBoard: ObservableObject {
    let feed = WorkFeed()
    func workspace(_ run: String) {
        if let i = tabs.firstIndex(where: { $0.liveRun == run }) {
            selected = i
            visible = true
            return
        }
        let t = target()
        t.liveRun = run
        t.origin = "live-" + run
        t.title = tr("작업 현황")
        objectWillChange.send()
    }
    @Published var tabs = [PreviewTab()]
    @Published var selected = 0
    @Published var visible = false
    @Published var expanded = false
    var current: PreviewTab { tabs[selected] }
    func stopEmulators() { for tab in tabs { tab.android.stop() } }
    func hide() {
        stopEmulators()
        expanded = false
        visible = false
    }
    @discardableResult func add() -> PreviewTab {
        let t = PreviewTab()
        tabs.append(t)
        selected = tabs.count - 1
        visible = true
        return t
    }
    func close(_ i: Int) {
        tabs[i].dispose()
        if tabs.count == 1 {
            tabs = [PreviewTab()]
            hide()
            return
        }
        if selected >= i && selected > 0 { selected -= 1 }
        tabs.remove(at: i)
    }
    private func target() -> PreviewTab {
        visible = true
        if current.liveRun == nil && current.evidenceRun == nil && current.local == nil && current.browser == nil && current.address.isEmpty && !current.loading
            && current.issue.isEmpty
        {
            return current
        }
        return add()
    }
    func evidence(_ run: String, _ citation: String) {
        let parts = citation.components(separatedBy: ":L")
        guard parts.count == 2 else { return }
        target().loadEvidence(run, id: parts[0], line: parts[1])
    }
    func file(_ url: URL) {
        if let i = tabs.firstIndex(where: { $0.local == url }) {
            visible = true
            selected = i
            return
        }
        visible = true
        target().read(url)
    }
    func openAPK(_ url: URL) {
        guard url.isFileURL, url.pathExtension.lowercased() == "apk" else {return}
        file(url)
        if CommandLine.arguments.count == 3, CommandLine.arguments[1] == "--run-apk",
           URL(fileURLWithPath:CommandLine.arguments[2]) == url {
            current.android.start(url)
        }
        visible = true
    }
    func choose() {
        let p = NSOpenPanel()
        p.canChooseDirectories = false
        p.allowsMultipleSelection = true
        p.prompt = tr("미리보기")
        p.begin { [weak self] response in if response == .OK { for u in p.urls { self?.file(u) } } }
    }
    func result(_ files: [PublishedFile], runID: String, index: Int) {
        let file = files[index]
        let identity = runID + "-" + String(index) + "-" + file.sha
        if let i = tabs.firstIndex(where: { $0.origin == identity && $0.issue.isEmpty }) {
            visible = true
            selected = i
            return
        }
        let t = target()
        t.origin = identity
        t.title = file.name
        t.loading = true
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("LidRelay-" + UUID().uuidString)
        t.worker = Task {
            do {
                let u = try await Task.detached(priority: .userInitiated) {
                    try FileManager.default.createDirectory(
                        at: dir, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
                    return try ResultTransfer.download(file, runID: runID, index: index, destination: dir)
                }.value
                guard !t.closed else {
                    try? FileManager.default.removeItem(at: dir)
                    return
                }
                t.base = dir
                t.read(u, published: true)
            } catch {
                try? FileManager.default.removeItem(at: dir)
                t.failed(error)
            }
        }
    }
}

struct LiveWeb: NSViewRepresentable {
    let web: WKWebView
    func makeNSView(context: Context) -> WKWebView { web }
    func updateNSView(_ view: WKWebView, context: Context) {}
}
private struct LocalDocument: NSViewRepresentable {
    let url: URL
    let target: FeedbackTarget
    func makeNSView(context: Context) -> NSView {
        if url.pathExtension.lowercased() == "pdf", let document = PDFDocument(url: url) {
            let v = PDFView()
            v.document = document
            v.autoScales = true
            target.pdf = v
            return v
        }
        if let view = QLPreviewView(frame: .zero, style: .normal) {
            view.previewItem = url as NSURL
            return view
        }
        return NSTextField(labelWithString: tr("미리보기를 지원하지 않는 형식입니다."))
    }
    static func dismantleNSView(_ view: NSView, coordinator: ()) {
        (view as? QLPreviewView)?.close()
        (view as? PDFView)?.document = nil
    }
    func updateNSView(_ view: NSView, context: Context) {}
}
struct SourceView: NSViewRepresentable {
    let text: String
    let target: FeedbackTarget
    let firstLine: Int
    func makeNSView(context: Context) -> NSScrollView {
        target.firstLine = firstLine
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        let field = NSTextView(usingTextLayoutManager: false)
        field.autoresizingMask = [.width]
        field.isVerticallyResizable = true
        field.isHorizontallyResizable = false
        field.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        field.textContainer?.widthTracksTextView = true
        field.layoutManager?.allowsNonContiguousLayout = true
        field.allowsUndo = false
        field.isEditable = false
        field.isRichText = false
        field.isAutomaticLinkDetectionEnabled = false
        field.font = .monospacedSystemFont(ofSize: 12.5, weight: .regular)
        field.textContainerInset = NSSize(width: 13, height: 15)
        field.textColor = .textColor
        field.string = text
        scroll.documentView = field
        target.editor = field
        return scroll
    }
    static func dismantleNSView(_ scroll: NSScrollView, coordinator: ()) {
        if let field = scroll.documentView as? NSTextView {
            field.delegate = nil
            field.string = ""
        }
        scroll.documentView = nil
    }
    func updateNSView(_ view: NSScrollView, context: Context) {}
}
private struct TabName: View {
    @ObservedObject var tab: PreviewTab
    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: tab.liveRun != nil ? "waveform.path.ecg" : tab.local != nil ? "doc" : "globe").foregroundStyle(.secondary)
            Text(tab.title).lineLimit(1).truncationMode(.middle)
        }.font(.system(size: 12, weight: .medium)).help(tab.title)
    }
}
private struct PreviewContent: View {
    @ObservedObject var tab: PreviewTab
    let choose: () -> Void
    let allowAttachments: Bool
    let insert: (String, URL?) -> Void
    private var location: some View {
        HStack(spacing: 7) {
            if let web = tab.browser {
                Menu {
                    if let home = tab.alternativeHome {
                        Button(home.0) {
                            web.pageZoom = 1
                            tab.address = home.1
                            tab.navigate()
                        }
                        Divider()
                    }
                    Button("창 너비에 맞추기") { Task { await tab.fitPage() } }
                    Button("실제 크기") { web.pageZoom = 1 }
                    Button("확대") { web.pageZoom = min(3, web.pageZoom + 0.1) }
                    Button("축소") { web.pageZoom = max(0.25, web.pageZoom - 0.1) }
                } label: {
                    Image(systemName: "globe").frame(width: 20, height: 24)
                }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                    .accessibilityLabel("페이지 표시 설정").help("페이지 표시 설정")
            } else {
                Image(systemName: "globe").foregroundStyle(.secondary)
            }
            TextField("URL 입력", text: $tab.address).textFieldStyle(.plain).onSubmit { tab.navigate() }
            Button {
                tab.navigate()
            } label: {
                Image(systemName: "arrow.right").frame(width: 19, height: 22)
            }.named("이동")
        }.padding(.horizontal, 9).frame(height: 31).background(
            Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 9))
    }
    var body: some View {
        VStack(spacing: 0) {
            if !tab.issue.isEmpty {
                Text(tr(tab.issue)).font(.callout).foregroundStyle(.secondary).lineLimit(3).padding(10)
            }
            if let web = tab.browser {
                HStack(spacing: 8) {
                    if tab.local == nil {
                        Button {
                            web.goBack()
                        } label: {
                            Image(systemName: "chevron.left").frame(width: 21, height: 26)
                        }.disabled(!web.canGoBack).named("뒤로")
                        Button {
                            web.goForward()
                        } label: {
                            Image(systemName: "chevron.right").frame(width: 21, height: 26)
                        }.disabled(!web.canGoForward).named("앞으로")
                        location
                        Button {
                            if tab.loading {
                                web.stopLoading()
                                tab.loading = false
                            } else {
                                web.reload()
                            }
                        } label: {
                            Image(systemName: tab.loading ? "xmark" : "arrow.clockwise").frame(width: 22, height: 26)
                        }.named(tab.loading ? "중지" : "새로고침")
                    } else {
                        Label("로컬 HTML", systemImage: "lock").foregroundStyle(.secondary)
                        Spacer()
                        if !tab.showCode {
                            if tab.interactiveHTML {
                                Button { tab.displayHTML(interactive: true) } label: {
                                    Image(systemName: "arrow.counterclockwise").frame(width: 24, height: 26)
                                }.help("처음부터 실행").accessibilityLabel("처음부터 실행")
                            }
                            Button {
                                tab.displayHTML(interactive: !tab.interactiveHTML)
                            } label: {
                                Image(systemName: tab.interactiveHTML ? "stop.fill" : "play.fill")
                                    .frame(width: 24, height: 26)
                            }.help(tab.interactiveHTML ? "스크립트 중지" : "격리된 화면에서 스크립트 실행")
                            .accessibilityLabel(tab.interactiveHTML ? "스크립트 중지" : "스크립트 실행")
                        }
                        Picker("표시", selection: $tab.showCode) {
                            Text("미리보기").tag(false)
                            Text("코드").tag(true)
                        }.labelsHidden().pickerStyle(.segmented).frame(width: 135)
                    }
                }.padding(.horizontal, 12).frame(height: 46)
                Divider()
                if tab.showCode {
                    SourcePages(text: tab.source ?? "", target: tab.target)
                } else {
                    LiveWeb(web: web).overlay { RegionPick(tab: tab) }
                }
            } else if tab.loading {
                Spacer()
                ProgressView().controlSize(.small)
                Spacer()
            } else if let row = tab.excerpt, let run = tab.evidenceRun {
                HStack {
                    Text(verbatim: "\(row.id) · L\(row.line)").font(.caption.monospacedDigit())
                    Spacer()
                    if let next = row.nextOffset == nil ? row.nextLine : row.line {
                        Button("다음 부분") { tab.loadEvidence(run, id: row.id, line: String(next), offset: row.nextOffset) }
                    }
                }.padding(.horizontal, 12).frame(height: 38)
                Divider()
                SourcePages(text: row.text, target: tab.target).id(row.text)
            } else if let text = tab.source {
                SourcePages(text: text, target: tab.target)
            } else if let url = tab.local, url.pathExtension.lowercased() == "apk" {
                AndroidPreview(url:url,session:tab.android)
            } else if let url = tab.local, tab.imageFile {
                ReviewImage(url: url, tab: tab)
            } else if let url = tab.local, !tab.closed {
                LocalDocument(url: tab.displayPDF ?? url, target: tab.target).id(tab.displayPDF ?? url)
            } else {
                Spacer()
                VStack(spacing: 14) {
                    location
                    Button(action: choose) { Label("파일 열기", systemImage: "folder").frame(height: 28) }.help(
                        "맥북에서 미리볼 파일 선택")
                }.frame(maxWidth: 410).padding(.horizontal, 26)
                Spacer()
            }
            if (tab.local != nil && tab.local?.pathExtension.lowercased() != "apk") || tab.browser != nil {
                Divider()
                FeedbackBar(tab: tab, allowAttachments: allowAttachments, insert: insert)
            }
        }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
struct PreviewPane: View {
    @ObservedObject var board: PreviewBoard
    @ObservedObject var model: Studio
    let sending: Bool
    let allowAttachments: Bool
    let insert: (String, URL?) -> Void
    private func chip(_ i: Int, _ t: PreviewTab) -> some View {
        HStack(spacing: 5) {
            Button {
                board.selected = i
            } label: {
                TabName(tab: t).frame(maxWidth: 132, alignment: .leading).contentShape(Rectangle())
            }
            Button {
                board.close(i)
            } label: {
                Image(systemName: "xmark").font(.system(size: 10)).frame(width: 19, height: 24)
            }.named("탭 닫기")
        }.padding(.leading, 9).padding(.trailing, 4).frame(height: 25)
            .background(Color.primary.opacity(board.selected == i ? 0.08 : 0), in: RoundedRectangle(cornerRadius: 8))
            .id(t.id)
    }
    private var tabStrip: some View {
        ScrollViewReader { reader in
            ScrollView(.horizontal) {
                HStack(spacing: 4) {
                    ForEach(Array(board.tabs.enumerated()), id: \.element.id) { i, t in chip(i, t) }
                }.frame(height: 30)
            }.scrollIndicators(.hidden).onChange(of: board.current.id, initial: true) { _, id in
                DispatchQueue.main.async { reader.scrollTo(id, anchor: .center) }
            }
        }.frame(height: 30)
    }
    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 5) {
                tabStrip
                Button {
                    board.add()
                } label: {
                    Image(systemName: "plus").frame(width: 26, height: 28)
                }.named("새 탭")
                Button {
                    board.choose()
                } label: {
                    Image(systemName: "folder").frame(width: 26, height: 28)
                }.named("파일 열기")
                Button {
                    board.expanded.toggle()
                } label: {
                    Image(
                        systemName: board.expanded
                            ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right"
                    ).frame(width: 26, height: 28)
                }.disabled(sending).named(board.expanded ? "분할 보기" : "넓게 보기")
                Button {
                    board.hide()
                } label: {
                    Image(systemName: "sidebar.right").font(.system(size: 16)).frame(width: 26, height: 28)
                }.named("미리보기 접기")
            }.padding(.leading, board.expanded ? 122 : 12).padding(.trailing, 14).frame(height: 42)
            Divider()
            if let run = board.current.liveRun {
                WorkPanel(run:run, model:model, feed:board.feed, board:board).id(board.current.id)
            } else {
            RevisionPanel(tab: board.current, board: board, model: model, sending: sending) {
                PreviewContent(
                    tab: board.current, choose: board.choose, allowAttachments: allowAttachments, insert: insert
                ).id(board.current.id).disabled(sending)
            }.id(board.current.id)
            }
        }.buttonStyle(.plain).background(Look.canvas)
            .dropDestination(for: URL.self) { urls, _ in
                let files = urls.filter { $0.isFileURL }
                for file in files { board.file(file) }
                return !files.isEmpty
            }
    }
}
