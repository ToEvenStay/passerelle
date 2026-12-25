// Dessine l'icône de Passerelle : creer-app.sh l'appelle avec le dossier .iconset à remplir.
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
    // La barre des menus, qui sort du cadre à gauche : ses icônes sont pâles, le bouton est vif.
    color(1, 1, 1, 0.24).setFill()
    box(20, 636, 814, 150, 75).fill()
    color(1, 1, 1, 0.55).setFill()
    box(170, 676, 70, 70, 22).fill()
    box(290, 676, 70, 70, 22).fill()
    box(410, 676, 70, 70, 22).fill()
    color(1, 0.96, 0.88).setFill()
    box(560, 604, 214, 214, 62).fill()
    let arrow = NSBezierPath()
    arrow.lineWidth = 40 * s
    arrow.lineCapStyle = .round
    arrow.lineJoinStyle = .round
    arrow.move(to: NSPoint(x: 690 * s, y: 767 * s))
    arrow.line(to: NSPoint(x: 638 * s, y: 711 * s))
    arrow.line(to: NSPoint(x: 690 * s, y: 655 * s))
    color(0.95, 0.42, 0.25).setStroke()
    arrow.stroke()
    // Les curseurs du son, déroulés dessous.
    for (y, end) in [(456.0, 610.0), (316.0, 420.0)] as [(CGFloat, CGFloat)] {
        color(1, 1, 1, 0.26).setFill()
        box(250, y, 524, 36, 18).fill()
        color(1, 0.96, 0.88).setFill()
        box(250, y, end - 250, 36, 18).fill()
        box(end - 44, y - 26, 88, 88, 44).fill()
    }
    return rep.representation(using: .png, properties: [:])!
}

for size in [16, 32, 128, 256, 512] {
    try draw(size).write(to: URL(fileURLWithPath: "\(out)/icon_\(size)x\(size).png"))
    try draw(size * 2).write(to: URL(fileURLWithPath: "\(out)/icon_\(size)x\(size)@2x.png"))
}
