import SwiftUI
import CryptoKit
import ImageIO

struct WorkFrame: Decodable, Equatable {
    struct Page: Decodable, Equatable {
        let key, name, body: String
        var revision: Int? = nil
        var fingerprint: String? = nil
    }
    let attempt: String
    let cycle: Int
    let pages: [Page]
    let proofs: [String]
    let writing: Bool?
    var slide: Data? = nil
    // The images show an earlier version of the page.
    var stale: Bool? = nil
    // Why there are no web screens: "off" or "missing".
    var screens: String? = nil
    /// During a run old screens wait for new ones. Afterwards they can only differ from the
    /// delivered file, and may even be newer than it.
    func screensTitle(ended: Bool) -> LocalizedStringKey {
        stale != true ? "검사 화면" : ended ? "전달본과 다른 버전" : "이전 버전 화면"
    }
    var present: Bool { !pages.isEmpty || !proofs.isEmpty }
    /// The frame a finished job sends when the app asks once more.
    static func final(_ data: Data) -> WorkFrame? {
        struct Line: Decodable { let workspace: WorkFrame? }
        return data.split(separator: 10).compactMap { try? JSONDecoder().decode(Line.self, from: Data($0)).workspace }.last
    }
}

// Ephemeral. A partial draft is never a file, a revision target or an answer.
@MainActor final class WorkFeed: ObservableObject {
    @Published private(set) var latest: WorkFrame?
    @Published private(set) var previous: WorkFrame?
    private(set) var run = ""
    private var attempt: String?
    private var offered = false
    private var slides: [String: (WorkFrame.Page,Data)] = [:]
    func latestImageIndex(in pages: [WorkFrame.Page]) -> Int? {
        pages.lastIndex { slides[$0.key]?.0 == $0 }
    }
    func image(for page: WorkFrame.Page) -> NSImage? {
        guard let (saved,data) = slides[page.key], saved == page else { return nil }
        return NSImage(data: data)
    }
    /// After a job ends, only its screens stay. The files are listed below them.
    func lastScreens(run id: String, attempt: String?) -> WorkFrame? {
        guard run == id, let latest, !latest.proofs.isEmpty, attempt == nil || attempt == latest.attempt else { return nil }
        return WorkFrame(attempt: latest.attempt, cycle: latest.cycle, pages: [], proofs: latest.proofs, writing: nil, stale: latest.stale)
    }
    func clear() {
        slides.removeAll()
        latest = nil
        previous = nil
        run = ""
        attempt = nil
        offered = false
    }
    func receive(_ frame: WorkFrame, run id: String) -> Bool {
        if run != id { clear(); run = id }
        if attempt != frame.attempt { latest = nil; previous = nil; attempt = frame.attempt }
        if latest?.attempt != frame.attempt || latest?.cycle != frame.cycle { slides.removeAll() }
        if frame.writing == true, let page = frame.pages.last {
            if frame.slide != nil, slides[page.key] == nil, slides.count >= 24,
               let first = frame.pages.first(where: { slides[$0.key] != nil })?.key ?? slides.keys.first {
                slides[first] = nil
            }
            slides[page.key] = frame.slide.map { (page,$0) }
        }
        guard frame.present else {
            slides.removeAll()
            latest = nil
            previous = nil
            return false
        }
        if let old = latest, old.writing != true, old.pages != frame.pages {
            previous = old
        }
        if latest != frame { latest = frame }
        defer { offered = true }
        return !offered
    }
}

private struct WorkProof: View {
    let run, sha: String
    @PanelState private var image: NSImage?
    @PanelState private var failed = false
    @PanelState private var retry = 0
    var body: some View {
        SwiftUI.Group {
            if let image {
                Image(nsImage: image).resizable().aspectRatio(contentMode: .fit)
                    .accessibilityLabel("검사 화면")
            } else if failed {
                Button("다시 불러오기") { retry += 1 }
            } else {
                ProgressView().controlSize(.small)
            }
        }.frame(maxWidth: .infinity, minHeight: 92)
        .task(id: sha + "-\(retry)") {
            image = nil
            failed = false
            let data = await Task.detached { fetch("proof \(run) \(sha)").0 }.value
            guard !Task.isCancelled else { return }
            guard let data, data.count <= 3_000_000,
                  SHA256.hash(data: data).map({ String(format: "%02x", $0) }).joined() == sha,
                  let source = CGImageSourceCreateWithData(data as CFData,nil),
                  let bitmap = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                    kCGImageSourceCreateThumbnailFromImageAlways:true,
                    kCGImageSourceThumbnailMaxPixelSize:2400
                  ] as CFDictionary) else { failed = true; return }
            image = NSImage(cgImage: bitmap, size: .zero)
        }
    }
}

struct WorkPanel: View {
    let run: String
    @ObservedObject var model: Studio
    @ObservedObject var feed: WorkFeed
    let board: PreviewBoard
    @PanelState private var pageKey: String?
    @PanelState private var imageIndex = 0
    @PanelState private var showProof = true
    @PanelState private var comparing = false
    @PanelState private var history = false

    private func row(_ item: RunEvent, running: Bool) -> some View {
        HStack(alignment: .top, spacing: 9) {
            if running && item.state == "running" {
                ProgressView().controlSize(.small).frame(width: 16, height: 17)
            } else {
                Image(systemName: item.state == "running" ? "minus" : item.symbol)
                    .foregroundStyle(.secondary).frame(width: 16, height: 17)
            }
            VStack(alignment: .leading, spacing: 3) {
                HStack {
                    Text(tr(item.title)).fontWeight(.medium)
                    Spacer()
                    if let date = item.timestamp { Text(date,style:.time).font(.caption).foregroundStyle(.secondary) }
                }
                if !item.detail.isEmpty {
                    Text(verbatim:item.displayDetail).lineLimit(history ? nil : 2)
                        .font(.callout).foregroundStyle(.secondary).help(item.displayDetail)
                }
            }
        }
    }
    private func content(_ page: WorkFrame.Page) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(verbatim: page.name).font(.headline)
            if !page.body.isEmpty { Text(verbatim: page.body).font(page.body.first == "L" && page.body.contains(" · +") ? .system(.callout, design: .monospaced) : .body).lineSpacing(4) }
        }.textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth:.infinity,alignment:.leading)
    }
    @ViewBuilder private func draft(_ f: WorkFrame, ended: Bool = false) -> some View {
        let pinned = f.pages.firstIndex { $0.key == pageKey }
        let pictures = !f.proofs.isEmpty && (showProof || f.pages.isEmpty) && pinned == nil
        let retained = f.writing == true ? nil : feed.latestImageIndex(in:f.pages)
        let page = pinned ?? retained ?? max(0,f.pages.count-1)
        let count = pictures ? f.proofs.count : f.pages.count
        let index = pictures ? min(imageIndex,count-1) : page
        HStack(spacing: 8) {
            if !f.proofs.isEmpty && !f.pages.isEmpty {
                Button {
                    pageKey = nil
                    showProof = !pictures
                } label: {
                    Image(systemName: pictures ? "text.alignleft" : "photo")
                        .accessibilityLabel(pictures ? "내용 보기" : "검사 화면")
                }.help(pictures ? "내용 보기" : "검사 화면")
            }
            Text(pictures ? f.screensTitle(ended: ended) : f.writing == true ? "작성 중" : "진행본")
                .fontWeight(.medium)
            Spacer()
            if count > 1 {
                Button {
                    if pictures { imageIndex = index-1 } else { pageKey = f.pages[index-1].key }
                } label: { Image(systemName:"chevron.left") }.disabled(index == 0).accessibilityLabel("이전 화면")
                Text("\(index+1) / \(count)").monospacedDigit().foregroundStyle(.secondary)
                Button {
                    if pictures { imageIndex = index+1 } else { pageKey = f.pages[index+1].key }
                } label: { Image(systemName:"chevron.right") }.disabled(index+1 >= count).accessibilityLabel("다음 화면")
            }
            if pinned != nil {
                Button { pageKey = nil } label: { Image(systemName:"arrow.down.to.line") }.named("최신 내용 따라가기")
            }
        }.frame(minHeight:24)
        if pictures, f.proofs.indices.contains(index) {
            WorkProof(run:run,sha:f.proofs[index]).id(run + f.proofs[index])
        } else if f.pages.indices.contains(page) {
            let item = f.pages[page]
            if let old = feed.previous?.pages.first(where: { $0.key == item.key }),
               old.body != item.body || old.name != item.name {
                DisclosureGroup("이전 내용", isExpanded:$comparing) {
                    content(old).foregroundStyle(.secondary).padding(.vertical,8)
                }
            }
            if let picture = feed.image(for: item) {
                Image(nsImage: picture).resizable().scaledToFit()
                    .accessibilityLabel(Text(verbatim: item.name + " " + item.body))
                DisclosureGroup("내용 보기") { content(item) }
            } else { content(item) }
        }
        if let reason = f.screens, f.proofs.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                Text(reason == "off" ? "격리 브라우저가 꺼져 있어 웹 화면을 표시하지 않습니다. 켜면 다음 작업부터 표시합니다."
                                     : "실행기에 격리 브라우저가 없어 웹 화면을 표시할 수 없습니다.")
                    .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                if reason == "off" { Button("스킬 및 도구 열기") { SkillPreferences.shared.show() } }
            }
        }
    }
    var body: some View {
        let job = model.byID[run]
        let turn = model.turns.first { $0.id == run }
        let events = turn?.events ?? []
        let running = job?.status == "running" && job?.finished == false && turn?.approval == nil
        let distributing = events.contains { $0.title == "작업 분배" && $0.state == "running" }
        let active = events.filter {
            running && ($0.state == "running" || (distributing && ["Claude","Codex","Antigravity"].contains($0.title)))
        }
        let visible = history ? events : active
        let showingDraft = running && feed.run == run && feed.latest?.present == true &&
            (job?.attemptID == nil || job?.attemptID == feed.latest?.attempt)
        let last = running || turn?.approval != nil ? nil : feed.lastScreens(run: run, attempt: job?.attemptID)
        let title = [job?.phase,job?.label].compactMap { $0 }.first { !$0.isEmpty } ?? "작업 과정"
        ScrollView {
            VStack(alignment:.leading,spacing:14) {
                Button { history.toggle() } label: {
                    HStack {
                        Text(tr(title)).font(.headline)
                        Spacer()
                        Text("\(events.count)").monospacedDigit().foregroundStyle(.secondary)
                        Image(systemName:history ? "chevron.up":"chevron.down").font(.caption)
                    }.contentShape(Rectangle())
                }.buttonStyle(.plain).disabled(events.isEmpty)
                if running { LiveBrowserPanel(run:run).id(run) }
                if !AgentTrace.lanes(events).isEmpty {
                    AgentNetwork(graph:AgentGraph(events:events,agents:turn?.agents ?? [],talk:turn?.talk ?? [],phase:job?.phase,live:running,finished:job?.finished == true,
                                                  succeeded:JobAlerts.notice(job?.status ?? "") == "작업 완료"),events:events).id(run)
                    if history { AgentTrace(events:events,live:running) }
                }
                if !history, let last {
                    draft(last, ended: true)
                    Divider()
                }
                if showingDraft && !history, let frame = feed.latest {
                    draft(frame)
                    Divider()
                }
                ForEach(visible.indices,id:\.self) { i in row(visible[i],running:running) }
                if !history && visible.isEmpty, let last = events.last { row(last,running:false) }
                if let t = turn, !t.files.isEmpty {
                    Divider()
                    ForEach(t.files.indices,id:\.self) { i in
                        Button { board.openVersion(run,i,turns:model.turns) } label: {
                            Label(t.files[i].name,systemImage:"doc").lineLimit(1).truncationMode(.middle)
                        }.foregroundStyle(Color.accentColor)
                    }
                }
                if history && showingDraft, let f = feed.latest {
                    Divider()
                    draft(f)
                }
            }.padding(16).frame(maxWidth:.infinity,alignment:.leading)
        }
        // The live connection can close before the delivered version arrives.
        .task(id: "\(run)-\(running)") {
            guard !running, job != nil else { return }
            let data = await Task.detached { fetch("stream \(run) live").0 }.value
            guard !Task.isCancelled, model.current?.id == run, let frame = data.flatMap(WorkFrame.final) else { return }
            _ = feed.receive(frame, run: run)
        }
    }
}
