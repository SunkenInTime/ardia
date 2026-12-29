import AppKit

let args = CommandLine.arguments
guard args.count >= 7 else {
  print("usage: backdrop <x> <y> <w> <h> <below-window-number> <seconds> [image]")
  exit(2)
}
let x = Double(args[1])!, yTop = Double(args[2])!, w = Double(args[3])!, h = Double(args[4])!
let target = Int(args[5])!
let seconds = Double(args[6])!
let imagePath = args.count > 7 ? args[7] : nil

final class Pattern: NSView {
  var image: NSImage?
  override func draw(_ dirtyRect: NSRect) {
    if let image {
      image.draw(in: bounds)
      return
    }
    let colors: [NSColor] = [
      NSColor(srgbRed: 0.95, green: 0.25, blue: 0.2, alpha: 1),
      NSColor(srgbRed: 1.0, green: 0.75, blue: 0.1, alpha: 1),
      NSColor(srgbRed: 0.2, green: 0.75, blue: 0.35, alpha: 1),
      NSColor(srgbRed: 0.15, green: 0.5, blue: 0.95, alpha: 1),
      NSColor(srgbRed: 0.6, green: 0.3, blue: 0.85, alpha: 1),
      NSColor.white,
      NSColor.black,
    ]
    let band = 60.0
    var i = 0
    var top = 0.0
    while top < bounds.height {
      var left = 0.0
      var j = i
      while left < bounds.width {
        colors[j % colors.count].setFill()
        NSRect(x: left, y: top, width: band, height: band).fill()
        left += band
        j += 1
      }
      top += band
      i += 3
    }
    let attrs: [NSAttributedString.Key: Any] = [.font: NSFont.boldSystemFont(ofSize: 28), .foregroundColor: NSColor.black]
    var ty = 20.0
    while ty < bounds.height {
      ("CONFIG MATRIX " as NSString).draw(at: NSPoint(x: 10, y: ty), withAttributes: attrs)
      ty += 90
    }
  }
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let screen = NSScreen.screens[0].frame
let frame = NSRect(x: x, y: screen.height - yTop - h, width: w, height: h)
let window = NSWindow(contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: false)
window.isOpaque = true
window.hasShadow = false
window.ignoresMouseEvents = true
window.collectionBehavior = [.canJoinAllSpaces, .stationary]
let view = Pattern(frame: NSRect(origin: .zero, size: frame.size))
if let imagePath { view.image = NSImage(contentsOfFile: imagePath) }
window.contentView = view
window.order(.below, relativeTo: target)
print("backdrop window", window.windowNumber)
fflush(stdout)
DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { exit(0) }
app.run()
