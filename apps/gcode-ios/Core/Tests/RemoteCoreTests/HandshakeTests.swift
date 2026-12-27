import Foundation
import Testing

@testable import RemoteCore

/// The handshakes of old and new peers, shared with the computer's tests.
private struct Handshakes {
  let phones: [[String: Any]]
  let hosts: [[String: Any]]

  init() throws {
    var folder = URL(filePath: #filePath)
    // Up from this file to the repository.
    for _ in 0..<6 { folder.deleteLastPathComponent() }
    let data = try Data(contentsOf: folder.appending(path: "crates/remote/tests/fixtures/handshake.json"))
    let object = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
    phones = try #require(object["phones"] as? [[String: Any]])
    hosts = try #require(object["hosts"] as? [[String: Any]])
  }
}

@Test func readsOldAndNewHosts() throws {
  for host in try Handshakes().hosts {
    let name = try #require(host["case"] as? String)
    let line = try JSONSerialization.data(withJSONObject: try #require(host["answer"]))
    var outcome = "connected"
    do {
      let info = try decodeHello(line)
      let expected = try #require(host["capabilities"] as? [String])
      #expect(info.capabilities == Set(expected.compactMap(Capability.init)), "\(name)")
    } catch RemoteError.incompatible(_) {
      outcome = "incompatible"
    } catch RemoteError.unpaired {
      outcome = "unpaired"
    } catch RemoteError.garbled {
      outcome = "garbled"
    }
    #expect(outcome == host["outcome"] as? String, "\(name)")
  }
}

@Test func greetsAsACurrentPhone() throws {
  let line = try Request.hello(token: "secret").line(id: 1)
  var sent = try #require(try JSONSerialization.jsonObject(with: line) as? [String: Any])
  #expect(sent.removeValue(forKey: "token") as? String == "secret")
  let current = try Handshakes().phones.first { $0["case"] as? String == "a current phone" }
  let expected = try #require(current?["hello"] as? [String: Any])
  #expect(NSDictionary(dictionary: sent) == NSDictionary(dictionary: expected))
}

@Test func namesWhatEveryRequestNeeds() throws {
  let chat: [Request] = [
    .overview, .thread("t"), .send(thread: "t", text: "x"), .start(project: "p", text: "x"),
    .answer(thread: "t", request: "r", decision: .deny, revision: nil), .reply(thread: "t", request: "r", answers: []), .stop(thread: "t"),
  ]
  #expect(Request.hello(token: "s").capability == nil)
  for request in chat + [.input(thread: "t", request: "r")] {
    let object = try #require(try JSONSerialization.jsonObject(with: try request.line(id: 1)) as? [String: Any])
    #expect(request.capability?.rawValue == object["method"] as? String)
  }
  // A computer that lists nothing still does all of this, so chatting with it keeps working.
  #expect(Set(chat.compactMap(\.capability)) == Capability.version1)
}
