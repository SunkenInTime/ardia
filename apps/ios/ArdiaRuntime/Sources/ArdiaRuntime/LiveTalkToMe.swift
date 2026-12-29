import ArdiaSettings
import ArdiaWeb

extension LiveSettings: TalkToMePreferences {
  public var talkToMeIsOn: Bool {
    get { bool(.talkToMe) }
    set { setBool(.talkToMe, newValue) }
  }

  public var talkToMeVoice: String {
    get { text(.talkToMeVoice) ?? "" }
    set { self.set(.talkToMeVoice, to: .text(newValue)) }
  }

  public var talkToMeSpeed: Double {
    get { number(.talkToMeSpeed) }
    set { self.set(.talkToMeSpeed, to: .number(newValue)) }
  }
}
