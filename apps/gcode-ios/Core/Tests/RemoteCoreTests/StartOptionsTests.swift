import Foundation
import Testing

@testable import RemoteCore

/// Two assistants as the computer sends them: the second is switched off, and the first has a model with one level.
private func options() throws -> StartOptions {
  let answer = """
    {"blocked":null,"assistant":"one","assistants":[
      {"id":"one","name":"One","disabled":null,
       "accounts":[{"id":"","name":"Own"},{"id":"second","name":"Work"}],
       "models":[{"name":"Small","title":"Small","levels":["Low"]},{"name":"Large","title":"Large","levels":[]}],
       "efforts":["Low","High"],
       "modes":[{"name":"Ask","title":"Ask","description":"","disabled":null},
                {"name":"Full","title":"Full access","description":"","disabled":"Allow it there first."}],
       "defaults":{"assistant":"one","account":"","model":"Large","effort":"High","mode":"Ask"}},
      {"id":"two","name":"Two","disabled":"Not installed.","accounts":[{"id":"","name":"Own"}],"models":[],"efforts":[],"modes":[],
       "defaults":{"assistant":"two","account":"","model":null,"effort":null,"mode":null}}
    ]}
    """
  return try JSONDecoder().decode(StartOptions.self, from: Data(answer.utf8))
}

@Test func startsFromTheComputersDefaultsAndKeepsAPickThatIsStillOffered() throws {
  let options = try options()
  let usual = StartChoice(assistant: "one", model: "Large", effort: "High", mode: "Ask")
  #expect(options.choice(keeping: nil) == usual)
  let picked = StartChoice(assistant: "one", account: "second", model: "Small", effort: "Low")
  #expect(options.choice(keeping: picked) == picked)
  // A part that is gone brings that assistant's own settings back, and an assistant that is gone the computer's.
  var stale = picked
  stale.account = "gone"
  #expect(options.choice(keeping: stale) == usual)
  stale.assistant = "gone"
  #expect(options.choice(keeping: stale) == usual)
}

@Test func saysWhyAPickCannotBeStarted() throws {
  let options = try options()
  #expect(options.problem(with: StartChoice(assistant: "one", mode: "Ask")) == nil)
  #expect(options.problem(with: StartChoice(assistant: "one", mode: "Full")) == "Allow it there first.")
  #expect(options.problem(with: StartChoice(assistant: "two")) == "Not installed.")
}

@Test func dropsALevelTheNewModelDoesNotTake() throws {
  let options = try options()
  let high = StartChoice(assistant: "one", model: "Large", effort: "High")
  #expect(options.choice(high, model: "Small") == StartChoice(assistant: "one", model: "Small"))
  #expect(options.choice(high, model: nil) == StartChoice(assistant: "one", effort: "High"))
}
