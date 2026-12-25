// Draws Tanku's icon: a prompt beside a column of tabs, the one thing the app
// adds to Kaku. Run from the repository root:
//   swift scripts/make_icon.swift && iconutil -c icns -o assets/logo.icns /tmp/tanku.iconset
import AppKit

func draw(_ side: CGFloat, inset: Bool) -> Data {
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: Int(side), pixelsHigh: Int(side), bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    let transform = NSAffineTransform()
    transform.scale(by: side / 1024)
    // macOS icons leave a margin around an 824-point tile.
    if !inset {
        transform.scale(by: 1024.0 / 824)
        transform.translateX(by: -100, yBy: -100)
    }
    transform.concat()

    func rgb(_ hex: Int) -> NSColor {
        NSColor(
            deviceRed: CGFloat(hex >> 16 & 255) / 255, green: CGFloat(hex >> 8 & 255) / 255,
            blue: CGFloat(hex & 255) / 255, alpha: 1)
    }
    func bar(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ r: CGFloat, _ hex: Int) {
        rgb(hex).setFill()
        NSBezierPath(roundedRect: NSRect(x: x, y: y, width: w, height: h), xRadius: r, yRadius: r)
            .fill()
    }

    let tile = NSBezierPath(
        roundedRect: NSRect(x: 100, y: 100, width: 824, height: 824), xRadius: 186, yRadius: 186)
    NSGradient(starting: rgb(0x1F3B57), ending: rgb(0x0F1C2B))!.draw(in: tile, angle: -90)

    bar(188, 616, 196, 120, 34, 0xFFB454)
    bar(188, 452, 196, 120, 34, 0x3A5A7A)
    bar(188, 288, 196, 120, 34, 0x3A5A7A)

    let prompt = NSBezierPath()
    prompt.move(to: NSPoint(x: 486, y: 676))
    prompt.line(to: NSPoint(x: 642, y: 512))
    prompt.line(to: NSPoint(x: 486, y: 348))
    prompt.lineWidth = 78
    prompt.lineCapStyle = .round
    prompt.lineJoinStyle = .round
    rgb(0xFFB454).setStroke()
    prompt.stroke()
    bar(676, 309, 162, 78, 39, 0xF4F7FA)

    NSGraphicsContext.restoreGraphicsState()
    return rep.representation(using: .png, properties: [:])!
}

let iconset = "/tmp/tanku.iconset"
try? FileManager.default.createDirectory(atPath: iconset, withIntermediateDirectories: true)
for size in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let suffix = scale == 2 ? "@2x" : ""
        let url = URL(fileURLWithPath: "\(iconset)/icon_\(size)x\(size)\(suffix).png")
        try draw(CGFloat(size * scale), inset: true).write(to: url)
    }
}
try draw(400, inset: false).write(to: URL(fileURLWithPath: "assets/logo.png"))
