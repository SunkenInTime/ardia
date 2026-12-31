import AppKit
import CoreGraphics
import CoreMedia
import ScreenCaptureKit

guard CGPreflightScreenCaptureAccess() else {
  FileHandle.standardError.write(Data("Screen Recording access is required for feature-rec.\n".utf8))
  exit(1)
}
let args = CommandLine.arguments
if args.count == 2 && args[1] == "--preflight" { exit(0) }
let namedWindow = args.count == 4 && ["settings", "import"].contains(args[3]) ? args[3] : nil
let target = args.dropFirst(3).compactMap { Double($0) }
guard args.count == 3 || namedWindow != nil || (args.count == 7 && target.count == 4),
      let pid = Int32(args[1]) else { exit(2) }
_ = NSApplication.shared
NSApp.setActivationPolicy(.prohibited)
alarm(25)

final class Session: NSObject, SCStreamOutput {
  let encoder = Process()
  let queue = DispatchQueue(label: "frames")
  let pipe = Pipe()
  var start: CMTime?
  var previous: CVPixelBuffer?
  var count = 0

  init(width: Int, height: Int, path: String) throws {
    super.init()
    encoder.executableURL = URL(fileURLWithPath: "/usr/bin/env")
    encoder.arguments = [
      "ffmpeg", "-nostdin", "-v", "error", "-f", "rawvideo", "-pix_fmt", "bgr0",
      "-s", "\(width)x\(height)", "-framerate", "30", "-i", "pipe:0",
      "-c:v", "libx264rgb", "-preset", "ultrafast", "-qp", "0", "-an", path,
    ]
    encoder.standardInput = pipe
    try encoder.run()
  }

  func write(_ image: CVPixelBuffer) {
    guard CVPixelBufferLockBaseAddress(image, .readOnly) == kCVReturnSuccess else { exit(1) }
    defer { CVPixelBufferUnlockBaseAddress(image, .readOnly) }
    guard let base = CVPixelBufferGetBaseAddress(image) else { exit(1) }
    let row = 4 * CVPixelBufferGetWidth(image)
    let stride = CVPixelBufferGetBytesPerRow(image)
    let height = CVPixelBufferGetHeight(image)
    let rows = stride == row ? height : 1
    for line in 0..<(height / rows) {
      let pixels = Data(bytesNoCopy: base + line * stride, count: rows * row, deallocator: .none)
      do { try pipe.fileHandleForWriting.write(contentsOf: pixels) } catch { exit(1) }
    }
    count += 1
  }

  func fill(until time: CMTime) {
    guard let start, let previous else { return }
    let target = Int(((time - start).seconds * 30).rounded())
    while count < target { write(previous) }
  }

  func stream(_ stream: SCStream, didOutputSampleBuffer buffer: CMSampleBuffer, of type: SCStreamOutputType) {
    guard let image = buffer.imageBuffer,
          let info = CMSampleBufferGetSampleAttachmentsArray(buffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
          info.first?[.status] as? Int == SCFrameStatus.complete.rawValue else { return }
    let time = buffer.presentationTimeStamp
    if start == nil {
      start = time
      print("recording \(Int(Date().timeIntervalSince1970 * 1000))")
      fflush(stdout)
    }
    fill(until: time)
    previous = image
  }

  func finish() {
    fill(until: CMClockGetTime(CMClockGetHostTimeClock()))
    pipe.fileHandleForWriting.closeFile()
    encoder.waitUntilExit()
    exit(count > 0 ? encoder.terminationStatus : 1)
  }
}

let background = CGColor(red: 33 / 255, green: 36 / 255, blue: 49 / 255, alpha: 1)
var stopRequested = false
signal(SIGTERM, SIG_IGN)
let stop = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
stop.setEventHandler { stopRequested = true }
stop.resume()

Task { @MainActor in
  do {
    let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
    let screenTop = NSScreen.screens.first?.frame.maxY ?? 0
    let windows = content.windows.filter { window in
      guard window.owningApplication?.processID == pid else { return false }
      if namedWindow == "settings" { return window.title == "Settings" }
      if namedWindow == "import" { return window.title == "Import from Another Browser" }
      if target.isEmpty { return true }
      let frame = window.frame
      let values = [frame.minX, screenTop - frame.maxY, frame.width, frame.height]
      return zip(values, target).allSatisfy { abs(Double($0.0) - $0.1) <= 1 }
    }
    guard args.count == 3 || windows.count == 1,
          let largest = windows.max(by: { $0.frame.width * $0.frame.height < $1.frame.width * $1.frame.height }) else {
      print("expected one matching window for pid \(pid), found \(windows.count)")
      exit(1)
    }
    print("window \(largest.frame.width) \(largest.frame.height)")
    let filter = SCContentFilter(desktopIndependentWindow: largest)
    let config = SCStreamConfiguration()
    let scale = CGFloat(filter.pointPixelScale)
    config.width = Int(largest.frame.width * scale)
    config.height = Int(largest.frame.height * scale)
    config.pixelFormat = kCVPixelFormatType_32BGRA
    config.minimumFrameInterval = CMTime(value: 1, timescale: 30)
    config.showsCursor = false
    config.ignoreShadowsSingleWindow = true
    config.captureResolution = .best
    config.queueDepth = 8
    config.backgroundColor = background
    config.colorSpaceName = CGColorSpace.sRGB
    let session = try Session(width: config.width, height: config.height, path: args[2])
    let stream = SCStream(filter: filter, configuration: config, delegate: nil)
    try stream.addStreamOutput(session, type: .screen, sampleHandlerQueue: session.queue)
    try await stream.startCapture()
    let end = Date().addingTimeInterval(14)
    while Date() < end && !stopRequested {
      try await Task.sleep(nanoseconds: 30_000_000)
    }
    try await stream.stopCapture()
    session.queue.sync { session.finish() }
  } catch {
    print("error \(error)")
    exit(1)
  }
}
RunLoop.main.run()
