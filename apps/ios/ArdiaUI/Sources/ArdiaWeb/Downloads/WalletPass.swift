import ArdiaShell
import Darwin
import Foundation
#if os(iOS)
import PassKit
#endif

nonisolated enum WalletPass {
  static let largestFile = 32 * 1024 * 1024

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

  static func isArchive(_ data: Data) -> Bool {
    guard let end = data.range(of: Data([0x50, 0x4B, 0x05, 0x06]), options: .backwards)?.lowerBound, data.endIndex - end >= 22 else { return false }
    func number(at offset: Int, bytes: Int) -> Int {
      data[(end + offset)..<(end + offset + bytes)].reversed().reduce(0) { $0 << 8 | Int($1) }
    }
    let directory = data.startIndex + number(at: 16, bytes: 4)
    return number(at: 10, bytes: 2) > 0
      && data.endIndex - end >= 22 + number(at: 20, bytes: 2)
      && directory + number(at: 12, bytes: 4) <= end
      && data[directory..<end].starts(with: [0x50, 0x4B, 0x01, 0x02])
  }

  #if os(iOS)
  enum Contents {
    case single(PKPass)
    case bundle(Data)

    @MainActor func controller() -> PKAddPassesViewController? {
      switch self {
      case .single(let pass): return PKAddPassesViewController(pass: pass)
      case .bundle(let data):
        if #available(iOS 27, *) { return PKAddPassesViewController(passesArchiveData: data) }
        return nil
      }
    }
  }

  @concurrent static func load(_ file: URL, kind: WalletPassKind) async -> sending Contents? {
    guard let data = read(file), !Task.isCancelled else { return nil }
    switch kind {
    case .single: return try? .single(PKPass(data: data))
    case .bundle: return isArchive(data) ? .bundle(data) : nil
    }
  }
  #endif
}
