import ArdiaIntegration
import ArdiaSystem
import ArdiaTestSupport
import Foundation
import Testing

@Suite struct SpotlightClearTests {
  private struct Refused: Error {}

  @Test func `a deletion Spotlight refuses is never taken for a finished one, even with no record of what was indexed`() async throws {
    let defaults = ScratchDefaults()
    let indexer = SpotlightTabIndexer(defaults: defaults, tabs: { [] }, emptyIndex: { throw Refused() }, indexed: {})
    #expect(await indexer.forgetAll() == false)
    #expect(SpotlightFingerprints.load(from: defaults) == nil)
    SpotlightFingerprints(values: ["tab": "1"]).save(to: defaults)
    #expect(await indexer.forgetAll() == false)
    #expect(SpotlightFingerprints.load(from: defaults)?.values == ["tab": "1"])
  }

  @Test func `clearing empties the whole index and its record`() async throws {
    let defaults = ScratchDefaults()
    SpotlightFingerprints(values: ["tab": "1"]).save(to: defaults)
    var deletions = 0
    let indexer = SpotlightTabIndexer(defaults: defaults, tabs: { [] }, emptyIndex: { deletions += 1 }, indexed: {})
    #expect(await indexer.forgetAll())
    #expect(deletions == 1)
    #expect(SpotlightFingerprints.load(from: defaults)?.values.isEmpty == true)
  }
}
