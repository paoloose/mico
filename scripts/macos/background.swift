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
// Leave the icons on the Studio canvas and back only the Finder labels.
let purple = NSColor(srgbRed: 198 / 255, green: 166 / 255, blue: 245 / 255, alpha: 1)
NSColor(srgbRed: 147 / 255, green: 140 / 255, blue: 162 / 255, alpha: 1).setFill()
for (x, y, width) in [(192, 215, 48), (576, 215, 98), (384, 403, 100)] {
    NSRect(x: x - width / 2, y: 512 - y - 11, width: width, height: 22).fill()
}
NSColor(srgbRed: 59 / 255, green: 46 / 255, blue: 73 / 255, alpha: 1).setFill()
let arrow = NSBezierPath()
arrow.move(to: NSPoint(x: 298, y: 336))
for (x, y) in [(410, 336), (410, 300), (474, 358), (410, 416), (410, 380), (298, 380)] {
    arrow.line(to: NSPoint(x: x, y: y))
}
arrow.close()
arrow.fill()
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
