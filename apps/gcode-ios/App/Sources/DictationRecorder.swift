@preconcurrency import AVFoundation
import Observation
import RemoteCore
@preconcurrency import Speech

/// The microphone and the system's on-device recogniser behind one dictation. Audio goes from the microphone to the recogniser
/// only: nothing is written to disk, sent anywhere or logged.
@MainActor @Observable
final class DictationRecorder {
  private(set) var state = Dictation()

  @ObservationIgnored private var engine: AVAudioEngine?
  @ObservationIgnored private var request: SFSpeechAudioBufferRecognitionRequest?
  @ObservationIgnored private var task: SFSpeechRecognitionTask?
  /// Ends a stretch that was left running, or whose last words do not arrive.
  @ObservationIgnored private var deadline: Task<Void, Never>?

  /// The longest stretch, so that a forgotten microphone does not stay on.
  private static let longest = Duration.seconds(300)
  /// How long the last words are waited for after the microphone is off.
  private static let lastWords = Duration.seconds(2)

  /// Starts or resumes, asking for the two permissions the first time. `language` is empty for the phone's own.
  func start(language: String) async {
    guard let run = state.start() else { return }
    let speech = await Self.speechPermission()
    // Cancelled or paused while the system was asking.
    guard state.isCurrent(run) else { return }
    guard speech == .authorized else {
      return state.failed(String(localized: "Speech recognition is not allowed for this app. Allow it in Settings, or type instead."), run)
    }
    let microphone = await AVAudioApplication.requestRecordPermission()
    guard state.isCurrent(run) else { return }
    guard microphone else {
      return state.failed(String(localized: "The microphone is not allowed for this app. Allow it in Settings, or type instead."), run)
    }
    let locale = language.isEmpty ? Locale.current : Locale(identifier: language)
    // A recogniser that would need a server is refused, so that audio never leaves the phone.
    guard let recognizer = SFSpeechRecognizer(locale: locale), recognizer.supportsOnDeviceRecognition else {
      return state.failed(String(localized: "This phone cannot recognise this language by itself. Pick another in Settings, or type instead."), run)
    }
    guard recognizer.isAvailable else {
      return state.failed(String(localized: "Speech recognition is not available right now. Type instead, or try again."), run)
    }
    do {
      try begin(recognizer, run)
      state.started(run)
    } catch {
      release()
      state.failed(String(localized: "The microphone could not be started. Type instead, or try again."), run)
    }
  }

  /// Turns the microphone off and waits a moment for the last words.
  func pause() {
    let run = state.run
    state.pause()
    guard state.phase == .stopping else { return release() }
    stopCapture()
    request?.endAudio()
    expire(run, after: Self.lastWords)
  }

  /// Gives everything up at once and keeps the words: a call, another app or a lost microphone.
  func interrupt() {
    guard state.capturing else { return }
    state.interrupt()
    release()
  }

  /// Gives everything up, the words too.
  func cancel() {
    state.cancel()
    release()
  }

  func edit(_ text: String) {
    state.edit(text)
  }

  private func begin(_ recognizer: SFSpeechRecognizer, _ run: Int) throws {
    let audio = AVAudioSession.sharedInstance()
    try audio.setCategory(.record, mode: .measurement, options: .duckOthers)
    try audio.setActive(true)
    let engine = AVAudioEngine()
    self.engine = engine
    let format = engine.inputNode.outputFormat(forBus: 0)
    // Installing a tap without an input would end the app.
    guard format.sampleRate > 0, format.channelCount > 0 else { throw CocoaError(.featureUnsupported) }
    let request = SFSpeechAudioBufferRecognitionRequest()
    request.requiresOnDeviceRecognition = true
    request.shouldReportPartialResults = true
    request.addsPunctuation = true
    request.taskHint = .dictation
    self.request = request
    Self.feed(engine.inputNode, format: format, into: request)
    engine.prepare()
    try engine.start()
    task = Self.recognize(request, with: recognizer) { [weak self] text, utteranceEnded, final, broke in
      self?.receive(text, utteranceEnded: utteranceEnded, final: final, broke: broke, run)
    }
    expire(run, after: Self.longest)
  }

  private func receive(_ text: String?, utteranceEnded: Bool, final: Bool, broke: Bool, _ run: Int) {
    guard state.isCurrent(run) else { return }
    if let text { state.heard(text, utteranceEnded: utteranceEnded, run) }
    guard final || broke else { return }
    // After the microphone was turned off, an error only says that there was nothing more.
    if broke && state.phase != .stopping {
      state.failed(String(localized: "Dictation stopped. Your words are kept; record again or type instead."), run)
    } else {
      state.finished(run)
    }
    release()
  }

  private func expire(_ run: Int, after time: Duration) {
    deadline?.cancel()
    deadline = Task { [weak self] in
      try? await Task.sleep(for: time)
      guard !Task.isCancelled, let self, self.state.isCurrent(run) else { return }
      if self.state.phase == .stopping {
        self.state.finished(run)
        self.release()
      } else {
        self.pause()
      }
    }
  }

  /// Turns the microphone off and lets other apps play again.
  private func stopCapture() {
    guard let engine else { return }
    engine.inputNode.removeTap(onBus: 0)
    engine.stop()
    self.engine = nil
    try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
  }

  private func release() {
    deadline?.cancel()
    deadline = nil
    stopCapture()
    task?.cancel()
    (task, request) = (nil, nil)
  }

  // The system calls the closures below on threads of its own, so they are made outside the main actor.

  private nonisolated static func speechPermission() async -> SFSpeechRecognizerAuthorizationStatus {
    await withCheckedContinuation { done in
      SFSpeechRecognizer.requestAuthorization { done.resume(returning: $0) }
    }
  }

  private nonisolated static func feed(_ input: AVAudioInputNode, format: AVAudioFormat, into request: SFSpeechAudioBufferRecognitionRequest) {
    input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in request.append(buffer) }
  }

  private nonisolated static func recognize(
    _ request: SFSpeechAudioBufferRecognitionRequest, with recognizer: SFSpeechRecognizer,
    report: @escaping @MainActor @Sendable (String?, Bool, Bool, Bool) -> Void
  ) -> SFSpeechRecognitionTask {
    recognizer.recognitionTask(with: request) { result, error in
      let text = result?.bestTranscription.formattedString
      let ended = result?.speechRecognitionMetadata != nil
      let final = result?.isFinal ?? false
      let broke = error != nil
      // The main queue keeps the results in the order they came.
      DispatchQueue.main.async {
        MainActor.assumeIsolated { report(text, ended, final, broke) }
      }
    }
  }
}
