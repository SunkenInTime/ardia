#if canImport(JavaScriptCore)
import JavaScriptCore
import Testing
@testable import ArdiaWeb

@Suite struct SwipeClaimScriptTests {
  private func claims(leaf: String, outer: String = "auto", tag: String = "div") throws -> Bool {
    let context = try #require(JSContext())
    context.evaluateScript("""
      var asked, x = 40, y = 900, answer;
      const node = (tag, action, parentElement) => ({ action, parentElement, matches: list => list.split(', ').includes(tag), getRootNode: () => ({}) });
      const outer = node('div', '\(outer)', null);
      const leaf = node('\(tag)', '\(leaf)', outer);
      const window = { visualViewport: { pageLeft: 0, offsetLeft: 0, pageTop: 700, offsetTop: 20 } };
      const document = { elementFromPoint: (x, y) => { asked = [x, y].join(); return leaf; } };
      const getComputedStyle = element => ({ touchAction: element.action });
      answer = (() => { \(SwipeClaimScript.source) })();
      """)
    #expect(context.evaluateScript("asked").toString() == "40,220")
    #expect(context.evaluateScript("typeof answer").toString() == "boolean")
    return context.evaluateScript("answer").toBool()
  }

  @Test(arguments: ["pan-y", "none", "pan-y pinch-zoom"])
  func `the page keeps sideways swipes it asks for, on the element or around it`(action: String) throws {
    #expect(try claims(leaf: action))
    #expect(try claims(leaf: "auto", outer: action))
  }

  @Test(arguments: ["auto", "manipulation", "pan-x pan-y", ""])
  func `history takes the swipe where the page leaves sideways panning to the browser`(action: String) throws {
    #expect(try !claims(leaf: action))
  }

  @Test(arguments: ["iframe", "input[type=\"range\"]", "video[controls]", "audio[controls]"])
  func `embedded pages, range sliders and media controls keep their swipes`(tag: String) throws {
    #expect(try claims(leaf: "auto", tag: tag))
  }
}
#endif
