import Darwin
import Foundation
#if os(iOS)
import PassKit
#endif

nonisolated enum WalletPass {
  static let largestFile = 32 * 1024 * 1024

  static func matches(name: String, mimeType: String?) -> Bool {
    mimeType?.lowercased() == "application/vnd.apple.pkpass" || (name as NSString).pathExtension.lowercased() == "pkpass"
  }

  static func read(_ file: URL) -> Data? {
    let descriptor = file.withUnsafeFileSystemRepresentation { path in
      path.map { open($0, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC) } ?? -1
    }
    guard descriptor >= 0 else { return nil }
    let handle = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
    var info = stat()
    guard fstat(descriptor, &info) == 0, info.st_mode & S_IFMT == S_IFREG,
      info.st_size > 0, info.st_size <= largestFile,
      let data = try? handle.read(upToCount: Int(info.st_size) + 1), data.count == info.st_size
    else { return nil }
    return data
  }

  #if os(iOS)
  @concurrent static func load(_ file: URL) async -> sending PKPass? {
    guard let data = read(file), !Task.isCancelled else { return nil }
    return try? PKPass(data: data)
  }
  #endif
}
