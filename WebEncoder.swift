import AppKit
import VideoToolbox

// Only a private pipe to the task process. No WindowServer calls or display capture.
final class Channel {
    let ready = DispatchSemaphore(value: 0)
    func send(_ kind: UInt8, _ data: Data) {
        var length = UInt32(data.count).bigEndian
        FileHandle.standardOutput.write(withUnsafeBytes(of:&length) { Data($0) } + data)
        ready.signal()
    }
}

@main enum WebEncoder {
    static func read(_ n: Int) -> Data? {
        var buffer = Data()
        while buffer.count < n {
            let part = FileHandle.standardInput.readData(ofLength:n-buffer.count)
            if part.isEmpty { return nil }
            buffer.append(part)
        }
        return buffer
    }

    static func pixel(_ data: Data) -> CVPixelBuffer? {
        guard let source = CGImageSourceCreateWithData(data as CFData,nil),
              let image = CGImageSourceCreateImageAtIndex(source,0,nil),
              image.width == 1280, image.height == 720 else { return nil }
        var result: CVPixelBuffer?
        guard CVPixelBufferCreate(nil,1280,720,kCVPixelFormatType_32BGRA,nil,&result) == 0,
              let result, CVPixelBufferLockBaseAddress(result,[]) == 0 else { return nil }
        defer { CVPixelBufferUnlockBaseAddress(result,[]) }
        guard let ctx = CGContext(data:CVPixelBufferGetBaseAddress(result),width:1280,height:720,
            bitsPerComponent:8,bytesPerRow:CVPixelBufferGetBytesPerRow(result),
            space:CGColorSpaceCreateDeviceRGB(),bitmapInfo:CGImageAlphaInfo.noneSkipFirst.rawValue |
            CGBitmapInfo.byteOrder32Little.rawValue) else { return nil }
        ctx.draw(image,in:CGRect(x:0,y:0,width:1280,height:720))
        return result
    }

    static func main() {
        let channel = Channel()
        guard let encoder = Encoder(channel,width:1280,height:720) else { exit(1) }
        while let header = read(4) {
            let n = header.reduce(0) { $0 * 256 + Int($1) }
            guard (1...4_000_000).contains(n), let data = read(n),
                  autoreleasepool(invoking:{ pixel(data).map(encoder.push) ?? false }),
                  channel.ready.wait(timeout:.now()+2) == .success else { exit(1) }
            encoder.ack()
        }
    }
}
