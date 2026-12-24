import Observation

public protocol TalkToMePreferences: AnyObject, Observable {
  var talkToMeIsOn: Bool { get set }
  var talkToMeVoice: String { get set }
  var talkToMeSpeed: Double { get set }
}

@Observable
public final class InMemoryTalkToMePreferences: TalkToMePreferences {
  public var talkToMeIsOn = false
  public var talkToMeVoice = "Harper"
  public var talkToMeSpeed = 1.0

  public init() {}
}
