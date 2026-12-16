import AppKit
import PDFKit
import WebKit

func emit(_ note: String, errors: [String] = [], images: [String] = []) -> Never {
    let value: [String: Any] = ["note": note, "errors": Array(errors.prefix(6)), "images": images]
    print(String(data: try! JSONSerialization.data(withJSONObject: value), encoding: .utf8)!)
    exit(0)
}
func save(_ image: NSImage, _ name: String) -> String? {
    guard let data = image.tiffRepresentation,
          let bytes = NSBitmapImageRep(data: data)?.representation(using: .png, properties: [:]),
          (try? bytes.write(to: URL(fileURLWithPath: name))) != nil else { return nil }
    return name
}
if CommandLine.arguments.last == "pdf" {
    guard let doc = PDFDocument(url: URL(fileURLWithPath: "document.pdf")), doc.pageCount > 0 else {
        emit("PDF 열기 실패", errors: ["PDF read failed"])
    }
    var errors = [String](), images = [String]()
    let n = min(300, doc.pageCount)
    for i in 0..<n {
        autoreleasepool {
            guard let page = doc.page(at: i) else { errors.append("page \(i+1) missing"); return }
            let bounds = page.bounds(for: .cropBox).insetBy(dx: -2, dy: -2)
            let text = page.string ?? ""
            if text.contains("\u{FFFD}\u{FFFD}") || text.contains("\u{0000}\u{0000}") {
                errors.append("page \(i+1) unreadable characters")
            }
            if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                errors.append("page \(i+1) empty text")
            }
            for j in 0..<min(page.numberOfCharacters, 20000) {
                let box = page.characterBounds(at: j)
                if !box.isEmpty && !bounds.contains(box) {
                    errors.append("page \(i+1) text outside crop"); break
                }
            }
            let bitmap = page.thumbnail(of: NSSize(width: 680, height: 920), for: .cropBox)
            if !bitmap.isValid { errors.append("page \(i+1) render failed") }
            if (i == 0 || i == n/2 || i == n-1), let path = save(bitmap, "page-\(i).png") { images.append(path) }
        }
    }
    emit("PDF \(n)/\(doc.pageCount)쪽 렌더·텍스트 경계 검사", errors: errors, images: images)
}
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
Task { @MainActor in
    do {
        let source = try String(contentsOfFile: "page.html", encoding: .utf8)
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.defaultWebpagePreferences.allowsContentJavaScript = false
        let rules = try await WKContentRuleListStore.default().compileContentRuleList(forIdentifier: "MPLayout",
            encodedContentRuleList: #"[{"trigger":{"url-filter":".*"},"action":{"type":"block"}}]"#)
        guard let rules else { emit("웹 검사 차단 규칙 미확인") }
        config.userContentController.add(rules)
        let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 1200, height: 760), configuration: config)
        let window = NSWindow(contentRect: view.frame, styleMask: .borderless, backing: .buffered, defer: false)
        window.contentView = view; window.alphaValue = 0; window.orderFront(nil)
        let csp = "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none';style-src 'unsafe-inline';img-src data:;form-action 'none';base-uri 'none'\">"
        view.loadHTMLString(csp + source, baseURL: nil)
        var errors = [String](), images = [String]()
        for width in [1200, 390] {
            window.setContentSize(NSSize(width: width, height: 760))
            try await Task.sleep(nanoseconds: 450_000_000)
            let script = """
            (() => {
              if (!document.body || document.readyState!=='complete') return null;
              const errors=[], w=innerWidth;
              if (document.documentElement.scrollWidth>w+2) errors.push('horizontal overflow');
              let rects=[];
              for (const el of Array.from(document.querySelectorAll('button,input,select,textarea')).slice(0,150)) {
                const r=el.getBoundingClientRect(), s=getComputedStyle(el);
                if (!r.width || !r.height || s.visibility==='hidden' || s.opacity==='0') continue;
                if (r.left < -2 || r.right > w+2) errors.push('control outside viewport');
                if (rects.some(b=>Math.min(b.right,r.right)-Math.max(b.left,r.left)>4 && Math.min(b.bottom,r.bottom)-Math.max(b.top,r.top)>4)) errors.push('overlapping controls');
                rects.push(r);
              }
              return [...new Set(errors)];
            })()
            """
            guard let defects = try await view.evaluateJavaScript(script, in: nil, contentWorld: .defaultClient) as? [String]
            else { emit("웹 렌더링 미확인") }
            errors += defects.map { "\(width)px " + $0 }
            let image = try await view.takeSnapshot(configuration: nil)
            if let file = save(image, "web-\(width).png") { images.append(file) }
        }
        emit("정적 HTML 390·1200px 경계·컨트롤 겹침 검사", errors: errors, images: images)
    } catch { emit("웹 렌더링 미확인") }
}
app.run()
