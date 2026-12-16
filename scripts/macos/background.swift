// Render the Finder backdrop at 2x with a logical size of 768 x 556 points.
import AppKit

let size = NSSize(width: 768, height: 556)
let canvas = NSRect(x: 0, y: 0, width: 768, height: 512)
let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 1536, pixelsHigh: 1112,
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
bitmap.size = size
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)!
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current!.cgContext.translateBy(x: 0, y: 44)
// Match theme::CANVAS in crates/mico-gui/src/theme.rs.
NSColor(srgbRed: 26 / 255, green: 27 / 255, blue: 30 / 255, alpha: 1).setFill()
canvas.fill()
NSImage(contentsOfFile: "packaging/macos/background.png")!.draw(in: canvas)
// Finder draws the icons and their names over these two panels.
let purple = NSColor(srgbRed: 198 / 255, green: 166 / 255, blue: 245 / 255, alpha: 1)
let surface = NSColor(srgbRed: 0.87, green: 0.84, blue: 0.92, alpha: 1)
purple.setStroke()
for x in [192, 576] {
    let rect = NSRect(x: x - 93, y: 512 - 260, width: 186, height: 178)
    let panel = NSBezierPath(roundedRect: rect, xRadius: 30, yRadius: 30)
    surface.setFill()
    panel.fill()
}
// Finder also draws the README.txt filename in black on custom backgrounds.
surface.setFill()
NSBezierPath(roundedRect: NSRect(x: 320, y: 92, width: 128, height: 32),
             xRadius: 16, yRadius: 16).fill()
let arrow = NSBezierPath()
arrow.lineWidth = 7
arrow.lineCapStyle = .round
arrow.lineJoinStyle = .round
arrow.move(to: NSPoint(x: 340, y: 341))
arrow.line(to: NSPoint(x: 428, y: 341))
arrow.move(to: NSPoint(x: 405, y: 364))
arrow.line(to: NSPoint(x: 428, y: 341))
arrow.line(to: NSPoint(x: 405, y: 318))
arrow.stroke()
NSGraphicsContext.restoreGraphicsState()
NSColor(srgbRed: 0.12, green: 0.09, blue: 0.15, alpha: 1).setFill()
NSRect(x: 0, y: 0, width: 768, height: 44).fill()
let instruction = NSAttributedString(string: "Drag Mico to Applications", attributes: [
    .font: NSFont.systemFont(ofSize: 14, weight: .semibold), .foregroundColor: NSColor.white
])
let notice = NSAttributedString(string: "Preview build · See README.txt for setup", attributes: [
    .font: NSFont.systemFont(ofSize: 14, weight: .medium), .foregroundColor: purple
])
instruction.draw(at: NSPoint(x: 24, y: 13))
notice.draw(at: NSPoint(x: 744 - notice.size().width, y: 13))
NSGraphicsContext.current = nil
try bitmap.tiffRepresentation!.write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
