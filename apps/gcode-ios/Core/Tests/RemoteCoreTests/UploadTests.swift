import Foundation
import Testing

@testable import RemoteCore

/// A computer that keeps uploads in memory, and can lose the connection after some pieces.
private actor Computer: RemoteCalling {
  private(set) var files: [String: (size: Int, data: Data)] = [:]
  private(set) var messages: [(text: String, uploads: [String], references: [String])] = []
  /// The number of pieces taken before the next one is lost.
  private var piecesUntilLost: Int?
  private var refusal: String?

  func lose(after pieces: Int) { piecesUntilLost = pieces }
  func refuse(_ reason: String?) { refusal = reason }

  func call<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String?) async throws -> Answer<Value> {
    let line = try request.line(id: 1)
    let object = try JSONSerialization.jsonObject(with: line) as? [String: Any] ?? [:]
    let upload = object["upload"] as? String ?? ""
    var answer: [String: Any] = [:]
    switch object["method"] as? String {
    case "upload_begin":
      if files[upload] == nil { files[upload] = (object["size"] as? Int ?? 0, Data()) }
      answer = ["offset": files[upload]?.data.count ?? 0, "chunk": 4]
    case "upload_chunk":
      if let left = piecesUntilLost {
        if left == 0 {
          piecesUntilLost = nil
          throw RemoteError.unreachable
        }
        piecesUntilLost = left - 1
      }
      #expect(object["offset"] as? Int == files[upload]?.data.count)
      files[upload]?.data.append(Data(base64Encoded: object["data"] as? String ?? "") ?? Data())
      answer = ["offset": files[upload]?.data.count ?? 0]
    case "upload_cancel":
      files[upload] = nil
    case "submit":
      if let refusal { throw RemoteError.refused(refusal) }
      messages.append((object["text"] as? String ?? "", object["uploads"] as? [String] ?? [], object["references"] as? [String] ?? []))
    default:
      throw RemoteError.unsupported
    }
    let data = try JSONSerialization.data(withJSONObject: ["id": 1, "ok": answer])
    return try decodeAnswer(data, as: type)
  }

  func close() async {}
}

/// Waits for the uploads to come to rest.
@MainActor
private func settle(_ tray: AttachmentTray) async throws {
  for _ in 0..<500 {
    if tray.items.allSatisfy({ $0.state != .waiting && $0.state != .uploading }) { return }
    try await Task.sleep(for: .milliseconds(2))
  }
}

@MainActor
private func session(_ computer: Computer) -> Session {
  Session(pairing: Pairing(hosts: ["a"], port: 1, token: "t", pin: "p"), client: computer)
}

@Test @MainActor func anInterruptedUploadGoesOnAndIsSentWithTheWords() async throws {
  let computer = Computer()
  let session = session(computer)
  let tray = session.tray(for: .thread("t"))
  await computer.lose(after: 1)
  #expect(tray.add(name: "notes.txt", data: Data("0123456789".utf8), session: session) == nil)
  #expect(tray.add(file: "src/a.rs") == nil)
  try await settle(tray)
  let upload = try #require(tray.items.first)
  #expect(upload.sent == 4 && !tray.ready)

  tray.retry(upload.id, session: session)
  try await settle(tray)
  #expect(tray.ready)
  #expect(await computer.files[upload.id]?.data == Data("0123456789".utf8))

  await computer.refuse("Trust this project.")
  await #expect(throws: RemoteError.self) { try await tray.submit(to: .thread("t"), text: "Look", session: session) }
  #expect(tray.items.count == 2)
  try await settle(tray)

  await computer.refuse(nil)
  _ = try await tray.submit(to: .thread("t"), text: "Look", session: session)
  let message = try #require(await computer.messages.first)
  #expect(message.text == "Look" && message.uploads == [upload.id] && message.references == ["src/a.rs"])
  #expect(tray.isEmpty)
}

@Test @MainActor func removingAnUploadGivesItUpOnTheComputer() async throws {
  let computer = Computer()
  let session = session(computer)
  let tray = session.tray(for: .project("/p"))
  #expect(tray.add(name: "a.txt", data: Data("abc".utf8), session: session) == nil)
  try await settle(tray)
  tray.remove(tray.items[0].id, session: session)
  #expect(tray.isEmpty)
  for _ in 0..<500 where await !computer.files.isEmpty { try await Task.sleep(for: .milliseconds(2)) }
  #expect(await computer.files.isEmpty)
}

@Test func onlyWhatAnAssistantCanReadIsAttached() {
  #expect(AttachmentRules.problem(with: Data([0x89, 0x50, 0x4E, 0x47, 0, 0])) == nil)
  #expect(AttachmentRules.problem(with: Data("%PDF-1.7\0".utf8)) == nil)
  #expect(AttachmentRules.problem(with: Data("text".utf8)) == nil)
  #expect(AttachmentRules.problem(with: Data([0, 1, 2])) != nil)
  #expect(AttachmentRules.problem(with: Data()) != nil)
  #expect(AttachmentRules.problem(with: Data(count: AttachmentRules.size + 1)) != nil)
}
