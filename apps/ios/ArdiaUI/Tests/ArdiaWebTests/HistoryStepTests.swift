import Foundation
import Testing
@testable import ArdiaWeb

@Suite struct HistoryStepTests {
  @Test(arguments: [
    (true, "https://a.test/home", "https://b.test/", true),
    (false, "https://a.test/home", "https://b.test/", false),
    (true, "https://b.test/home", "https://b.test/", false),
    (true, "https://a.test/home", "https://a.test/once", false),
    (true, "https://a.test/home", "https://www.a.test:8443/", false),
    (true, "https://a.test/home", "https://a.test/item", false),
  ])
  func `only a history step within a site, back at its own address after a redirect to another, may be lost`(isHistory: Bool, page: String, target: String, waits: Bool) throws {
    let item = try #require(URL(string: "https://a.test/item"))
    let redirect = URLRequest(url: try #require(URL(string: target)))
    var step = HistoryStep()
    step.allowed(URLRequest(url: item), isHistory: isHistory)
    step.started(from: URL(string: page))
    let early = step.returned(to: item)
    #expect(!early)
    step.allowed(redirect, isHistory: isHistory)
    let returned = step.returned(to: item)
    #expect(returned == waits)
    #expect(step.redirect == (waits ? redirect : nil))

    var healthy = step
    healthy.pageAsked()
    #expect(healthy.redirect == nil)

    step.ended()
    #expect(step.redirect == nil)
    let late = step.returned(to: item)
    #expect(!late)
  }

  @Test(arguments: [false, true])
  func `a Stop holds for the reopened redirect only, which is refused once a link took over`(isStoppedBefore: Bool) throws {
    let redirect = try #require(URL(string: "https://b.test/")), page = URL(string: "https://a.test/home")
    var step = HistoryStep()
    step.reopened(redirect, isStopped: isStoppedBefore)
    if !isStoppedBefore {
      #expect(!step.isReopenStopped)
      step.stop()
    }
    let alone = step.refuses(redirect, isLink: false)
    #expect(!alone && step.isReopenStopped)
    var started = step
    let startsStopped = started.reopenStarted()
    #expect(startsStopped && !started.isReopenStopped)

    let link = step.refuses(redirect, isLink: true)
    step.started(from: page)
    step.left()
    #expect(!link && step.isReopenStopped)
    let refused = step.refuses(redirect, isLink: false)
    let again = step.refuses(redirect, isLink: false)
    #expect(refused && !again)
  }

  @Test func `a Stop before the load is lost is kept until it is reopened, and dropped by the next load`() throws {
    let item = try #require(URL(string: "https://a.test/item")), page = URL(string: "https://a.test/home")
    var step = HistoryStep()
    step.stop()
    #expect(!step.isStopped)
    step.allowed(URLRequest(url: item), isHistory: true)
    step.started(from: page)
    step.stop()
    #expect(step.isStopped && !step.isReopenStopped)
    step.started(from: page)
    #expect(!step.isStopped)
  }
}
