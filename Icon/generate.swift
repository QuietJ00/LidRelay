import AppKit

// Two offset, interlocking relay paths. All coordinates are in a 1024 pt canvas.
let output = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
for points in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let pixels = points * scale
        let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels,
            bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
            colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        bitmap.size = NSSize(width: 1024, height: 1024)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
        let tile = NSBezierPath(roundedRect: NSRect(x: 96, y: 96, width: 832, height: 832),
                                xRadius: 188, yRadius: 188)
        NSGraphicsContext.saveGraphicsState()
        let shadow = NSShadow()
        shadow.shadowColor = NSColor.black.withAlphaComponent(0.22)
        shadow.shadowBlurRadius = 24
        shadow.shadowOffset = NSSize(width: 0, height: -14)
        shadow.set()
        NSColor.white.setFill()
        tile.fill()
        NSGraphicsContext.restoreGraphicsState()
        NSGradient(starting: .white, ending: NSColor(white: 0.94, alpha: 1))?.draw(in: tile, angle: -90)
        for upper in [false, true] {
            let path = NSBezierPath()
            path.move(to: NSPoint(x: 280, y: 622))
            path.line(to: NSPoint(x: 280, y: 410))
            path.curve(to: NSPoint(x: 376, y: 314), controlPoint1: NSPoint(x: 280, y: 357),
                       controlPoint2: NSPoint(x: 323, y: 314))
            path.line(to: NSPoint(x: 526, y: 314))
            path.curve(to: NSPoint(x: 604, y: 349), controlPoint1: NSPoint(x: 560, y: 314),
                       controlPoint2: NSPoint(x: 585, y: 328))
            path.line(to: NSPoint(x: 621, y: 368))
            if upper { path.transform(using: AffineTransform(m11: -1, m12: 0, m21: 0, m22: -1, tX: 1024, tY: 1024)) }
            path.lineWidth = 102
            path.lineCapStyle = .round
            (upper ? NSColor(srgbRed: 0.17, green: 0.36, blue: 0.94, alpha: 1) :
                NSColor(srgbRed: 0.07, green: 0.10, blue: 0.17, alpha: 1)).setStroke()
            path.stroke()
        }
        let bridge = NSBezierPath()
        bridge.move(to: NSPoint(x: 443, y: 445))
        bridge.line(to: NSPoint(x: 581, y: 579))
        bridge.lineWidth = 88
        bridge.lineCapStyle = .round
        NSColor(srgbRed: 0.17, green: 0.36, blue: 0.94, alpha: 1).setStroke()
        bridge.stroke()
        NSGraphicsContext.restoreGraphicsState()
        let file = "icon_\(points)x\(points)" + (scale == 2 ? "@2x" : "") + ".png"
        try bitmap.representation(using: .png, properties: [:])!.write(to: output.appendingPathComponent(file))
    }
}
