import AppKit
import SwiftUI
import CryptoKit

extension DesktopPipe {
    func android(_ url: URL, receive: (Data) -> Void) {
        defer { close() }
        do {
            let attrs = try url.resourceValues(forKeys:[.fileSizeKey,.isRegularFileKey,.isSymbolicLinkKey])
            guard attrs.isRegularFile == true, attrs.isSymbolicLink != true,
                  (1...33554432).contains(attrs.fileSize ?? 0),
                  let script = Bundle.main.url(forResource:"android_preview",withExtension:"py")
            else { receive(Data("Sinvalid".utf8)); return }
            let apk = try Data(contentsOf:url)
            guard apk.count == attrs.fileSize, apk.starts(with:[80,75,3,4]) else {
                receive(Data("Sinvalid".utf8)); return
            }
            #if LOCAL_ONLY
            process.executableURL = URL(fileURLWithPath:"/usr/bin/python3")
            process.arguments = ["-I","-B",script.path]
            #else
            guard let host = Endpoint.host, Endpoint.validated(host) == host else { return }
            let code = try Data(contentsOf:script).base64EncodedString()
            process.executableURL = URL(fileURLWithPath:"/usr/bin/ssh")
            process.arguments = Endpoint.connectionArguments(host) +
                ["exec /usr/bin/python3 -I -B -c 'import base64;exec(base64.b64decode(\"\(code)\"))'"]
            #endif
            process.standardInput = input
            process.standardOutput = output
            process.standardError = FileHandle.nullDevice
            guard try startPreview() else { return }
            let sha = SHA256.hash(data:apk).map{String(format:"%02x",$0)}.joined()
            try input.fileHandleForWriting.write(contentsOf:Data("\(apk.count) \(sha)\n".utf8))
            try input.fileHandleForWriting.write(contentsOf:apk)
            let stream = output.fileHandleForReading
            while true {
                let header = stream.readData(ofLength:4)
                guard header.count == 4 else { return }
                let length = header.reduce(0){$0*256+Int($1)}
                guard (2...5000000).contains(length) else { return }
                let packet = stream.readData(ofLength:length)
                guard packet.count == length else { return }
                receive(packet)
            }
        } catch { return }
    }
}

@MainActor final class AndroidSession: ObservableObject {
    @Published var screen: NSImage?
    @Published var state = ""
    private var pipe: DesktopPipe?
    var running: Bool { pipe != nil }
    var message: String {
        switch state {
        case "upload": return "APK 전송 중"
        case "boot": return "가상 기기 시작 중"
        case "install": return "앱 설치 중"
        case "sdk": return "실행 Mac에 Android Emulator, 플랫폼 도구와 ARM64 시스템 이미지가 필요합니다."
        case "invalid": return "32MB 이하의 APK 파일을 선택하세요."
        case "installFail": return "앱을 설치할 수 없습니다. APK 서명과 지원 버전을 확인하세요."
        case "bootFail": return "가상 기기를 시작할 수 없습니다. 실행 Mac의 남은 용량과 메모리를 확인하세요."
        case "networkFail": return "가상 기기의 네트워크를 차단할 수 없어 앱을 실행하지 않았습니다."
        case "launchFail": return "실행할 수 있는 앱 화면이 없습니다."
        case "": return ""
        default: return "가상 기기 연결이 종료됐습니다."
        }
    }
    func start(_ url: URL) {
        guard pipe == nil else { return }
        let link = DesktopPipe()
        pipe = link
        state = "upload"
        DispatchQueue.global(qos:.userInitiated).async { [weak self] in
            link.android(url) { data in
                DispatchQueue.main.async { [weak self] in
                    guard let self, self.pipe === link else { return }
                    if data.first == 70 {
                        if let image = NSImage(data:Data(data.dropFirst())) {
                            self.screen = image
                        }
                        link.send("ack")
                    } else {
                        self.state = String(decoding:data.dropFirst(),as:UTF8.self)
                    }
                }
            }
            DispatchQueue.main.async { [weak self] in
                guard let self, self.pipe === link else { return }
                self.pipe = nil
                self.screen = nil
                if ["boot","install","upload"].contains(self.state) { self.state = "lost" }
            }
        }
    }
    func input(_ value:String) { if screen != nil { pipe?.send(value) } }
    func stop() {
        pipe?.close()
        pipe = nil
        state = ""
        screen = nil
    }
    deinit { pipe?.close() }
}

private final class PhoneSurface: NSImageView {
    override var intrinsicContentSize: NSSize {
        NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric)
    }
    var send: (String) -> Void = { _ in }
    private var down: (CGPoint,TimeInterval)?
    private var lastScroll = 0.0
    override var acceptsFirstResponder: Bool { true }
    private func point(_ e:NSEvent) -> CGPoint? {
        let p = convert(e.locationInWindow, from:nil)
        guard bounds.contains(p),bounds.width > 0,bounds.height > 0 else {return nil}
        return CGPoint(x:p.x/bounds.width,y:isFlipped ? p.y/bounds.height : 1-p.y/bounds.height)
    }
    override func mouseDown(with event:NSEvent) {
        window?.makeFirstResponder(self)
        down = point(event).map { ($0,event.timestamp) }
    }
    override func mouseUp(with event:NSEvent) {
        defer { down=nil }
        guard let (a,t)=down,let b=point(event) else {return}
        let ms = Int(max(30,min(1800,(event.timestamp-t)*1000)))
        if hypot(a.x-b.x,a.y-b.y)<0.012 && ms<450 {
            send("tap \(a.x) \(a.y)")
        } else {send("swipe \(a.x) \(a.y) \(b.x) \(b.y) \(ms)")}
    }
    override func scrollWheel(with event:NSEvent) {
        guard event.timestamp-lastScroll>0.23,event.momentumPhase.isEmpty,event.scrollingDeltaY != 0 else{return}
        lastScroll = event.timestamp
        send(event.scrollingDeltaY>0 ? "swipe 0.5 0.32 0.5 0.68 180":"swipe 0.5 0.68 0.5 0.32 180")
    }
    override func keyDown(with event:NSEvent) {
        guard event.modifierFlags.intersection([.command,.control,.option]).isEmpty else {return}
        if [36,51,53,123,124,125,126].contains(event.keyCode){send("key \(event.keyCode)")}
        else if let text=event.characters,!text.isEmpty {send("text "+Data(text.utf8).base64EncodedString())}
    }
}

private struct AndroidScreen: NSViewRepresentable {
    let image:NSImage
    let send:(String)->Void
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: PhoneSurface, context: Context) -> CGSize? {
        proposal.replacingUnspecifiedDimensions()
    }
    func makeNSView(context: Context) -> PhoneSurface {
        let v=PhoneSurface()
        v.imageScaling = .scaleAxesIndependently
        v.setAccessibilityLabel("Android")
        return v
    }
    func updateNSView(_ view:PhoneSurface,context:Context){view.image=image;view.send=send}
}

struct AndroidPreview: View {
    let url: URL
    @ObservedObject var session: AndroidSession
    private func key(_ icon:String,_ label:LocalizedStringKey,_ cmd:String)->some View {
        Button {session.input(cmd)} label:{Image(systemName:icon).frame(width:34,height:30)}
            .named(label)
    }
    var body: some View {
        VStack(spacing:0) {
            HStack(spacing:8) {
                Image(systemName:"smartphone")
                Text("Android").fontWeight(.medium)
                Text(tr(Endpoint.hostLabel)).foregroundStyle(.secondary)
                Spacer()
                if session.running {
                    Button {session.stop()} label:{Image(systemName:"stop.fill").frame(width:28,height:28)}.named("가상 기기 종료")
                }
            }.padding(.horizontal,12).frame(height:40)
            Divider()
            if let image=session.screen {
                GeometryReader { g in
                    let w=min(g.size.width,g.size.height/2)
                    AndroidScreen(image:image,send:session.input)
                        .frame(width:w,height:w*2).clipShape(RoundedRectangle(cornerRadius:12))
                        .position(x:g.size.width/2,y:g.size.height/2)
                }.padding(10)
                HStack(spacing:14) {
                    key("chevron.left","뒤로","back")
                    key("circle","홈","home")
                    key("square","최근 앱","recent")
                    Divider().frame(height:16)
                    key("arrow.up.forward.app","앱 열기","app")
                }.frame(height:42)
            } else {
                Spacer()
                VStack(spacing:14) {
                    if session.running {ProgressView().controlSize(.small)}
                    else {Image(systemName:"smartphone").font(.system(size:32)).foregroundStyle(.secondary)}
                    Text(verbatim:url.lastPathComponent).lineLimit(2).truncationMode(.middle)
                    if !session.message.isEmpty {Text(tr(session.message)).foregroundStyle(.secondary)}
                    if !session.running {
                        Button("에뮬레이터에서 실행"){session.start(url)}.buttonStyle(.borderedProminent)
                        Text("종료하면 가상 기기의 데이터가 삭제됩니다.").font(.caption).foregroundStyle(.secondary)
                    }
                }.multilineTextAlignment(.center).padding(20)
                Spacer()
            }
        }
    }
}
