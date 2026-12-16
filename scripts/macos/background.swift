// Render the Finder backdrop at 2x with a logical size of 768 x 512 points.
import AppKit

let size = NSSize(width: 768, height: 512)
let canvas = NSRect(origin: .zero, size: size)
let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 1536, pixelsHigh: 1024,
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
bitmap.size = size
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)!
NSImage(contentsOfFile: "packaging/macos/background.jpg")!.draw(in: canvas)
let ink = NSColor(srgbRed: 0.25, green: 0.14, blue: 0.25, alpha: 1)
func label(_ text: String, y: CGFloat, font: NSFont) {
    let line = NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: ink])
    line.draw(at: NSPoint(x: (768 - line.size().width) / 2, y: 512 - y - line.size().height / 2))
}
label("Drag Mico to Applications", y: 51, font: NSFont(name: "Georgia-Bold", size: 31) ?? .boldSystemFont(ofSize: 31))
label("Then open Mico to install the virtual microphone.", y: 88, font: .systemFont(ofSize: 16))
ink.setStroke()
let wave = NSBezierPath()
wave.lineWidth = 5
wave.lineCapStyle = .round
wave.lineJoinStyle = .round
for (i, h) in [3, 7, 14, 6, 21, 32, 17, 8, 14, 5, 2].enumerated() {
    let x = 298 + i * 11
    wave.move(to: NSPoint(x: x, y: 338 - h))
    wave.line(to: NSPoint(x: x, y: 338 + h))
}
wave.move(to: NSPoint(x: 420, y: 338))
wave.line(to: NSPoint(x: 470, y: 338))
wave.move(to: NSPoint(x: 454, y: 354))
wave.line(to: NSPoint(x: 470, y: 338))
wave.line(to: NSPoint(x: 454, y: 322))
wave.stroke()
NSGraphicsContext.current = nil
try bitmap.tiffRepresentation!.write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
