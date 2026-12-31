import Network
import AppKit
import SwiftUI
import UserNotifications

final class AppDelegate: NSObject, NSApplicationDelegate {
    let store = Store()
    let popover = NSPopover()
    var item: NSStatusItem!
    private let activeMark = RelayMarkView(frame:.zero)
    private var markLayout: [NSLayoutConstraint] = []
    var timers: [Timer] = []
    var wake: NSObjectProtocol?
    var changes: NSObjectProtocol?
    lazy var menu: NSMenu = {
        let m = NSMenu()
        let r = NSMenuItem(title: tr("사용량 새로고침"), action: #selector(refreshUsage), keyEquivalent: "r")
        r.target = self
        let q = NSMenuItem(title: tr("종료"), action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        q.target = NSApp
        let w = NSMenuItem(title: tr("프로젝트 열기"), action: #selector(openProjects), keyEquivalent: "")
        w.target = self
        m.addItem(w)
        let desktop = NSMenuItem(title:tr("컴퓨터 사용"),action:#selector(openDesktop),keyEquivalent:"")
        desktop.target = self
        m.addItem(desktop)
        m.addItem(r)
        m.addItem(.separator())
        m.addItem(q)
        return m
    }()
    func applicationDidFinishLaunching(_ n: Notification) {
        AppAppearance.apply(UserDefaults.standard.string(forKey:AppAppearance.key) ?? "system")
        AppUpdater.shared.start()
        NSApp.mainMenu = standardMenu()
        item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        if let b = item.button {
            b.target = self
            b.action = #selector(click(_:))
            b.sendAction(on: [.leftMouseUp, .rightMouseUp])
        }
        let host = NSHostingController(rootView: Panel(s: store).tint(Look.control))
        host.sizingOptions = .preferredContentSize
        popover.behavior = .transient
        popover.contentViewController = host
        UNUserNotificationCenter.current().delegate = JobAlerts.shared
        NotificationCenter.default.addObserver(forName: .init("LidRelay.openAlert"), object: nil, queue: .main) {
            [weak self] note in
            Task { @MainActor in if let self { Composer.shared.show(self.store, run: note.object as? String) } }
        }
        JobAlerts.shared.update(store)
        store.update = { [weak self] in
            if let self {
                self.render()
                JobAlerts.shared.update(self.store)
                Task { @MainActor in
                    let studio = Composer.shared.studio
                    if !studio.sending && studio.drafts.values.contains(where: { $0.pending != nil }) {
                        await studio.refresh(quiet: true)
                    }
                }
            }
        }
        render()
        changes = NotificationCenter.default.addObserver(
            forName: RelaySession.changed, object: nil, queue: .main
        ) { [weak self] _ in self?.store.refreshAfterChange() }
        store.all()
        timers = [every(60, "jobs"), every(300, "usage")]
        let cliCheck = Timer.scheduledTimer(withTimeInterval: 21600, repeats: true) { _ in
            Task { _ = try? await libraryCall(["action":"toolchain","check":"periodic"]) }
        }
        cliCheck.tolerance = 300
        timers.append(cliCheck)
        cliCheck.fire()
        wake = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didWakeNotification, object: nil, queue: .main
        ) { [weak self] _ in
            self?.reconnect()
        }
        // Coming back online should not wait for the next minute.
        network.pathUpdateHandler = { [weak self] path in
            guard let self else { return }
            let online = path.status == .satisfied
            if online && !self.online { self.reconnect() }
            self.online = online
        }
        network.start(queue: .main)
        if CommandLine.arguments.count == 3, ["--preview-apk","--run-apk"].contains(CommandLine.arguments[1]) {
            let url = URL(fileURLWithPath:CommandLine.arguments[2])
            Composer.shared.show(store)
            DispatchQueue.main.asyncAfter(deadline:.now()+0.6) {
                NotificationCenter.default.post(name:.init("LidRelay.openAPK"),object:url)
            }
        }
        if CommandLine.arguments.contains("--computer-use") { openDesktop() }
    }
    private let network = NWPathMonitor()
    private var online = true
    private func reconnect() {
        RelaySession.shared.reset()
        // A request that was already waiting on the old connection must not swallow this one.
        store.refreshAfterChange()
        store.refresh("usage")
    }
    @MainActor func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        Composer.shared.show(store)
        return true
    }
    func applicationWillTerminate(_ n: Notification) {
        Composer.shared.studio.flushDrafts()
        AppUpdater.shared.installOnExit()
        if let changes { NotificationCenter.default.removeObserver(changes) }
        RelaySession.shared.reset()
        timers.forEach { $0.invalidate() }
        network.cancel()
        if let w = wake { NSWorkspace.shared.notificationCenter.removeObserver(w) }
    }
    func every(_ s: TimeInterval, _ m: String) -> Timer {
        let t = Timer(timeInterval: s, repeats: true) { [weak self] _ in self?.store.refresh(m) }
        t.tolerance = s / 10
        RunLoop.main.add(t, forMode: .common)
        return t
    }

    // MARK: 메뉴 막대 렌더링
    typealias Part = (w: CGFloat, draw: (CGFloat) -> Void)
    let barH: CGFloat = 16
    let font = NSFont.systemFont(ofSize: 12, weight: .medium)

    // Preserve the app mark's open corners and diagonal at menu bar scale.
    private static let compactMark: NSImage = {
        let image = NSImage(size: NSSize(width: 16, height: 16), flipped: false) { _ in
            NSColor.black.setStroke()
            let link = NSBezierPath()
            link.lineCapStyle = .round
            link.lineWidth = 2.5
            link.move(to: NSPoint(x: 2, y: 10.75))
            link.line(to: NSPoint(x: 2, y: 5.5))
            link.curve(to: NSPoint(x: 4.5, y: 3), controlPoint1: NSPoint(x: 2, y: 4.1),
                       controlPoint2: NSPoint(x: 3.1, y: 3))
            link.line(to: NSPoint(x: 8.25, y: 3))
            link.curve(to: NSPoint(x: 10.75, y: 4.25), controlPoint1: NSPoint(x: 9.5, y: 3),
                       controlPoint2: NSPoint(x: 10, y: 3.4))
            link.stroke()
            link.transform(using: AffineTransform(m11: -1, m12: 0, m21: 0, m22: -1, tX: 16, tY: 16))
            link.stroke()
            let bridge = NSBezierPath()
            bridge.lineWidth = 2.25
            bridge.lineCapStyle = .round
            bridge.move(to: NSPoint(x: 6.25, y: 6.25))
            bridge.line(to: NSPoint(x: 9.75, y: 9.75))
            bridge.stroke()
            return true
        }
        image.isTemplate = true
        image.accessibilityDescription = Endpoint.name
        return image
    }()

    func tinted(_ img: NSImage, _ size: NSSize) -> NSImage {
        NSImage(size: size, flipped: false) { r in
            img.draw(in: r)
            NSColor.black.set()
            r.fill(using: .sourceIn)
            return true
        }
    }
    func icon(_ img: NSImage?, _ box: CGFloat) -> Part? {
        guard let img = img, img.size.width > 0, img.size.height > 0 else { return nil }
        let k = min(box / img.size.width, box / img.size.height)
        let size = NSSize(width: img.size.width * k, height: img.size.height * k)
        let t = tinted(img, size)
        return (
            size.width,
            { [barH] x in
                t.draw(in: NSRect(x: x, y: (barH - size.height) / 2, width: size.width, height: size.height))
            }
        )
    }
    func text(_ s: String) -> Part {
        let a = NSAttributedString(string: s, attributes: [.font: font, .foregroundColor: NSColor.black])
        let sz = a.size()
        return (ceil(sz.width), { [barH] x in a.draw(at: NSPoint(x: x, y: (barH - sz.height) / 2)) })
    }
    func dot() -> Part {
        (
            5,
            { [barH] x in
                NSColor.black.setFill()
                NSBezierPath(ovalIn: NSRect(x: x, y: (barH - 5) / 2, width: 5, height: 5)).fill()
            }
        )
    }
    func join(_ parts: [Part], _ gap: CGFloat) -> Part {
        let w = parts.reduce(0) { $0 + $1.w } + gap * CGFloat(max(parts.count - 1, 0))
        return (
            w,
            { x in
                var cx = x
                for p in parts {
                    p.draw(cx)
                    cx += p.w + gap
                }
            }
        )
    }
    func symbol(_ name: String, _ desc: String) -> NSImage? {
        NSImage(systemSymbolName: name, accessibilityDescription: desc)?.withSymbolConfiguration(
            .init(pointSize: 13, weight: .medium))
    }
    // Store.bar와 같은 선택: 5시간 우선, 없으면 주간
    func entries() -> [(name: String, row: WindowRow?)] {
        Store.providerKeys
            .filter { store.enabled.contains($0) }.map { key in
                return (key, store.primaryUsage(key))
            }
    }
    /// The status item owns no menu bar, but its windows still need the usual shortcuts.
    func standardMenu() -> NSMenu {
        let menus = NSMenu()
        func section(_ title: String, _ rows: [(String, String, String)]) -> NSMenu {
            let menu = NSMenu(title: title)
            for (name, command, key) in rows {
                if name.isEmpty { menu.addItem(.separator()) }
                else { menu.addItem(withTitle: tr(name), action: Selector(command), keyEquivalent: key) }
            }
            menus.addItem(withTitle: title, action: nil, keyEquivalent: "").submenu = menu
            return menu
        }
        let app = section(Endpoint.name, [("설정…", "openPreferences", ","), ("", "", ""), ("종료", "terminate:", "q")])
        app.items[0].target = self
        let edit = section(tr("편집"), [
            ("실행 취소", "undo:", "z"), ("다시 실행", "redo:", "z"), ("", "", ""),
            ("잘라내기", "cut:", "x"), ("복사", "copy:", "c"), ("붙여넣기", "paste:", "v"), ("전체 선택", "selectAll:", "a"),
        ])
        edit.items[1].keyEquivalentModifierMask = [.command, .shift]
        NSApp.windowsMenu = section(tr("윈도우"), [("최소화", "performMiniaturize:", "m"), ("닫기", "performClose:", "w")])
        return menus
    }
    @MainActor @objc private func openPreferences() { AppPreferences.shared.show() }
    func render() {
        guard Thread.isMainThread else {
            DispatchQueue.main.async { self.render() }
            return
        }
        guard let b = item?.button else { return }
        let count = store.count
        let running=count>0 && store.problem == nil && store.jobs.contains{ConversationState.active($0.status, finished:false)}
        let simple=store.compact || store.groups.isEmpty
        var parts: [Part] = []
        var tip: String
        if store.problem != nil {
            tip = "\(Endpoint.name) · " + tr("오프라인") + " · " + tr(store.problem ?? "")
            if let p = icon(symbol("wifi.slash", "오프라인"), 14) { parts.append(p) }
        } else if store.compact || store.groups.isEmpty {
            tip =
                store.enabled.isEmpty
                ? "\(Endpoint.name) · " + tr("작업 모니터링") : (store.groups.isEmpty ? "\(Endpoint.name) · " + tr("불러오는 중") : Endpoint.name)
            if count > 0 { tip += " · " + String(format: tr("작업 %d개"), count) }
            var p:[Part] = running ? [(16,{ _ in })] : [icon(Self.compactMark, 16)].compactMap { $0 }
            if count > 0 { p.append(text("\(count)")) }
            parts.append(join(p, 3))
        } else {
            var lines = [Endpoint.name]
            for e in entries() {
                let value = e.row.map { "\(Int($0.remaining.rounded()))%" } ?? "–"
                let installed = UserDefaults.standard.object(forKey: "installedIcons") as? Bool ?? true
                let mark = ProviderMark.image(e.name, installed: installed)
                var pair = [icon(mark, 14)].compactMap { $0 }
                pair.append(text(value))
                parts.append(join(pair, 4))
                lines.append(e.name + " " + (e.row.map { $0.window + " " + pct($0.remaining) } ?? tr("알 수 없음")))
            }
            if count > 0 { lines.append(String(format: tr("작업 %d개"), count)) }
            tip = lines.joined(separator: " · ")
        }
        var all = parts
        if store.problem == nil && !(store.compact || store.groups.isEmpty) && count > 0 {
            all = [join(parts, 11), running ? (14,{ _ in }) : dot()]
        }
        let body = join(all, count > 0 && all.count == 2 ? 6 : 11)
        let size = NSSize(width: max(ceil(body.w), 1), height: barH)
        let image = NSImage(size: size, flipped: false) { _ in
            body.draw(0)
            return true
        }
        image.isTemplate = true
        image.accessibilityDescription = tip
        b.title = ""
        b.image = image
        b.imagePosition = .imageOnly
        if running {
            let width:CGFloat=simple ? 16:14
            if activeMark.superview !== b {
                b.addSubview(activeMark)
                activeMark.translatesAutoresizingMaskIntoConstraints=false
                markLayout=[activeMark.centerXAnchor.constraint(equalTo:b.centerXAnchor),
                            activeMark.widthAnchor.constraint(equalToConstant:width),
                            activeMark.heightAnchor.constraint(equalToConstant:width),
                            activeMark.centerYAnchor.constraint(equalTo:b.centerYAnchor)]
                NSLayoutConstraint.activate(markLayout)
            }
            markLayout[0].constant=(simple ? -1:1)*(size.width-width)/2
            markLayout[1].constant=width;markLayout[2].constant=width
            activeMark.working=true
        } else if activeMark.superview != nil {
            activeMark.working=false
            NSLayoutConstraint.deactivate(markLayout);markLayout=[]
            activeMark.removeFromSuperview()
        }
        b.toolTip = tip
        b.setAccessibilityLabel(tip)
    }
    func stale() {
        for (m, limit) in [("jobs", 60.0), ("usage", 300.0)] {
            if let t = store.last[m], Date().timeIntervalSince(t) < limit { continue }
            store.refresh(m)
        }
    }
    @MainActor @objc func openDesktop() {
        let draft = Composer.shared.studio.draft
        ComputerUse.show(QuickQuestion(profile:draft.profile,solo:draft.solo))
    }
    @MainActor @objc func openProjects() { Composer.shared.show(store) }
    @objc func refreshUsage() { store.refresh("usage") }
    @objc func click(_ sender: NSStatusBarButton) {
        let e = NSApp.currentEvent
        if e?.type == .rightMouseUp || e?.modifierFlags.contains(.control) == true {
            if popover.isShown { popover.performClose(nil) }
            item.menu = menu
            sender.performClick(nil)
            item.menu = nil
            return
        }
        if popover.isShown {
            popover.performClose(sender)
            return
        }
        NSApp.activate(ignoringOtherApps: true)
        popover.show(relativeTo: sender.bounds, of: sender, preferredEdge: .minY)
        popover.contentViewController?.view.window?.makeKey()
        stale()
    }
}

#if ENVIRONMENT_CONTRACT
if CommandLine.arguments.dropFirst().first == "--check-layout" {
    let testApp = NSApplication.shared
    testApp.setActivationPolicy(.accessory)
    MainActor.assumeIsolated { checkLayout() }
    exit(0)
}
if CommandLine.arguments.dropFirst().first == "--check-artifact" {
    let testApp = NSApplication.shared
    testApp.setActivationPolicy(.accessory)
    Task { @MainActor in
        do { try await checkOfflineArtifact(); exit(0) }
        catch { print(error); exit(1) }
    }
    testApp.run()
}
if CommandLine.arguments.dropFirst().first == "--check-environment" {
    try checkEnvironmentContract()
    try checkAttachmentContract()
    try MainActor.assumeIsolated { try checkRecordContract() }
    MainActor.assumeIsolated { checkSeenResults() }
    Task { @MainActor in
        do { try await checkDashboard(); try await checkTrashContract(); exit(0) }
        catch { print(error); exit(1) }
    }
    dispatchMain()
}
#endif
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
#if !LOCAL_ONLY
if Endpoint.savedHost == nil {
    MainActor.assumeIsolated { Endpoint.configure(initial: true) }
    guard Endpoint.savedHost != nil else { exit(0) }
}
#endif
let delegate = AppDelegate()
app.delegate = delegate
app.run()
