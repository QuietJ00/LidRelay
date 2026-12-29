import AppKit
import ScreenCaptureKit
import VideoToolbox
import Darwin

// AVCC access units, length framed on an SSH-only stream. No audio, listener or recording.
final class Channel {
    let file: FileHandle
    let lock = NSLock()
    init?(_ path:String) {
        guard path.hasPrefix("/tmp/lr-"), path.utf8.count < 103, path.hasSuffix("/link"),
              !path.contains("..") else { return nil }
        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let fd = socket(AF_UNIX,SOCK_STREAM,0)
        guard fd >= 0 else { return nil }
        withUnsafeMutableBytes(of:&addr.sun_path) { $0.copyBytes(from:path.utf8) }
        let result = withUnsafePointer(to:&addr) { p in
            p.withMemoryRebound(to:sockaddr.self,capacity:1) {
                connect(fd,$0,socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard result == 0 else { close(fd); return nil }
        var uid:uid_t = 0, gid:gid_t = 0
        guard getpeereid(fd,&uid,&gid) == 0, uid == getuid() else { close(fd);return nil }
        file = FileHandle(fileDescriptor:fd,closeOnDealloc:true)
    }
    func send(_ kind:UInt8,_ data:Data) {
        var n = UInt32(data.count+1).bigEndian
        var frame = withUnsafeBytes(of:&n) { Data($0) }
        frame.append(kind)
        frame.append(data)
        lock.lock()
        defer { lock.unlock() }
        do { try file.write(contentsOf:frame) } catch { exit(0) }
    }
    func status(_ msg:String) { send(0,Data(msg.utf8)) }
}

// Check inside the TCC-bearing process, independently of the SSH transport.
func activeConsole() -> Bool {
    guard let session = CGSessionCopyCurrentDictionary() as? [String:Any],
          session["kCGSSessionOnConsoleKey"] as? Bool == true,
          session["kCGSessionLoginDoneKey"] as? Bool == true,
          session["kCGSSessionUserIDKey"] as? UInt32 == getuid(),
          (session["CGSSessionScreenIsLocked"] as? Bool) != true else { return false }
    return true
}

final class Capture: NSObject, SCStreamOutput, SCStreamDelegate {
    let channel:Channel
    var stream:SCStream?
    var encoder:Encoder?
    let queue = DispatchQueue(label:"LidRelay.display",qos:.userInteractive)
    var display:CGDirectDisplayID = 0
    var bounds = CGRect.zero
    var latest:CVPixelBuffer?
    init(_ ch:Channel) { channel = ch }
    func stream(_ stream:SCStream,didStopWithError error:Error) { channel.status("ended") }
    func stream(_ stream:SCStream,didOutputSampleBuffer sample:CMSampleBuffer,of type:SCStreamOutputType) {
        guard sample.isValid,let pixel = sample.imageBuffer else { return }
        latest = pixel
        sendLatest()
    }
    func sendLatest() {
        guard activeConsole() else { exit(0) }
        if let latest, encoder?.push(latest) == true { self.latest = nil }
    }
    @MainActor func start() async {
        guard CGPreflightScreenCaptureAccess() else {
            channel.status("screen")
            _ = CGRequestScreenCaptureAccess()
            return
        }
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(false,onScreenWindowsOnly:true)
            guard let d = content.displays.first(where:{$0.displayID == CGMainDisplayID()}) else { channel.status("display");return }
            display = d.displayID
            bounds = CGDisplayBounds(display)
            let config = SCStreamConfiguration()
            config.width = min(1920,d.width)/2*2
            config.height = (d.height*config.width/d.width)/2*2
            config.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
            config.minimumFrameInterval = CMTime(value:1,timescale:45)
            config.queueDepth = 3
            config.showsCursor = true
            config.capturesAudio = false
            guard let codec = Encoder(channel,width:config.width,height:config.height) else { channel.status("codec");return }
            encoder = codec
            let s = SCStream(filter:SCContentFilter(display:d,excludingWindows:[]),configuration:config,delegate:self)
            stream = s
            try s.addStreamOutput(self,type:.screen,sampleHandlerQueue:queue)
            try await s.startCapture()
            channel.status(AXIsProcessTrusted() ? "ready" : "access")
        } catch { channel.status("screen") }
    }
    func listen() {
        DispatchQueue.global(qos:.userInitiated).async { [self] in
            var pending = Data()
            while true {
                let next = channel.file.availableData
                if next.isEmpty { exit(0) }
                pending.append(next)
                while let end = pending.firstIndex(of:10) {
                    let line = String(decoding:pending[..<end],as:UTF8.self)
                    pending.removeSubrange(...end)
                    if line == "ack" {
                        queue.async { [self] in encoder?.ack(); sendLatest() }
                    } else if line == "quit" { exit(0) }
                    else { DispatchQueue.main.async { [self] in control(line) } }
                }
                if pending.count > 16384 { exit(1) }
            }
        }
    }
    @MainActor func control(_ line:String) {
        guard activeConsole() else { exit(0) }
        guard stream != nil,display == CGMainDisplayID(),bounds == CGDisplayBounds(display) else { return }
        if line == "access" { channel.status(AXIsProcessTrusted() ? "ready" : "access");return }
        guard AXIsProcessTrusted(), !IsSecureEventInputEnabledForRelay() else { return }
        let fields = line.split(separator:" ")
        if fields.count == 2, fields[0] == "key", let code = UInt16(fields[1]),
           [36,51,53,123,124,125,126].contains(code) {
            for down in [true,false] {
                CGEvent(keyboardEventSource:nil,virtualKey:code,keyDown:down)?.post(tap:.cghidEventTap)
            }
            return
        }
        if fields.count == 2, fields[0] == "text", let data = Data(base64Encoded:String(fields[1])),
           let value = String(data:data,encoding:.utf8), (1...20).contains(value.utf16.count),
           value.rangeOfCharacter(from:.controlCharacters) == nil {
            let chars = Array(value.utf16)
            for down in [true,false] {
                let event = CGEvent(keyboardEventSource:nil,virtualKey:0,keyDown:down)
                event?.keyboardSetUnicodeString(stringLength:chars.count,unicodeString:chars)
                event?.post(tap:.cghidEventTap)
            }
            return
        }
        guard fields.count == 3,let x = Double(fields[1]),let y = Double(fields[2]),
              (0...1).contains(x),(0...1).contains(y) else { return }
        let pt = CGPoint(x:bounds.minX+x*bounds.width,y:bounds.minY+y*bounds.height)
        switch fields[0] {
        case "click":
            for type in [CGEventType.leftMouseDown,.leftMouseUp] {
                CGEvent(mouseEventSource:nil,mouseType:type,mouseCursorPosition:pt,mouseButton:.left)?.post(tap:.cghidEventTap)
            }
        case "up","down":
            let event = CGEvent(scrollWheelEvent2Source:nil,units:.pixel,wheelCount:1,wheel1:fields[0] == "up" ? 100 : -100,wheel2:0,wheel3:0)
            event?.location = pt
            event?.post(tap:.cghidEventTap)
        default:break
        }
    }
}

import Carbon.HIToolbox
func IsSecureEventInputEnabledForRelay() -> Bool { IsSecureEventInputEnabled() }

extension Capture {
    // Deterministic moving bars exercise the same codec and transport with no desktop data.
    func benchmark() {
        guard let enc = Encoder(channel,width:1920,height:1080) else { channel.status("codec");return }
        encoder = enc
        let timer = DispatchSource.makeTimerSource(flags:.strict,queue:queue)
        var frame = 0
        timer.schedule(deadline:.now(),repeating:.milliseconds(23))
        timer.setEventHandler { [self] in
            if frame >= 135 { timer.cancel();return }
            var buffer:CVPixelBuffer?
            guard CVPixelBufferCreate(nil,1920,1080,kCVPixelFormatType_32BGRA,[kCVPixelBufferIOSurfacePropertiesKey:[:] as NSDictionary] as CFDictionary,&buffer) == 0, let buffer else {return}
            CVPixelBufferLockBaseAddress(buffer,[])
            if let base = CVPixelBufferGetBaseAddress(buffer) {
                let step = CVPixelBufferGetBytesPerRow(buffer)
                for i in 0..<1080 {
                    memset(base.advanced(by:i*step),Int32(i%180+25),1920*4)
                    memset(base.advanced(by:i*step+(frame*13)%1800*4),255,80*4)
                }
            }
            CVPixelBufferUnlockBaseAddress(buffer,[])
            if enc.push(buffer) { frame += 1 }
            if frame == 135 { channel.status("sent") }
        }
        timer.resume()
    }
}
