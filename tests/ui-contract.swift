import AppKit
import SwiftUI

// Test-only probes on real controls. Keep every occurrence to detect duplicate paths.
private struct Frames: PreferenceKey {
    static let defaultValue: [String: [CGRect]] = [:]
    static func reduce(value: inout [String: [CGRect]], nextValue: () -> [String: [CGRect]]) {
        value.merge(nextValue(), uniquingKeysWith: +)
    }
}
extension View {
    func measureControl(_ name: String) -> some View {
        background(GeometryReader { geo in
            Color.clear.preference(key: Frames.self, value: [name: [geo.frame(in: .named("fixture"))]])
        })
    }
}

@MainActor private struct Fixture {
    let directory: URL?
    let dark: Bool

    func render<V: View>(_ name: String, _ view: V, width: CGFloat, height: CGFloat,
                         keys: [String]) -> [String: CGRect] {
        var frames = Frames.defaultValue
        let host = NSHostingView(rootView: view.coordinateSpace(name: "fixture")
            .onPreferenceChange(Frames.self) { frames = $0 }
            .background(Color(nsColor: .windowBackgroundColor))
            .environment(\.colorScheme, dark ? .dark : .light))
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: host.fittingSize),
                              styleMask: .borderless, backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.15))
        host.layoutSubtreeIfNeeded()
        let bounds = host.bounds
        print(name, bounds.size, frames.count, "controls")
        if let directory {
            let image = host.bitmapImageRepForCachingDisplay(in: bounds)!
            host.cacheDisplay(in: bounds, to: image)
            let file = directory.appendingPathComponent(name + (dark ? "-dark.png" : "-light.png"))
            try! image.representation(using: .png, properties: [:])!.write(to: file)
        }
        precondition(abs(bounds.width - width) <= 1 && bounds.height > 0 && bounds.height <= height, name)
        precondition(Set(frames.keys) == Set(keys), "\(name) missing or unexpected controls \(frames.keys)")
        var checked: [String: CGRect] = [:]
        for (id, list) in frames {
            precondition(list.count == 1, "\(name) duplicate \(id)")
            let rect = list[0]
            precondition(!rect.isEmpty && bounds.insetBy(dx: -1, dy: -1).contains(rect), "\(name) clipped \(id)")
            for (other, previous) in checked {
                let area = rect.intersection(previous)
                precondition(area.width <= 1 || area.height <= 1, "\(name) overlap \(other) and \(id)")
            }
            checked[id] = rect
        }
        return checked
    }

    func check(_ store: Store, _ model: Studio) {
        let general = render("settings", settingsFixture(store), width: 672, height: 480,
                             keys: ["appearance-label", "language-label", "appearance", "language", "update"])
        for pair in [("appearance", "language"), ("appearance-label", "language-label")] {
            precondition(abs(general[pair.0]!.minX - general[pair.1]!.minX) <= 1, "Settings columns")
        }
        let settings = ["refresh", "settings", "new"]
        let windows = ["5시간", "주간"]
        let columns = ["remaining", "reset"] + windows.flatMap { ["value-"+$0, "time-"+$0, "gauge-"+$0] }
        store.errors = [:]
        store.groups = []
        _ = render("empty", Panel(s: store), width: 356, height: 360, keys: settings + ["remaining", "reset"])
        store.groups = [Group(key: "CODEX", title: "Codex", rows: [
            WindowRow(window: windows[0], remaining: 9.5, reset: nil, text: "12/31 23:59"),
            WindowRow(window: windows[1], remaining: 100, reset: nil, text: nil)])]
        store.groups[0].stale = true
        _ = render("usage-stale", Panel(s: store), width: 356, height: 360, keys: settings + columns)
        store.groups[0].stale = nil
        let rows = [("CLAUDE", "example-model-with-a-long-name-for-narrow-columns", 0), ("CODEX", "", 3)].map {
            ModelHistory.Row(provider: $0.0, model: $0.1, stages: 1200, failed: $0.2, measured: $0.2 == 0 ? 0 : 900,
                             input: 12_345_678, cached: 1000, output: 4000, seconds: 754)
        }
        _ = render("history", ModelHistoryView(history: ModelHistory(days: 30, runs: 40, skipped: 1, truncated: false, models: rows))
            .frame(width: 624), width: 624, height: 220, keys: [])
        let panel = render("usage", Panel(s: store), width: 356, height: 360, keys: settings + columns)
        precondition(abs(panel["refresh"]!.midY - panel["settings"]!.midY) <= 1, "Menu toolbar alignment")
        for window in windows {
            let value = panel["value-"+window]!, reset = panel["time-"+window]!, bar = panel["gauge-"+window]!
            precondition(abs(value.maxX - panel["remaining"]!.maxX) <= 1 && abs(reset.maxX - panel["reset"]!.maxX) <= 1)
            precondition(bar.width >= 36 && abs(bar.midY - value.midY) <= 1 && abs(value.midY - reset.midY) <= 1)
        }
        #if !LOCAL_ONLY
        for (action, reason) in [("auth", Endpoint.authIssue), ("retry", "연결 안 됨 · SSH 연결 확인"),
                                 ("host-key", Endpoint.hostKeyIssue)] {
            store.errors = ["jobs": reason]
            _ = render(action, Panel(s: store), width: 356, height: 360,
                       keys: settings + columns + (action == "host-key" ? [] : [action]))
        }
        store.errors = [:]
        #endif
        let board = PreviewBoard()
        let run = model.current!.id
        let snap = WorkFrame(attempt:"one",cycle:1,pages:[.init(key:"slides-1",name:"First",body:"A")],proofs:[],writing:nil)
        precondition(board.feed.receive(snap,run:run))
        let next = WorkFrame(attempt:"one",cycle:2,pages:[.init(key:"slides-1",name:"Second",body:"B"),
            .init(key:"slides-2",name:"Research and evidence",body:"Source review\nExample of a long line in a narrow window with natural wrapping.")],proofs:[],writing:true)
        precondition(!board.feed.receive(next,run:run) && board.feed.previous == snap)
        board.workspace(run)
        board.workspace(run)
        precondition(board.tabs.count==1 && board.current.liveRun==run)
        let original = model.turns
        let jobs = model.jobs
        model.jobs = [Conversation(id:run,thread:run,folder:"",title:"Example",status:"running",
            label:"",profile:"deep",pinned:false,archived:false,finished:false,time:1)]
        model.turns = [Turn(events:[RunEvent(title:"구현",detail:"Codex",state:"running",time:"")],id:run,request:"",answer:"",attachments:[],files:[])]
        for w in [340,620] {
            let panel = WorkPanel(run:run,model:model,feed:board.feed,board:board).frame(width:CGFloat(w),height:450)
            _ = render("workspace-\(w)",panel,width:CGFloat(w),height:450,keys:[])
        }
        var slide = next
        slide.slide = Data([1,2,3])
        _ = board.feed.receive(slide,run:run)
        precondition(board.feed.latestImageIndex(in:next.pages) == 1)
        precondition(board.feed.latestImageIndex(in:snap.pages) == nil)
        for key in ["sections-1","sheets-1"] {
            let unit = WorkFrame.Page(key:key,name:"Example",body:"Text",fingerprint:"A")
            let frame = WorkFrame(attempt:"one",cycle:2,pages:[unit],proofs:[],writing:true,slide:Data([1]))
            _ = board.feed.receive(frame,run:run)
            precondition(board.feed.latestImageIndex(in:[unit])==0)
            var changed = unit
            changed.fingerprint = "B"
            precondition(board.feed.latestImageIndex(in:[changed])==nil)
        }
        var preview = next
        let canvas = NSImage(size:NSSize(width:320,height:180), flipped:false) { rect in
            NSColor.systemIndigo.setFill()
            rect.fill()
            return true
        }
        preview.slide = canvas.tiffRepresentation
        _ = board.feed.receive(preview,run:run)
        precondition(board.feed.image(for:preview.pages[1]) != nil)
        for w in [340,620] {
            let panel = WorkPanel(run:run,model:model,feed:board.feed,board:board).frame(width:CGFloat(w),height:450)
            _ = render("proof-\(w)",panel,width:CGFloat(w),height:450,keys:[])
        }
        // The last screens after the job ended, from the frame that a finished job sends.
        let ended = WorkFrame.final(Data("{\"replace\":\"\"}\n{\"workspace\":{\"attempt\":\"one\",\"cycle\":2,\"pages\":[],\"proofs\":[\"a\"],\"stale\":true}}\n".utf8))!
        _ = board.feed.receive(ended,run:run)
        let last = board.feed.lastScreens(run:run,attempt:"one")
        precondition(last?.proofs == ["a"] && last?.stale == true)
        precondition(board.feed.lastScreens(run:"other",attempt:"one") == nil)
        precondition(board.feed.lastScreens(run:run,attempt:"two") == nil, "A retry never shows old screens")
        precondition(WorkFrame.final(Data()) == nil)
        // The reason for a missing web screen.
        let page = WorkFrame.Page(key:"index.html",name:"index.html",body:"496 B")
        for reason in ["off","missing"] {
            _ = board.feed.receive(WorkFrame(attempt:"one",cycle:2,pages:[page],proofs:[],writing:nil,screens:reason),run:run)
            let panel = WorkPanel(run:run,model:model,feed:board.feed,board:board).frame(width:340,height:450)
            _ = render("screens-\(reason)",panel,width:340,height:450,keys:[])
        }
        let decoded = try! JSONDecoder().decode(WorkFrame.self,from:Data(#"{"attempt":"one","cycle":1,"pages":[],"proofs":["a"]}"#.utf8))
        precondition(decoded.stale == nil && decoded.screens == nil)
        let retired = WorkFrame(attempt:"one",cycle:2,pages:[],proofs:[],writing:nil)
        _ = board.feed.receive(retired,run:run)
        precondition(board.feed.latest == nil && board.feed.latestImageIndex(in:next.pages) == nil)
        let empty = WorkFrame(attempt:"two",cycle:1,pages:[],proofs:[],writing:nil)
        precondition(!board.feed.receive(empty,run:run) && board.feed.latest == nil && board.feed.previous == nil)
        model.jobs = jobs
        model.turns = original
        board.closeResults()
        precondition(!board.visible)
        for width in [360, 680] {
            let input = ComposeView(store: store, model: model, draft: model.draft).frame(width: CGFloat(width))
            let row = render("stopped-\(width)", input, width: CGFloat(width), height: 360, keys: ["stopped", "move"])
            precondition(abs(row["stopped"]!.midY - row["move"]!.midY) <= 1)
        }
    }
}

@MainActor func checkLayout() {
    let language = CommandLine.arguments[2]
    precondition(tr("취소") == (language == "en" ? "Cancel" : "취소"), "Missing localized bundle")
    #if LOCAL_ONLY
    let edition = "local"
    #else
    let edition = "remote"
    #endif
    let directory = ProcessInfo.processInfo.environment["LIDRELAY_UI_REPORT"].map {
        URL(fileURLWithPath: $0).appendingPathComponent(edition).appendingPathComponent(language)
    }
    if let directory { try! FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true) }
    let fixtureRoot = try! isolatedDraftRoot()
    let suite = "LidRelay.Fixture." + UUID().uuidString
    let defaults = UserDefaults(suiteName: suite)!
    defer {
        defaults.removePersistentDomain(forName: suite)
        try? FileManager.default.removeItem(at: fixtureRoot)
    }
    let store = Store(defaults: defaults, fetchMode: { _ in fatalError("Unexpected live request") })
    let studio = Studio()
    let task = Conversation(id: "sample", thread: "sample", folder: "", title: "Sample", status: "interrupted",
                            label: "", profile: "deep", pinned: false, archived: false, finished: false, time: 1)
    studio.jobs = [task]
    studio.open(task, refreshNow: false)
    studio.draft.text = "Sample"
    let files = (1...6).map { DraftShelf.root.appendingPathComponent("example-\($0).pdf") }
    for file in files { try! Data().write(to: file) }
    studio.draft.files = files
    for dark in [true, false] {
        NSApp.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        Fixture(directory: directory, dark: dark).check(store, studio)
        #if !LOCAL_ONLY
        let auth = Store.authenticationAlert("test-host", defaults: defaults)
        auth.layout()
        let content = auth.window.contentView!
        content.layoutSubtreeIfNeeded()
        let option = auth.suppressionButton!
        precondition(option.state == .on && !option.isHiddenOrHasHiddenAncestor)
        precondition(option.title == tr("이 Mac의 키체인에 저장"))
        let box = content.convert(option.alignmentRect(forFrame: option.frame), from: option.superview)
        precondition(!box.isEmpty && content.bounds.insetBy(dx: -1, dy: -1).contains(box))
        precondition(option.fittingSize.width <= option.frame.width + 2, "Clipped Keychain option")
        for button in auth.buttons {
            let rect = content.convert(button.alignmentRect(forFrame: button.frame), from: button.superview)
            precondition(box.intersection(rect).isEmpty, "SSH action overlaps Keychain option")
        }
        if let directory {
            let image = content.bitmapImageRepForCachingDisplay(in: content.bounds)!
            content.cacheDisplay(in: content.bounds, to: image)
            let file = directory.appendingPathComponent(dark ? "keychain-dark.png" : "keychain-light.png")
            try! image.representation(using: .png, properties: [:])!.write(to: file)
        }
        #endif
        for (draft, blocked) in [(false, false), (true, false), (true, true)] {
            let alert = Studio.trashAlert(title: task.title, hasDraft: draft, blocker: blocked ? "Conflict" : nil)
            alert.layout()
            let content = alert.window.contentView!
            content.layoutSubtreeIfNeeded()
            let buttons = alert.buttons
            precondition(buttons.count == (draft ? 3 : 2) && buttons[0].title == tr("취소"))
            precondition(buttons[0].keyEquivalent == "\r" && buttons.last!.hasDestructiveAction)
            precondition(buttons[1].isEnabled == !blocked)
            // AppKit frames include shadows and focus rings. Measure the layout
            // rectangles in a common space even when buttons have different parents.
            var placed = [(String, CGRect)]()
            for button in buttons {
                precondition(button.window === alert.window && !button.isHiddenOrHasHiddenAncestor)
                let frame = button.alignmentRect(forFrame: button.frame)
                let rect = content.convert(frame, from: button.superview)
                let description = "\(button.title) frame=\(button.frame) alignment=\(rect)"
                print(description)
                precondition(!rect.isEmpty && content.bounds.insetBy(dx: -1, dy: -1).contains(rect), description)
                precondition(!button.title.isEmpty && button.fittingSize.width <= button.frame.width + 2, description)
                for (title, other) in placed {
                    let overlap = rect.intersection(other)
                    precondition(overlap.isEmpty, "\(description) overlaps \(title) \(other) by \(overlap)")
                }
                placed.append((button.title, rect))
            }
        }
    }
    print("PASS layout", edition, language, "light and dark")
}
