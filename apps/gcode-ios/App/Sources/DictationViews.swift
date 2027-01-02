import AVFoundation
import Combine
import RemoteCore
import Speech
import SwiftUI
import UIKit

/// The choices of this phone about dictation.
private enum DictationKeys {
  static let enabled = "dictationEnabled"
  static let language = "dictationLanguage"
}

/// A field for a prompt that also tells what is selected in it, as UTF-16 offsets. Before iOS 18 the system does not say, and
/// dictated words go to the end.
struct PromptField: View {
  let title: String
  @Binding var text: String
  @Binding var selection: Range<Int>?

  var body: some View {
    if #available(iOS 18, *) {
      SelectingField(title: title, text: $text, selection: $selection)
    } else {
      TextField(title, text: $text, axis: .vertical)
    }
  }
}

@available(iOS 18, *)
private struct SelectingField: View {
  let title: String
  @Binding var text: String
  @Binding var selection: Range<Int>?

  @State private var picked: TextSelection?

  var body: some View {
    TextField(title, text: $text, selection: $picked, axis: .vertical)
      .onChange(of: picked) {
        // A selection can be a step behind the text, and then says nothing.
        guard case .selection(let range) = picked?.indices, range.upperBound <= text.endIndex else {
          selection = nil
          return
        }
        selection = range.lowerBound.utf16Offset(in: text)..<range.upperBound.utf16Offset(in: text)
      }
  }
}

/// The microphone beside a prompt, shown once dictation is switched on. It records into a sheet where the words are read and
/// corrected, and puts them into the draft only on request. Nothing is sent.
struct DictationButton: View {
  @Binding var text: String
  let selection: Range<Int>?

  @AppStorage(DictationKeys.enabled) private var enabled = false
  /// What was written and selected when the sheet was opened.
  @State private var target: Opened?

  private struct Opened: Identifiable {
    let id = UUID()
    let target: DictationTarget
  }

  var body: some View {
    if enabled {
      Button("Dictate", systemImage: "mic") {
        target = Opened(target: DictationTarget(text: text, selection: selection))
      }
      .sheet(item: $target) { opened in
        DictationSheet { words in text = opened.target.inserting(words, into: text) }
      }
    }
  }
}

/// Records, pauses and reviews one dictation. Leaving it in any way turns the microphone off.
private struct DictationSheet: View {
  let insert: (String) -> Void

  @Environment(AppModel.self) private var model
  @Environment(\.dismiss) private var dismiss
  @AppStorage(DictationKeys.language) private var language = ""
  @State private var recorder = DictationRecorder()

  private var state: Dictation { recorder.state }

  var body: some View {
    NavigationStack {
      Form {
        Section {
          status
          if state.capturing {
            Button("Pause", systemImage: "pause.circle") { recorder.pause() }
              .disabled(state.phase == .stopping)
          } else {
            Button(state.transcript.isEmpty ? "Record" : "Record more", systemImage: "mic.circle") {
              Task { await recorder.start(language: language) }
            }
          }
        }
        Section {
          if state.capturing {
            Text(state.transcript.isEmpty ? String(localized: "Speak now.") : state.transcript)
              .foregroundStyle(state.transcript.isEmpty ? .secondary : .primary)
          } else {
            TextField("Transcript", text: Binding(get: { state.transcript }, set: { recorder.edit($0) }), axis: .vertical)
              .lineLimit(3...12)
          }
        } header: {
          Text("Transcript")
        } footer: {
          Text("Recognised on this phone. No audio is kept or sent, and no agent tokens are used. Insert adds the words to your message without sending it.")
        }
      }
      .themedScreen()
      .navigationTitle("Dictation")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("Insert") {
            insert(state.transcript)
            dismiss()
          }
          .disabled(state.capturing || state.transcript.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
      }
    }
    .presentationDetents([.medium, .large])
    // Words that were not inserted are not lost to a stray swipe.
    .interactiveDismissDisabled(state.capturing || !state.transcript.isEmpty)
    .task { await recorder.start(language: language) }
    .onDisappear { recorder.cancel() }
    // Another computer's conversation never takes what was said for this one.
    .onChange(of: model.session?.id) {
      recorder.cancel()
      dismiss()
    }
    .onReceive(NotificationCenter.default.publisher(for: UIApplication.didEnterBackgroundNotification)) { _ in recorder.interrupt() }
    .onReceive(main(AVAudioSession.interruptionNotification)) { notice in
      let type = notice.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
      if type == AVAudioSession.InterruptionType.began.rawValue { recorder.interrupt() }
    }
    // Headphones taken out, or the system's audio service started again.
    .onReceive(main(.AVAudioEngineConfigurationChange)) { _ in recorder.interrupt() }
    .onReceive(main(AVAudioSession.mediaServicesWereResetNotification)) { _ in recorder.interrupt() }
  }

  /// Audio notices arrive on any thread.
  private func main(_ name: Notification.Name) -> some Publisher<Notification, Never> {
    NotificationCenter.default.publisher(for: name).receive(on: DispatchQueue.main)
  }

  @ViewBuilder private var status: some View {
    switch state.phase {
    case .idle: Label("Not recording", systemImage: "mic.slash")
    case .starting: Label("Starting…", systemImage: "hourglass")
    case .recording: Label("Recording", systemImage: "waveform").foregroundStyle(.red)
    case .stopping: Label("Finishing…", systemImage: "hourglass")
    case .paused: Label("Paused, microphone off", systemImage: "pause")
    case .failed(let reason):
      Label(reason, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
      if let settings = URL(string: UIApplication.openSettingsURLString) {
        Link("Open Settings", destination: settings)
      }
    }
  }
}

/// The switch that turns dictation on, with what it does with the microphone, and the language it listens for.
struct DictationSettingsSection: View {
  @AppStorage(DictationKeys.enabled) private var enabled = false
  @AppStorage(DictationKeys.language) private var language = ""
  /// The languages this phone recognises by itself.
  @State private var languages: [String] = []

  var body: some View {
    Section {
      Toggle("Voice dictation", isOn: $enabled)
      if enabled {
        Picker("Language", selection: $language) {
          Text("Phone's language").tag("")
          ForEach(languages, id: \.self) { Text(name($0)).tag($0) }
          // The stored pick stays selectable while the list is read.
          if !language.isEmpty && !languages.contains(language) { Text(name(language)).tag(language) }
        }
      }
    } footer: {
      Text("Adds a microphone beside the message field. iOS asks for the microphone and speech recognition the first time. Speech is recognised on this phone only: no audio is kept or sent. The keyboard's own dictation works either way.")
    }
    .task(id: enabled) {
      // Asking every language takes a moment, so it is done off the main thread.
      if enabled { languages = await Task.detached { Self.onDevice() }.value }
    }
  }

  private func name(_ identifier: String) -> String {
    Locale.current.localizedString(forIdentifier: identifier) ?? identifier
  }

  private nonisolated static func onDevice() -> [String] {
    SFSpeechRecognizer.supportedLocales()
      .filter { SFSpeechRecognizer(locale: $0)?.supportsOnDeviceRecognition == true }
      .map(\.identifier)
      .sorted()
  }
}
