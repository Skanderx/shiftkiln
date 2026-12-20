// Keep the app and toolbar on the same original, locally bundled artwork.
import AppKit

let artwork = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
    .deletingLastPathComponent().appendingPathComponent("assets/mark.svg")
let mark = try NSImage(data: Data(contentsOf: artwork))
guard let mark, mark.isValid else { fatalError("Could not load Shiftkiln artwork") }
let directory = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
for points in [16, 32, 128, 256, 512] {
    for scale in 1...2 {
        let pixels = points * scale
        let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil,
            pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8,
            samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
            colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
        let transform = NSAffineTransform()
        transform.scale(by: CGFloat(pixels) / 1024)
        transform.concat()
        let background = NSBezierPath(
            roundedRect: NSRect(x: 98, y: 98, width: 828, height: 828),
            xRadius: 193, yRadius: 193)
        NSGradient(starting: NSColor(srgbRed: 0.294, green: 0.361, blue: 0.388, alpha: 1),
                   ending: NSColor(srgbRed: 0.149, green: 0.204, blue: 0.227, alpha: 1))!
            .draw(in: background, angle: -70)
        NSGraphicsContext.current?.imageInterpolation = .high
        let margin: CGFloat = pixels <= 32 ? 118 : 155
        let side = 1024 - 2 * margin
        mark.draw(in: NSRect(x: margin, y: margin - 5, width: side, height: side))
        NSGraphicsContext.restoreGraphicsState()
        let suffix = scale == 2 ? "@2x" : ""
        let filename = "icon_\(points)x\(points)\(suffix).png"
        let file = directory.appendingPathComponent(filename)
        try bitmap.representation(using: .png, properties: [:])!.write(to: file)
    }
}
