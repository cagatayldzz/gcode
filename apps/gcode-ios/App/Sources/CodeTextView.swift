import RemoteCore
import SwiftUI
import UIKit

/// The text view of one file with line numbers, colors, folding, automatic indentation and a row of keys above the keyboard. It
/// lives as long as its tab, so that undo, folds and the place survive moving between tabs.
@MainActor final class CodeEditorView: UIView, UITextViewDelegate, @preconcurrency NSLayoutManagerDelegate {
  /// What the user typed.
  var changed: (String) -> Void = { _ in }
  var saveRequested: () -> Void = {}
  var indent = Indent()

  private let textView: CodeInput
  private let gutter = GutterView()
  private let file: String
  /// The blocks of the text and where each line starts, worked out after a change.
  private var blocks: [Fold] = []
  private var lineStarts: [Int] = [0]
  /// The characters that are folded away.
  private var folded: [NSRange] = []
  private var pending: Task<Void, Never>?
  private let font = UIFont.monospacedSystemFont(ofSize: UIFont.preferredFont(forTextStyle: .footnote).pointSize, weight: .regular)

  init(file: String) {
    self.file = file
    // The older layout engine, which lets characters be left out of the layout for folding.
    textView = CodeInput(usingTextLayoutManager: false)
    super.init(frame: .zero)
    textView.delegate = self
    textView.layoutManager.delegate = self
    textView.font = font
    textView.textColor = .label
    textView.backgroundColor = .systemBackground
    textView.autocorrectionType = .no
    textView.autocapitalizationType = .none
    textView.spellCheckingType = .no
    textView.smartQuotesType = .no
    textView.smartDashesType = .no
    textView.smartInsertDeleteType = .no
    textView.alwaysBounceVertical = true
    textView.keyboardDismissMode = .interactive
    textView.isFindInteractionEnabled = true
    textView.commands = self
    textView.inputAccessoryView = keys()
    gutter.font = font
    gutter.tapped = { [weak self] y in self?.toggleFold(at: y) }
    addSubview(textView)
    addSubview(gutter)
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("Made in code only.") }

  var text: String { textView.text }

  var isEditable: Bool {
    get { textView.isEditable }
    set { textView.isEditable = newValue }
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    textView.frame = bounds
    measure()
  }

  /// Takes a text that did not come from typing. `undoable` keeps what was there one undo away.
  func show(_ new: String, undoable: Bool) {
    guard new != textView.text else { return }
    folded = []
    let selection = textView.selectedRange
    if undoable, textView.isEditable, let all = textView.textRange(from: textView.beginningOfDocument, to: textView.endOfDocument) {
      textView.replace(all, withText: new)
    } else {
      textView.text = new
      textView.undoManager?.removeAllActions()
    }
    textView.selectedRange = NSRange(location: min(selection.location, (new as NSString).length), length: 0)
    restyle()
  }

  /// The number of the line at the top of the screen, from 0.
  var topLine: Int {
    let point = CGPoint(x: textView.textContainerInset.left + 1, y: textView.contentOffset.y + textView.adjustedContentInset.top + 1)
    guard let position = textView.closestPosition(to: point) else { return 0 }
    return line(of: textView.offset(from: textView.beginningOfDocument, to: position))
  }

  /// Where the cursor is, as a language server names places.
  var cursor: TextPlace {
    TextPlace(offset: textView.selectedRange.location, in: textView.text ?? "")
  }

  /// Puts the cursor on a place and brings its line to the top.
  func reveal(_ place: TextPlace) {
    unfoldAll()
    textView.selectedRange = NSRange(location: place.offset(in: textView.text ?? ""), length: 0)
    scroll(toLine: place.line)
  }

  /// Brings a line to the top.
  func scroll(toLine line: Int) {
    guard line > 0, line < lineStarts.count else { return }
    layoutIfNeeded()
    let glyph = textView.layoutManager.glyphIndexForCharacter(at: lineStarts[line])
    let rect = textView.layoutManager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
    textView.setContentOffset(CGPoint(x: 0, y: rect.minY + textView.textContainerInset.top), animated: false)
  }

  func find() {
    unfoldAll()
    textView.findInteraction?.presentFindNavigator(showingReplace: textView.isEditable)
  }

  func foldAll() {
    folded = blocks.compactMap(range(of:))
    relayout()
  }

  func unfoldAll() {
    guard !folded.isEmpty else { return }
    folded = []
    relayout()
  }

  // MARK: Text changes

  func textView(_ view: UITextView, shouldChangeTextIn range: NSRange, replacementText new: String) -> Bool {
    shiftFolds(replacing: range, with: (new as NSString).length)
    guard new == "\n", view.markedTextRange == nil else { return true }
    let string = view.text as NSString
    let start = string.lineRange(for: NSRange(location: range.location, length: 0)).location
    let before = string.substring(with: NSRange(location: start, length: range.location - start))
    replace(range, with: "\n" + indentation(after: before, unit: indent.unit))
    return false
  }

  func textViewDidChange(_ view: UITextView) {
    changed(view.text)
    pending?.cancel()
    pending = Task {
      // Coloring the whole text waits for a pause in the typing.
      try? await Task.sleep(for: .milliseconds(150))
      if !Task.isCancelled { restyle() }
    }
    gutter.setNeedsDisplay()
  }

  func textViewDidChangeSelection(_ view: UITextView) {
    // A cursor that lands in folded text opens it.
    let at = view.selectedRange.location
    if folded.contains(where: { at > $0.location && at < NSMaxRange($0) }) {
      folded.removeAll { at > $0.location && at < NSMaxRange($0) }
      relayout()
    }
  }

  func scrollViewDidScroll(_ scrollView: UIScrollView) {
    place()
  }

  /// Replaces characters in a way that can be undone.
  private func replace(_ range: NSRange, with new: String) {
    guard
      let from = textView.position(from: textView.beginningOfDocument, offset: range.location),
      let to = textView.position(from: from, offset: range.length),
      let target = textView.textRange(from: from, to: to)
    else { return }
    textView.replace(target, withText: new)
    textViewDidChange(textView)
  }

  /// Puts a snippet where the cursor is, indented like the line it goes on.
  func insert(snippet body: String) {
    guard textView.isEditable else { return }
    let string = textView.text as NSString
    let selected = textView.selectedRange
    let line = string.substring(with: string.lineRange(for: NSRange(location: selected.location, length: 0)))
    let snippet = SnippetText(body, indent: String(line.prefix { $0 == " " || $0 == "\t" }), unit: indent.unit)
    unfoldAll()
    replace(selected, with: snippet.text)
    textView.selectedRange = NSRange(location: selected.location + snippet.cursor, length: 0)
  }

  /// Moves the selected lines one step in or out.
  func shift(outward: Bool) {
    guard textView.isEditable else { return }
    let string = textView.text as NSString
    let selected = textView.selectedRange
    let lines = string.lineRange(for: selected)
    let new = shifted(string.substring(with: lines), unit: indent.unit, outward: outward)
    unfoldAll()
    replace(lines, with: new)
    let length = (new as NSString).length
    if selected.length == 0 {
      textView.selectedRange = NSRange(location: max(lines.location, selected.location + length - lines.length), length: 0)
    } else {
      textView.selectedRange = NSRange(location: lines.location, length: length)
    }
  }

  /// Puts a step of indentation where the cursor is, or moves the selected lines in.
  func tab() {
    guard textView.isEditable else { return }
    if textView.selectedRange.length > 0 { return shift(outward: false) }
    textView.insertText(indent.unit)
  }

  // MARK: Colors, lines and folds

  /// Colors the text and reads its lines and blocks again.
  private func restyle() {
    let text = textView.text ?? ""
    lineStarts = [0]
    for (at, unit) in text.utf16.enumerated() where unit == 10 { lineStarts.append(at + 1) }
    blocks = folds(of: text)
    let storage = textView.textStorage
    let all = NSRange(location: 0, length: storage.length)
    // Text being composed by an input method keeps its own marking.
    if textView.markedTextRange == nil {
      storage.beginEditing()
      storage.setAttributes([.font: font, .foregroundColor: UIColor.label], range: all)
      for token in highlights(of: text, file: file) where NSMaxRange(token.range) <= storage.length {
        storage.addAttribute(.foregroundColor, value: color(of: token.kind), range: token.range)
      }
      storage.endEditing()
    }
    textView.typingAttributes = [.font: font, .foregroundColor: UIColor.label]
    measure()
  }

  private func color(of kind: TokenKind) -> UIColor {
    switch kind {
    case .comment: .secondaryLabel
    case .string: .systemGreen
    case .number: .systemOrange
    case .keyword: .systemPink
    case .name: .systemBlue
    case .heading: .systemIndigo
    }
  }

  private func line(of offset: Int) -> Int {
    var (low, high) = (0, lineStarts.count - 1)
    while low < high {
      let middle = (low + high + 1) / 2
      if lineStarts[middle] <= offset { low = middle } else { high = middle - 1 }
    }
    return low
  }

  /// The characters a block hides: from the end of its first line to the end of its last.
  private func range(of block: Fold) -> NSRange? {
    guard block.last + 1 <= lineStarts.count, block.first + 1 < lineStarts.count else { return nil }
    let from = lineStarts[block.first + 1] - 1
    let to = block.last + 1 < lineStarts.count ? lineStarts[block.last + 1] - 1 : textView.textStorage.length
    return to > from ? NSRange(location: from, length: to - from) : nil
  }

  private func toggleFold(at y: CGFloat) {
    let point = CGPoint(x: textView.textContainerInset.left + 1, y: y + textView.contentOffset.y)
    guard let position = textView.closestPosition(to: point) else { return }
    let line = line(of: textView.offset(from: textView.beginningOfDocument, to: position))
    guard let block = blocks.first(where: { $0.first == line }), let range = range(of: block) else { return }
    if let at = folded.firstIndex(of: range) {
      folded.remove(at: at)
    } else {
      folded.append(range)
      // The cursor does not stay inside what is hidden.
      let cursor = textView.selectedRange.location
      if cursor > range.location && cursor < NSMaxRange(range) { textView.selectedRange = NSRange(location: range.location, length: 0) }
    }
    relayout()
  }

  /// Keeps folds on their text when something before them changes, and opens those that are typed into.
  private func shiftFolds(replacing range: NSRange, with length: Int) {
    let delta = length - range.length
    folded = folded.compactMap { fold in
      if NSMaxRange(range) <= fold.location { return NSRange(location: fold.location + delta, length: fold.length) }
      return range.location >= NSMaxRange(fold) ? fold : nil
    }
  }

  private func relayout() {
    let all = NSRange(location: 0, length: textView.textStorage.length)
    textView.layoutManager.invalidateGlyphs(forCharacterRange: all, changeInLength: 0, actualCharacterRange: nil)
    textView.layoutManager.invalidateLayout(forCharacterRange: all, actualCharacterRange: nil)
    textView.setNeedsDisplay()
    place()
  }

  private func hidden(_ index: Int) -> Bool {
    folded.contains { NSLocationInRange(index, $0) }
  }

  func layoutManager(
    _ manager: NSLayoutManager, shouldGenerateGlyphs glyphs: UnsafePointer<CGGlyph>,
    properties: UnsafePointer<NSLayoutManager.GlyphProperty>, characterIndexes: UnsafePointer<Int>, font: UIFont,
    forGlyphRange range: NSRange
  ) -> Int {
    guard !folded.isEmpty else { return 0 }
    let changed = (0..<range.length).map { hidden(characterIndexes[$0]) ? .null : properties[$0] }
    changed.withUnsafeBufferPointer {
      manager.setGlyphs(glyphs, properties: $0.baseAddress!, characterIndexes: characterIndexes, font: font, forGlyphRange: range)
    }
    return range.length
  }

  func layoutManager(
    _ manager: NSLayoutManager, shouldUse action: NSLayoutManager.ControlCharacterAction, forControlCharacterAt index: Int
  ) -> NSLayoutManager.ControlCharacterAction {
    hidden(index) ? .zeroAdvancement : action
  }

  // MARK: Gutter

  /// Makes room for the widest line number.
  private func measure() {
    let digit = ("0" as NSString).size(withAttributes: [.font: font]).width
    let width = digit * CGFloat(max(2, String(lineStarts.count).count) + 2) + 6
    if textView.textContainerInset.left != width + 2 {
      textView.textContainerInset = UIEdgeInsets(top: 8, left: width + 2, bottom: 8, right: 6)
    }
    gutter.frame = CGRect(x: 0, y: 0, width: width, height: bounds.height)
    place()
  }

  /// Puts each visible line's number beside it.
  private func place() {
    let manager = textView.layoutManager
    let inset = textView.textContainerInset.top
    let visible = CGRect(
      x: 0, y: textView.contentOffset.y - inset, width: textView.textContainer.size.width, height: textView.bounds.height)
    var rows: [GutterView.Row] = []
    let glyphs = manager.glyphRange(forBoundingRect: visible, in: textView.textContainer)
    let string = textView.textStorage.string as NSString
    manager.enumerateLineFragments(forGlyphRange: glyphs) { rect, _, _, fragment, _ in
      let start = manager.characterIndexForGlyph(at: fragment.location)
      // Only the first fragment of a line that wraps has its number.
      guard start == 0 || string.character(at: start - 1) == 10, !self.hidden(start) else { return }
      let line = self.line(of: start)
      let block = self.blocks.first { $0.first == line }.flatMap(self.range(of:))
      rows.append(
        GutterView.Row(
          number: line + 1, y: rect.minY + inset - self.textView.contentOffset.y, height: rect.height,
          fold: block.map { self.folded.contains($0) }))
    }
    gutter.rows = rows
  }

  // MARK: Keys above the keyboard

  private func keys() -> UIView {
    let bar = UIInputView(frame: CGRect(x: 0, y: 0, width: 320, height: 44), inputViewStyle: .keyboard)
    let row = UIStackView()
    row.spacing = 4
    func key(_ title: String?, _ image: String?, _ label: String, _ act: @escaping @MainActor (CodeEditorView) -> Void) {
      var style = UIButton.Configuration.gray()
      style.title = title
      style.image = image.flatMap { UIImage(systemName: $0) }
      let button = UIButton(configuration: style, primaryAction: UIAction { [weak self] _ in self.map(act) })
      button.accessibilityLabel = label
      button.widthAnchor.constraint(greaterThanOrEqualToConstant: 40).isActive = true
      row.addArrangedSubview(button)
    }
    key(nil, "increase.indent", String(localized: "Indent")) { $0.tab() }
    key(nil, "decrease.indent", String(localized: "Outdent")) { $0.shift(outward: true) }
    key(nil, "arrow.uturn.backward", String(localized: "Undo")) { $0.textView.undoManager?.undo() }
    key(nil, "arrow.uturn.forward", String(localized: "Redo")) { $0.textView.undoManager?.redo() }
    key(nil, "magnifyingglass", String(localized: "Find")) { $0.find() }
    for symbol in ["{", "}", "(", ")", "[", "]", "<", ">", "=", ";", ":", "\"", "'", "/", "_", "|"] {
      key(symbol, nil, symbol) { $0.textView.insertText(symbol) }
    }
    key(nil, "keyboard.chevron.compact.down", String(localized: "Hide keyboard")) { _ = $0.textView.resignFirstResponder() }
    let scroll = UIScrollView()
    scroll.showsHorizontalScrollIndicator = false
    for (child, parent) in [(row, scroll as UIView), (scroll, bar)] {
      child.translatesAutoresizingMaskIntoConstraints = false
      parent.addSubview(child)
    }
    NSLayoutConstraint.activate([
      scroll.leadingAnchor.constraint(equalTo: bar.leadingAnchor, constant: 4),
      scroll.trailingAnchor.constraint(equalTo: bar.trailingAnchor, constant: -4),
      scroll.topAnchor.constraint(equalTo: bar.topAnchor, constant: 4),
      scroll.bottomAnchor.constraint(equalTo: bar.bottomAnchor, constant: -4),
      row.leadingAnchor.constraint(equalTo: scroll.contentLayoutGuide.leadingAnchor),
      row.trailingAnchor.constraint(equalTo: scroll.contentLayoutGuide.trailingAnchor),
      row.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor),
      row.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor),
      row.heightAnchor.constraint(equalTo: scroll.frameLayoutGuide.heightAnchor),
    ])
    return bar
  }
}

/// A text view that also takes the Tab and Save keys of a hardware keyboard.
private final class CodeInput: UITextView {
  weak var commands: CodeEditorView?

  override var keyCommands: [UIKeyCommand]? {
    let keys = [
      UIKeyCommand(input: "\t", modifierFlags: [], action: #selector(tabKey)),
      UIKeyCommand(input: "\t", modifierFlags: .shift, action: #selector(backTabKey)),
      UIKeyCommand(title: String(localized: "Save"), action: #selector(saveKey), input: "s", modifierFlags: .command),
    ]
    // Before the system moves the focus with them.
    for key in keys { key.wantsPriorityOverSystemBehavior = true }
    return keys
  }

  @objc private func tabKey() { commands?.tab() }
  @objc private func backTabKey() { commands?.shift(outward: true) }
  @objc private func saveKey() { commands?.saveRequested() }
}

/// The line numbers, with a mark on lines whose block can be folded.
private final class GutterView: UIView {
  struct Row {
    let number: Int
    let y: CGFloat
    let height: CGFloat
    /// Whether the block that starts here is folded; nil where none starts.
    let fold: Bool?
  }

  var rows: [Row] = [] {
    didSet { setNeedsDisplay() }
  }
  var font = UIFont.monospacedSystemFont(ofSize: 12, weight: .regular)
  var tapped: (CGFloat) -> Void = { _ in }

  override init(frame: CGRect) {
    super.init(frame: frame)
    backgroundColor = .secondarySystemBackground
    contentMode = .redraw
    addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(tap)))
    isAccessibilityElement = false
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("Made in code only.") }

  @objc private func tap(_ gesture: UITapGestureRecognizer) {
    tapped(gesture.location(in: self).y)
  }

  override func draw(_ rect: CGRect) {
    let style: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: UIColor.secondaryLabel]
    let digit = ("0" as NSString).size(withAttributes: style).width
    for row in rows {
      let number = String(row.number) as NSString
      number.draw(at: CGPoint(x: bounds.width - number.size(withAttributes: style).width - digit * 1.5, y: row.y), withAttributes: style)
      if let folded = row.fold {
        ((folded ? "▸" : "▾") as NSString).draw(at: CGPoint(x: bounds.width - digit * 1.2, y: row.y), withAttributes: style)
      }
    }
  }
}

/// Shows the editor view of a tab in SwiftUI.
struct CodeText: UIViewRepresentable {
  let view: CodeEditorView
  let text: String
  /// Raised when `text` was replaced by something other than typing.
  let replaced: Int
  let editable: Bool
  let undoable: Bool

  func makeUIView(context: Context) -> UIView { UIView() }

  func updateUIView(_ container: UIView, context: Context) {
    if view.superview !== container {
      container.subviews.forEach { $0.removeFromSuperview() }
      view.frame = container.bounds
      view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
      container.addSubview(view)
    }
    view.isEditable = editable
    view.show(text, undoable: undoable)
  }
}
