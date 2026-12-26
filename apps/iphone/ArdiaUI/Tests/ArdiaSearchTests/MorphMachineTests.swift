@testable import ArdiaSearch
import Testing

struct MorphMachineTests {
  @Test func `an open that settles stays open and hands nothing back`() {
    var machine = MorphMachine()
    #expect(machine.target == 1)
    #expect(machine.settled(machine.generation) == .none)
    #expect(machine.phase == .open)
  }

  @Test func `closing mid open folds from where it is and hands back once`() {
    var machine = MorphMachine()
    let opening = machine.generation
    #expect(machine.close() == .fold)
    #expect(machine.target == 0)
    #expect(machine.settled(opening) == .none)
    #expect(machine.phase == .closing)
    #expect(machine.settled(machine.generation) == .handBack)
    #expect(machine.phase == .gone)
    #expect(machine.settled(machine.generation) == .none)
  }

  @Test func `reopening mid fold cancels the hand back`() {
    var machine = MorphMachine()
    _ = machine.settled(machine.generation)
    _ = machine.close()
    let folding = machine.generation
    #expect(machine.reopen() == .expand)
    #expect(machine.target == 1)
    #expect(machine.settled(folding) == .none)
    #expect(machine.phase == .opening)
    #expect(machine.settled(machine.generation) == .none)
    #expect(machine.phase == .open)
  }

  @Test func `the field blends from glass to the panel fill on one curve through open, fold and catch`() {
    var opening = MorphMachine()
    var open = opening
    _ = open.settled(open.generation)
    var folding = open
    #expect(folding.close() == .fold)
    var caught = folding
    #expect(caught.reopen() == .expand)
    for step in 0...100 {
      let progress = Double(step) / 100
      let rising = SearchMorph.fieldFill(progress, inPanel: SearchMorph.fieldInPanel(hasPanel: true, machine: opening))
      for machine in [open, folding, caught] {
        let fill = SearchMorph.fieldFill(progress, inPanel: SearchMorph.fieldInPanel(hasPanel: true, machine: machine))
        #expect(fill == rising, "progress \(progress) in \(machine.phase)")
      }
    }
    #expect(SearchMorph.fieldFill(1, inPanel: SearchMorph.fieldInPanel(hasPanel: true, machine: folding)) == 1)
    #expect(SearchMorph.fieldFill(1, inPanel: SearchMorph.fieldInPanel(hasPanel: false, machine: folding)) == 0)
    _ = opening.depart()
    #expect(!SearchMorph.fieldInPanel(hasPanel: true, machine: opening))
  }

  @Test func `a reopen asked for after the fold landed opens the field again`() {
    var machine = MorphMachine()
    _ = machine.settled(machine.generation)
    _ = machine.close()
    #expect(machine.settled(machine.generation) == .handBack)
    #expect(machine.phase == .gone)
    #expect(machine.reopen() == .expand)
    #expect(machine.target == 1)
    #expect(machine.acceptsInput)
    #expect(machine.settled(machine.generation) == .none)
    #expect(machine.phase == .open)
  }

  @Test func `repeated closes and reopens only act on a real change`() {
    var machine = MorphMachine()
    #expect(machine.reopen() == .none)
    #expect(machine.close() == .fold)
    #expect(machine.close() == .none)
    #expect(machine.reopen() == .expand)
    #expect(machine.reopen() == .none)
  }

  @Test func `a departing field can no longer close, reopen or take input`() {
    var machine = MorphMachine()
    #expect(machine.depart() == .depart)
    #expect(!machine.acceptsInput)
    #expect(machine.close() == .none)
    #expect(machine.reopen() == .none)
    #expect(machine.depart() == .none)
    #expect(machine.settled(machine.generation) == .none)
  }

  @Test func `a folding field cannot depart`() {
    var machine = MorphMachine()
    _ = machine.close()
    #expect(machine.depart() == .none)
    #expect(machine.isFolding)
  }
}
