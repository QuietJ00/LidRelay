import AppKit
import CryptoKit
import AVFoundation
import SwiftUI

struct VideoPacket {
    let sps,pps,picture:Data
    init?(_ bytes:Data) {
        var i = 0
        func parameter() -> Data? {
            guard i+2 <= bytes.count else { return nil }
            let n = Int(bytes[i])*256+Int(bytes[i+1])
            i += 2
            guard n > 0, i+n <= bytes.count else { return nil }
            defer { i += n }
            return bytes.subdata(in:i..<i+n)
        }
        guard let a = parameter(), let b = parameter(), i+4 < bytes.count,
              a.first! & 31 == 7,b.first! & 31 == 8 else {return nil}
        sps = a
        pps = b
        var offset = i
        while offset < bytes.count {
            guard bytes.count-offset >= 4 else { return nil }
            let n = bytes[offset..<offset+4].reduce(0) { $0*256+Int($1) }
            guard n > 0,n <= bytes.count-offset-4 else { return nil }
            offset += n+4
        }
        picture = bytes.subdata(in:i..<bytes.count)
    }
    func format() -> CMFormatDescription? {
        sps.withUnsafeBytes { a in pps.withUnsafeBytes { b in
            let ptrs = [a.bindMemory(to:UInt8.self).baseAddress!,b.bindMemory(to:UInt8.self).baseAddress!]
            var f:CMFormatDescription?
            let status = CMVideoFormatDescriptionCreateFromH264ParameterSets(allocator:nil,parameterSetCount:2,parameterSetPointers:ptrs,
                parameterSetSizes:[a.count,b.count],nalUnitHeaderLength:4,formatDescriptionOut:&f)
            return status == noErr ? f : nil
        } }
    }
    func sample(_ f:CMFormatDescription,index:Int64) -> CMSampleBuffer? {
        var block:CMBlockBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(allocator:nil,memoryBlock:nil,blockLength:picture.count,blockAllocator:nil,
            customBlockSource:nil,offsetToData:0,dataLength:picture.count,flags:0,blockBufferOut:&block) == 0,
            let block else { return nil }
        guard picture.withUnsafeBytes({ CMBlockBufferReplaceDataBytes(with:$0.baseAddress!,blockBuffer:block,offsetIntoDestination:0,dataLength:$0.count) }) == 0 else {return nil}
        var sample:CMSampleBuffer?
        var timing = CMSampleTimingInfo(duration:.invalid,presentationTimeStamp:CMTime(value:index,timescale:45),decodeTimeStamp:.invalid)
        guard CMSampleBufferCreateReady(allocator:nil,dataBuffer:block,formatDescription:f,sampleCount:1,sampleTimingEntryCount:1,
              sampleTimingArray:&timing,sampleSizeEntryCount:1,sampleSizeArray:[picture.count],sampleBufferOut:&sample) == 0,
              let sample, let items = CMSampleBufferGetSampleAttachmentsArray(sample,createIfNecessary:true) else {return nil}
        let dict = unsafeBitCast(CFArrayGetValueAtIndex(items,0),to:CFMutableDictionary.self)
        CFDictionarySetValue(dict,Unmanaged.passUnretained(kCMSampleAttachmentKey_DisplayImmediately).toOpaque(),
            Unmanaged.passUnretained(kCFBooleanTrue).toOpaque())
        return sample
    }
}

final class DesktopPipe: @unchecked Sendable {
    let process = Process(), input = Pipe(), output = Pipe()
    private let sendQueue = DispatchQueue(label:"LidRelay.control")
    private let lock = NSLock()
    private var stopped = false
    init() {
        _ = fcntl(input.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
    }
    func startPreview() throws -> Bool {
        lock.lock()
        defer { lock.unlock() }
        if stopped { return false }
        try process.run()
        return true
    }
    func close() {
        lock.lock()
        stopped = true
        lock.unlock()
        if process.isRunning { process.terminate() }
        sendQueue.async { try? self.input.fileHandleForWriting.close() }
    }
    func send(_ s:String) {
        let data = Data((s+"\n").utf8)
        sendQueue.async { try? self.input.fileHandleForWriting.write(contentsOf:data) }
    }
    #if !LOCAL_ONLY
    func run(host:String,config:Data,onFrame:@escaping (Data)->Void,onState:@escaping (String)->Void) {
        defer { close() }
        do {
            guard let url = Bundle.main.url(forResource:"Control",withExtension:"zip"),
                  let script = Bundle.main.url(forResource:"bridge",withExtension:"py"),
                  Endpoint.validated(host) == host else { onState("install");return }
            let blob = try Data(contentsOf:url)
            let sha = SHA256.hash(data:blob).map { String(format:"%02x",$0) }.joined()
            let code = try Data(contentsOf:script).base64EncodedString()
            let body = try JSONSerialization.data(withJSONObject:["sha":sha,"size":blob.count,"selection":try JSONSerialization.jsonObject(with:config)]) + Data([10]) + blob
            process.executableURL = URL(fileURLWithPath:"/usr/bin/ssh")
            process.arguments = ["-oIPQoS=ef"] + Endpoint.connectionArguments(host) + ["/usr/bin/python3 -c 'import base64;exec(base64.b64decode(\"\(code)\"))'"]
            process.standardInput = input
            process.standardOutput = output
            process.standardError = FileHandle.nullDevice
            lock.lock()
            if stopped { lock.unlock(); return }
            do { try process.run() } catch { lock.unlock(); throw error }
            lock.unlock()
            try input.fileHandleForWriting.write(contentsOf:body)
            var pending = Data()
            while true {
                let part = output.fileHandleForReading.availableData
                if part.isEmpty { break }
                pending.append(part)
                while pending.count >= 4 {
                    let n = pending.prefix(4).reduce(0) { $0*256 + Int($1) }
                    guard (1...8_388_608).contains(n) else { onState("invalid"); return }
                    guard pending.count >= n+4 else { break }
                    let i = pending.startIndex
                    let payload = pending.subdata(in:i+5..<i+4+n)
                    if pending[i+4] == 0 { onState(String(decoding:payload,as:UTF8.self)) }
                    else if pending[i+4] == 1 { onFrame(payload) }
                    pending.removeFirst(n+4)
                }
            }
            onState("closed")
        } catch { onState("closed") }
    }
    #endif
    func watch(_ id: String, receive: (Data) -> Void) {
        defer { close() }
        guard id.range(of:#"\Adev-[0-9]{8}-[0-9]{6}-[a-f0-9]{6}\z"#,options:.regularExpression) != nil else { return }
        #if LOCAL_ONLY
        process.executableURL = URL(fileURLWithPath:"/usr/bin/python3")
        let root = FileManager.default.homeDirectoryForCurrentUser
        process.arguments = ["-I","-B",root.appendingPathComponent(".local/share/lidrelay-local/browser_live.py").path,id]
        #else
        guard let host = Endpoint.host, Endpoint.validated(host) == host else { return }
        process.executableURL = URL(fileURLWithPath:"/usr/bin/ssh")
        process.arguments = Endpoint.connectionArguments(host) +
            ["exec /usr/bin/python3 -I -B ~/.local/share/lidrelay/browser_live.py \(id)"]
        #endif
        process.standardInput = input
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        lock.lock()
        if stopped { lock.unlock(); return }
        do { try process.run() } catch { lock.unlock(); return }
        lock.unlock()
        var buffer = Data()
        while true {
            let data = output.fileHandleForReading.availableData
            if data.isEmpty { return }
            buffer.append(data)
            while buffer.count >= 4 {
                let n = buffer.prefix(4).reduce(0) { $0 * 256 + Int($1) }
                guard (1...4_001_024).contains(n) else { return }
                if buffer.count < 4+n { break }
                receive(Data(buffer.dropFirst(4).prefix(n)))
                buffer.removeFirst(4+n)
            }
        }
    }
}

final class RemoteCanvas: NSView {
    let display = AVSampleBufferDisplayLayer()
    var dimensions = CGSize.zero
    var send: ((String)->Void)?
    var enabled = false
    var visibleBox:CGRect {
        guard dimensions.width > 0 else { return .zero }
        return AVMakeRect(aspectRatio:dimensions,insideRect:bounds)
    }
    override var acceptsFirstResponder: Bool { true }
    override init(frame:NSRect) {
        super.init(frame:frame)
        wantsLayer = true
        layer?.backgroundColor = NSColor.black.cgColor
        display.videoGravity = .resizeAspect
        layer?.addSublayer(display)
    }
    required init?(coder:NSCoder) { nil }
    override func layout() { super.layout(); display.frame = bounds }
    func point(_ event:NSEvent,_ kind:String) {
        let b = visibleBox, p = convert(event.locationInWindow,from:nil)
        guard enabled, b.contains(p),b.width > 0,b.height > 0 else { return }
        send?("\(kind) \((p.x-b.minX)/b.width) \((b.maxY-p.y)/b.height)")
    }
    override func mouseDown(with event:NSEvent) {
        window?.makeFirstResponder(self)
        point(event,"click")
    }
    override func scrollWheel(with event:NSEvent) {
        if event.scrollingDeltaY != 0 && event.momentumPhase.isEmpty { point(event,event.scrollingDeltaY > 0 ? "up" : "down") }
    }
    override func keyDown(with event:NSEvent) {
        guard enabled,event.modifierFlags.intersection([.command,.control,.option]).isEmpty else { return }
        if [36,51,53,123,124,125,126].contains(event.keyCode) { send?("key \(event.keyCode)") }
        else if let chars = event.characters,!chars.isEmpty { send?("text " + Data(chars.utf8).base64EncodedString()) }
    }
}
private struct RemoteLayer: NSViewRepresentable {
    let canvas:RemoteCanvas
    func makeNSView(context:Context) -> RemoteCanvas { canvas }
    func updateNSView(_ view:RemoteCanvas,context:Context) {}
}

@MainActor final class BrowserFeed: ObservableObject {
    let canvas = RemoteCanvas()
    @Published var mode = ""
    @Published var step = ""
    private var pipe: DesktopPipe?
    private var token = ""
    private var format: CMFormatDescription?
    private var headers = Data()
    private var expiry: DispatchWorkItem?

    func start(_ id:String) {
        stop()
        let link = DesktopPipe()
        pipe = link
        canvas.send = { [weak self] command in
            let parts = command.split(separator:" ")
            if let kind = parts.first, kind == "up" || kind == "down" {
                self?.send(String(kind))
                return
            }
            guard parts.count == 3, parts[0] == "click", let x = Double(parts[1]), let y = Double(parts[2]) else { return }
            self?.send("click \(Int(x*1280)) \(Int(y*720))")
        }
        DispatchQueue.global(qos:.userInitiated).async { [weak self] in
            link.watch(id) { frame in
                DispatchQueue.main.async { [weak self] in
                    guard let self, self.pipe === link else { return }
                    self.render(frame)
                }
            }
            DispatchQueue.main.async { [weak self] in
                guard let self, self.pipe === link else { return }
                self.stop()
            }
        }
    }
    func stop() {
        pipe?.close()
        pipe = nil
        clear()
    }
    private func clear() {
        expiry?.cancel()
        token = ""
        mode = ""
        format = nil
        canvas.enabled = false
        canvas.display.sampleBufferRenderer.flush(removingDisplayedImage:true,completionHandler:nil)
    }
    func send(_ action:String) {
        if !token.isEmpty { pipe?.send(token+" "+action) }
    }
    private func render(_ bytes:Data) {
        guard let newline = bytes.firstIndex(of:10), newline < 128 else { clear(); return }
        let parts = String(decoding:bytes.prefix(newline),as:UTF8.self).split(separator:" ")
        guard parts.count == 5, let index = Int64(parts[1]),
              let packet = VideoPacket(Data(bytes.dropFirst(newline+1))) else { clear(); return }
        let h = packet.sps + packet.pps
        if h != headers || format == nil { format = packet.format(); headers = h }
        guard let format, let sample = packet.sample(format,index:index) else { clear(); return }
        let dims = CMVideoFormatDescriptionGetDimensions(format)
        guard dims.width == 1280, dims.height == 720 else { clear(); return }
        canvas.dimensions = CGSize(width:1280,height:720)
        let renderer = canvas.display.sampleBufferRenderer
        if renderer.status == .failed { renderer.flush() }
        renderer.enqueue(sample)
        token = "\(parts[0]) \(index)"
        if mode != parts[2] { mode = String(parts[2]) }
        let progress = parts[4] == "0" ? "" : "\(parts[3])/\(parts[4])"
        if progress != step { step = progress }
        canvas.enabled = mode == "manual"
        send("ack")
        expiry?.cancel()
        let timer = DispatchWorkItem { [weak self] in self?.clear() }
        expiry = timer
        DispatchQueue.main.asyncAfter(deadline:.now()+2,execute:timer)
    }
}

struct LiveBrowserPanel: View {
    let run:String
    @StateObject private var feed = BrowserFeed()
    var body: some View {
        VStack(spacing:8) {
            if !feed.mode.isEmpty {
                HStack(spacing:8) {
                    Image(systemName:"globe").foregroundStyle(.secondary)
                    Text(feed.mode == "paused" ? tr("제어 대기") : feed.step).monospacedDigit()
                    Spacer(minLength:0)
                    Button(tr(feed.mode == "auto" ? "직접 제어" : "AI 재개")) {
                        feed.send(feed.mode == "auto" ? "take" : "resume")
                    }
                    Button(role:.destructive) { feed.send("stop") } label: {
                        Image(systemName:"stop.fill")
                    }.accessibilityLabel(tr("웹 조작 중지")).help(tr("웹 조작 중지"))
                }.controlSize(.small)
                RemoteLayer(canvas:feed.canvas).aspectRatio(16/9,contentMode:.fit)
                    .clipShape(RoundedRectangle(cornerRadius:8))
                    .accessibilityLabel(tr("실시간 웹 화면"))
            }
        }.onAppear { feed.start(run) }.onDisappear { feed.stop() }
    }
}

#if !LOCAL_ONLY
@MainActor final class RemoteDesktop:NSObject, ObservableObject,NSWindowDelegate {
    static let shared = RemoteDesktop()
    let canvas = RemoteCanvas()
    private var window:NSWindow?
    private var pipe:DesktopPipe?
    private var question = QuickQuestion()
    private var format:CMFormatDescription?
    private var headers = Data()
    private var index:Int64 = 0
    private var nextFrame = 0.0
    private var retries = 0
    private var generation = 0
    private var activity:NSObjectProtocol?
    @Published var state = "starting"
    @Published var hasVideo = false
    @Published var interactive = false
    var message:String {
        switch state {
        case "consent":return tr("원격 Mac에서 화면 제어를 승인하세요.")
        case "denied":return tr("원격 Mac에서 승인하지 않았습니다.")
        case "starting":return tr("원격 Mac 연결 중")
        case "locked":return tr("원격 Mac 잠김 · 잠금 해제 대기 중")
        case "console":return tr("원격 Mac에 로그인된 데스크톱이 없습니다.")
        case "screen":return tr("원격 Mac에서 LidRelay Control의 화면 기록을 허용한 뒤 다시 연결하세요.")
        case "access":return tr("원격 Mac에서 LidRelay Control의 손쉬운 사용을 허용하세요.")
        case "display":return tr("원격 Mac 화면 변경 중")
        case "install":return tr("원격 제어 앱을 확인할 수 없습니다.")
        case "busy":return tr("다른 제어 세션이 열려 있습니다.")
        case "ready":return hasVideo ? "" : tr("원격 Mac 연결 중")
        default:return tr("원격 Mac 연결을 확인하고 다시 시도하세요.")
        }
    }
    func show(_ q:QuickQuestion) {
        if let window { window.makeKeyAndOrderFront(nil);return }
        question = q
        let w = NSWindow(contentRect:NSRect(x:0,y:0,width:1000,height:650),styleMask:[.titled,.closable,.resizable,.miniaturizable],backing:.buffered,defer:false)
        w.isReleasedWhenClosed = false
        w.title = tr("원격 Mac") + " · " + tr("컴퓨터 사용")
        w.contentView = NSHostingView(rootView:RemoteScreen(viewer:self))
        w.setContentSize(NSSize(width:min(1080,(NSScreen.main?.visibleFrame.width ?? 1000)*0.85),height:min(700,(NSScreen.main?.visibleFrame.height ?? 700)*0.82)))
        w.delegate = self
        w.center()
        w.makeKeyAndOrderFront(nil)
        window = w
        reconnect()
    }
    func windowWillClose(_ notification:Notification) { disconnect();window = nil }
    func disconnect() {
        generation += 1
        interactive = false
        canvas.enabled = false
        canvas.send = nil
        pipe?.close()
        pipe = nil
        canvas.display.sampleBufferRenderer.flush(removingDisplayedImage:true,completionHandler:nil)
        format = nil
        headers = Data()
        index = 0
        nextFrame = 0
        hasVideo = false
        if let activity {ProcessInfo.processInfo.endActivity(activity);self.activity = nil}
    }
    func reconnect(automatic:Bool = false) {
        if !automatic { retries = 0 }
        disconnect()
        state = "starting"
        guard let host = Endpoint.host, let config = try? JSONEncoder().encode(question) else { state = "closed";return }
        let link = DesktopPipe()
        pipe = link
        activity = ProcessInfo.processInfo.beginActivity(options:[.userInitiated,.latencyCritical],reason:"Remote display")
        canvas.send = { [weak link] in link?.send($0) }
        DispatchQueue.global(qos:.userInteractive).async {
            link.run(host:host,config:config,onFrame:{ data in
                DispatchQueue.main.async {
                    guard self.pipe === link else { return }
                    // Smooth short bursts without growing the queue on a slow link.
                    let now = ProcessInfo.processInfo.systemUptime
                    let due = min(now + 0.066,max(now,self.nextFrame))
                    self.nextFrame = due + 1.0/45
                    DispatchQueue.main.asyncAfter(deadline:.now() + (due-now)) {
                        guard self.pipe === link, !["locked","display","console"].contains(self.state) else { return }
                        self.render(data)
                    }
                    link.send("ack")
                }
            },onState:{ value in
                DispatchQueue.main.async {
                    guard self.pipe === link else { return }
                    if value == "closed" || value == "ended" {
                        let locked = self.state == "locked"
                        let retry = locked || value == "ended" || self.state == "display" || (self.hasVideo && self.state != "console")
                        if ["ready","starting","access"].contains(self.state) { self.state = "closed" }
                        self.disconnect()
                        if retry && (locked || self.retries < 3) {
                            self.retries = locked ? 0 : self.retries + 1
                            if !locked { self.state = "starting" }
                            let token = self.generation
                            DispatchQueue.main.asyncAfter(deadline:.now() + 1.5) {
                                guard self.window != nil, self.generation == token else {return}
                                self.reconnect(automatic:true)
                            }
                        }
                    } else {
                        if value == "locked" || value == "display" || value == "console" {
                            self.hasVideo = false
                            self.canvas.display.sampleBufferRenderer.flush(removingDisplayedImage:true,completionHandler:nil)
                        }
                        self.state = value
                        if value != "ready" { self.interactive = false;self.canvas.enabled = false }
                    }
                }
            })
        }
    }
    func toggle() {
        if state == "access" { pipe?.send("access");return }
        guard state == "ready" && hasVideo else { return }
        interactive.toggle()
        canvas.enabled = interactive
        if interactive {window?.makeFirstResponder(canvas)}
    }
    private func render(_ bytes:Data) {
        guard let packet = VideoPacket(bytes) else {return}
        let h = packet.sps + packet.pps
        if h != headers || format == nil {
            format = packet.format()
            headers = h
        }
        guard let format, let sample = packet.sample(format,index:index) else {return}
        let dims = CMVideoFormatDescriptionGetDimensions(format)
        canvas.dimensions = CGSize(width:Int(dims.width),height:Int(dims.height))
        index += 1
        if canvas.display.sampleBufferRenderer.status == .failed { canvas.display.sampleBufferRenderer.flush() }
        canvas.display.sampleBufferRenderer.enqueue(sample)
        if index == 90 { retries = 0 }
        if !hasVideo { hasVideo = true }
    }
}
private struct RemoteScreen:View {
    @ObservedObject var viewer:RemoteDesktop
    var body:some View {
        VStack(spacing:0) {
            HStack(spacing:12) {
                if viewer.state == "starting" { ProgressView().controlSize(.small) }
                else { Circle().fill(viewer.hasVideo ? Look.done : .orange).frame(width:8,height:8) }
                Text(viewer.message.isEmpty ? tr(viewer.interactive ? "제어 중" : "보기 전용") : viewer.message)
                    .font(.callout).fixedSize(horizontal:false,vertical:true)
                Spacer(minLength:4)
                if viewer.hasVideo {
                    Button(viewer.state == "access" ? "권한 다시 확인" : viewer.interactive ? "제어 중지" : "제어 시작") { viewer.toggle() }
                        .fixedSize()
                }
                Button { viewer.reconnect() } label: {Image(systemName:"arrow.clockwise")}
                    .help("다시 연결").accessibilityLabel("다시 연결").disabled(viewer.state == "starting")
            }.padding(12)
            Divider()
            RemoteLayer(canvas:viewer.canvas)
        }.frame(minWidth:620,minHeight:380)
    }
}
#endif
