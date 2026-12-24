import Foundation

public nonisolated final class ScratchDefaults: UserDefaults, @unchecked Sendable {
  private let lock = NSLock()
  private var values: [String: AnyObject] = [:]
  private var registered: [String: AnyObject] = [:]
  private var domains: [String: [String: Any]] = [:]

  public init() {
    super.init(suiteName: "ardia.tests.scratch")!
  }

  private func write(_ value: Any?, _ key: String) {
    let object = value.map { $0 as AnyObject }
    if let object { precondition(PropertyListSerialization.propertyList(object, isValidFor: .binary), "\(key) needs a property list value") }
    lock.withLock { values[key] = object }
  }

  private func scalar<T>(_ key: String, _ number: (NSNumber) -> T, _ text: (NSString) -> T) -> T? {
    switch object(forKey: key) {
    case let value as NSNumber: number(value)
    case let value as NSString: text(value)
    default: nil
    }
  }

  public override func object(forKey key: String) -> Any? { lock.withLock { values[key] ?? registered[key] } }
  public override func string(forKey key: String) -> String? { scalar(key, { $0.stringValue }, { $0 as String }) }
  public override func array(forKey key: String) -> [Any]? { object(forKey: key) as? [Any] }
  public override func dictionary(forKey key: String) -> [String: Any]? { object(forKey: key) as? [String: Any] }
  public override func data(forKey key: String) -> Data? { object(forKey: key) as? Data }
  public override func stringArray(forKey key: String) -> [String]? { object(forKey: key) as? [String] }
  public override func integer(forKey key: String) -> Int { scalar(key, { $0.intValue }, { $0.integerValue }) ?? 0 }
  public override func float(forKey key: String) -> Float { scalar(key, { $0.floatValue }, { $0.floatValue }) ?? 0 }
  public override func double(forKey key: String) -> Double { scalar(key, { $0.doubleValue }, { $0.doubleValue }) ?? 0 }
  public override func bool(forKey key: String) -> Bool { scalar(key, { $0.boolValue }, { $0.boolValue }) ?? false }

  public override func url(forKey key: String) -> URL? {
    if let path = object(forKey: key) as? NSString { return URL(filePath: path.expandingTildeInPath) }
    guard let data = self.data(forKey: key), let url = try? NSKeyedUnarchiver.unarchivedObject(ofClass: NSURL.self, from: data) else { return nil }
    return url as URL
  }

  public override func set(_ value: Any?, forKey key: String) { write(value, key) }
  public override func set(_ value: Int, forKey key: String) { write(value, key) }
  public override func set(_ value: Float, forKey key: String) { write(value, key) }
  public override func set(_ value: Double, forKey key: String) { write(value, key) }
  public override func set(_ value: Bool, forKey key: String) { write(value, key) }

  public override func set(_ url: URL?, forKey key: String) {
    if let url, !url.isFileURL {
      write(try? NSKeyedArchiver.archivedData(withRootObject: url as NSURL, requiringSecureCoding: true), key)
    } else {
      write(url?.path(percentEncoded: false), key)
    }
  }

  public override func removeObject(forKey key: String) { write(nil, key) }
  public override func dictionaryRepresentation() -> [String: Any] { lock.withLock { registered.merging(values) { $1 } } }
  @discardableResult public override func synchronize() -> Bool { true }

  public override func register(defaults: [String: Any]) {
    let added = defaults.mapValues { $0 as AnyObject }
    lock.withLock { registered.merge(added) { $1 } }
  }

  public override func persistentDomain(forName name: String) -> [String: Any]? { lock.withLock { domains[name] } }
  public override func setPersistentDomain(_ domain: [String: Any], forName name: String) { lock.withLock { domains[name] = domain } }
  public override func removePersistentDomain(forName name: String) { lock.withLock { domains[name] = nil } }
}
