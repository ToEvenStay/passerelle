// Dessine l'icône de Timonerie : creer-app.sh l'appelle avec le dossier .iconset à remplir.
import AppKit

let out = CommandLine.arguments[1]
try FileManager.default.createDirectory(atPath: out, withIntermediateDirectories: true)

func draw(_ px: Int) -> Data {
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    let s = CGFloat(px) / 1024
    func box(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ r: CGFloat) -> NSBezierPath {
        NSBezierPath(roundedRect: NSRect(x: x * s, y: y * s, width: w * s, height: h * s), xRadius: r * s, yRadius: r * s)
    }
    func color(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1) -> NSColor {
        NSColor(srgbRed: r, green: g, blue: b, alpha: a)
    }
    let tile = box(100, 100, 824, 824, 185)
    NSGradient(starting: color(0.16, 0.13, 0.42), ending: color(0.42, 0.36, 0.86))!.draw(in: tile, angle: 90)
    tile.addClip()
    // La barre à roue : huit poignées, une jante, un moyeu vif.
    let at = NSPoint(x: 512 * s, y: 512 * s)
    func ring(_ r: CGFloat) -> NSBezierPath {
        NSBezierPath(ovalIn: NSRect(x: at.x - r * s, y: at.y - r * s, width: 2 * r * s, height: 2 * r * s))
    }
    let cream = color(1, 0.96, 0.88)
    cream.setStroke()
    for step in 0..<8 {
        let a = CGFloat(step) * .pi / 4
        let spoke = NSBezierPath()
        spoke.lineCapStyle = .round
        spoke.lineWidth = 46 * s
        spoke.move(to: at)
        spoke.line(to: NSPoint(x: at.x + 300 * s * cos(a), y: at.y + 300 * s * sin(a)))
        spoke.stroke()
    }
    let rim = ring(196)
    rim.lineWidth = 58 * s
    rim.stroke()
    cream.setFill()
    ring(84).fill()
    color(0.95, 0.42, 0.25).setFill()
    ring(48).fill()
    return rep.representation(using: .png, properties: [:])!
}

for size in [16, 32, 128, 256, 512] {
    try draw(size).write(to: URL(fileURLWithPath: "\(out)/icon_\(size)x\(size).png"))
    try draw(size * 2).write(to: URL(fileURLWithPath: "\(out)/icon_\(size)x\(size)@2x.png"))
}
