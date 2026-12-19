// Draw the Shiftkiln mark directly at each icon size. No image toolchain needed.
import AppKit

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
        NSGradient(starting: NSColor(srgbRed: 0.19, green: 0.33, blue: 0.35, alpha: 1),
                   ending: NSColor(srgbRed: 0.065, green: 0.13, blue: 0.16, alpha: 1))!
            .draw(in: background, angle: -70)
        func layer(_ vertices: [(Int, Int)], _ color: NSColor) {
            let path = NSBezierPath()
            for (index, vertex) in vertices.enumerated() {
                let point = NSPoint(x: vertex.0, y: vertex.1)
                if index == 0 { path.move(to: point) } else { path.line(to: point) }
            }
            path.close()
            color.set()
            path.fill()
            path.lineJoinStyle = .round
            path.lineWidth = 13
            path.stroke()
        }
        layer([(230, 634), (512, 785), (794, 634), (512, 483)],
              NSColor(srgbRed: 1, green: 0.76, blue: 0.51, alpha: 1))
        for (y, color) in [
            (559, NSColor(srgbRed: 1, green: 0.65, blue: 0.4, alpha: 1)),
            (420, NSColor(srgbRed: 0.98, green: 0.52, blue: 0.29, alpha: 1))
        ] {
            layer([(230, y), (512, y-151), (794, y), (794, y-74),
                   (512, y-225), (230, y-74)], color)
        }
        NSGraphicsContext.restoreGraphicsState()
        let suffix = scale == 2 ? "@2x" : ""
        let filename = "icon_\(points)x\(points)\(suffix).png"
        let file = directory.appendingPathComponent(filename)
        try bitmap.representation(using: .png, properties: [:])!.write(to: file)
    }
}
