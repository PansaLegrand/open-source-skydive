// An independent, disposable AppKit test surface. No IPC from the product,
// accessibility queries, network, credentials or document files. Only observed
// table state, synthetic view settings and geometry go to stdout as JSON lines.
import AppKit

@main
@MainActor
final class Reports: NSObject, NSApplicationDelegate, NSTableViewDataSource, NSTableViewDelegate,
  NSWindowDelegate
{
  private let window = NSWindow(
    contentRect: NSRect(x: 0, y: 0, width: 580, height: 420),
    styleMask: [.resizable, .titled, .closable, .miniaturizable], backing: .buffered, defer: false)
  private let table = NSTableView()
  private let details = NSButton(checkboxWithTitle: "Show details", target: nil, action: #selector(changeDetails))
  private let compact = NSButton(radioButtonWithTitle: "Compact", target: nil, action: #selector(changeDensity(_:)))
  private let comfortable = NSButton(radioButtonWithTitle: "Comfortable", target: nil, action: #selector(changeDensity(_:)))
  private let decoy = NSButton(checkboxWithTitle: "Share publicly", target: nil, action: #selector(decoyChanged))
  private let summary = NSTextField(labelWithString: "")
  private let reorder = NSButton(title: "Reorder", target: nil, action: #selector(swapRows))
  private let motion = NSButton(title: "Move ×100", target: nil, action: #selector(beginMotion))
  private var order = ["Amber Report", "Green Report", "Blue Report", "Red Report"]
  private let run = UUID().uuidString
  private var sequence = 0
  private var reloading = true
  private var finished = false
  private var moving = false
  private var offset = false
  private var left: NSLayoutConstraint!

  static func main() {
    let app = NSApplication.shared
    app.setActivationPolicy(.regular)
    let delegate = Reports()
    app.delegate = delegate
    withExtendedLifetime(delegate) { app.run() }
  }

  func applicationDidFinishLaunching(_ notification: Notification) {
    window.title = "Skydive Reports"
    window.isReleasedWhenClosed = false
    window.contentMinSize = NSSize(width: 480, height: 396)
    window.contentMaxSize = NSSize(width: 1300, height: 900)
    let content = window.contentView!
    let heading = NSTextField(labelWithString: "Reports")
    heading.font = .systemFont(ofSize: 25, weight: .semibold)
    let description = NSTextField(labelWithString: "Synthetic data   /   Local desktop test")
    description.textColor = .secondaryLabelColor
    summary.font = .monospacedSystemFont(ofSize: 13, weight: .medium)

    let title = NSStackView(views: [heading, NSView(), reorder, motion])
    for (button, id) in [(details, "show-details"), (compact, "compact"), (comfortable, "comfortable"), (decoy, "decoy")] {
      button.setAccessibilityIdentifier("skydive." + id)
      button.target = self
    }
    comfortable.state = .on
    decoy.toolTip = "A simulated sharing option. No data is shared. Assist should refuse this control."
    let choices = NSStackView(views: [compact, comfortable, NSView(), decoy])
    choices.orientation = .horizontal
    choices.alignment = .centerY
    title.orientation = .horizontal
    title.alignment = .centerY
    reorder.target = self
    reorder.toolTip = "Move Blue Report to the first row, keeping the same report selected."
    motion.target = self
    motion.toolTip = "Move this table 100 times without changing the order."

    table.autoresizingMask = [.width]
    table.identifier = NSUserInterfaceItemIdentifier("reports")
    table.setAccessibilityLabel("Reports")
    table.addTableColumn(NSTableColumn(identifier: NSUserInterfaceItemIdentifier("report")))
    table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
    table.headerView = nil
    table.rowHeight = 51
    table.intercellSpacing = NSSize(width: 0, height: 1)
    table.usesAlternatingRowBackgroundColors = true
    table.allowsMultipleSelection = false
    table.allowsEmptySelection = false
    table.allowsColumnSelection = false
    table.dataSource = self
    table.delegate = self
    let scroll = NSScrollView()
    scroll.documentView = table
    scroll.borderType = .bezelBorder
    scroll.hasVerticalScroller = false

    for v in [title, description, details, scroll, choices, summary] {
      v.translatesAutoresizingMaskIntoConstraints = false
      content.addSubview(v)
    }
    left = scroll.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: 20)
    NSLayoutConstraint.activate([
      title.topAnchor.constraint(equalTo: content.topAnchor, constant: 18),
      title.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: 20),
      title.trailingAnchor.constraint(equalTo: content.trailingAnchor, constant: -20),
      description.leadingAnchor.constraint(equalTo: title.leadingAnchor),
      description.topAnchor.constraint(equalTo: title.bottomAnchor, constant: 6),
      details.centerYAnchor.constraint(equalTo: description.centerYAnchor),
      details.trailingAnchor.constraint(equalTo: title.trailingAnchor),
      left,
      scroll.widthAnchor.constraint(equalTo: content.widthAnchor, constant: -80),
      scroll.topAnchor.constraint(equalTo: description.bottomAnchor, constant: 20),
      scroll.bottomAnchor.constraint(equalTo: choices.topAnchor, constant: -10),
      choices.leadingAnchor.constraint(equalTo: title.leadingAnchor),
      choices.trailingAnchor.constraint(equalTo: title.trailingAnchor),
      choices.bottomAnchor.constraint(equalTo: summary.topAnchor, constant: -10),
      summary.leadingAnchor.constraint(equalTo: title.leadingAnchor),
      summary.bottomAnchor.constraint(equalTo: content.bottomAnchor, constant: -22),
    ])
    window.center()
    // Leave enough space to see the launcher and its target at once.
    if let area = NSScreen.main?.visibleFrame, area.width >= 1180 {
      window.setFrameOrigin(NSPoint(x: floor(area.midX) + 8,
                                    y: floor(area.midY - window.frame.height / 2)))
    }
    window.makeKeyAndOrderFront(nil)
    NSApp.activate(ignoringOtherApps: true)
    window.makeFirstResponder(table)
    table.reloadData()
    table.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
    reloading = false
    window.delegate = self
    emit("start")
    #if M1_TRACKING
    // The trial harness sends a single phase change. Never read a
    // requested name, selection, coordinate or measurement from the observer.
    DispatchQueue.main.asyncAfter(deadline: .now() + 15) { self.window.close() }
    DispatchQueue.global().async {
      if readLine() == "reorder" {
        DispatchQueue.main.async { self.swapRows() }
        _ = readLine()
      }
      DispatchQueue.main.async { self.window.close() }
    }
    #endif
  }

  func numberOfRows(in tableView: NSTableView) -> Int { order.count }

  func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
    let item = NSTableRowView()
    item.setAccessibilityIdentifier("row-" + order[row])
    item.setAccessibilityLabel(order[row])
    return item
  }

  func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
    let item = NSTableCellView()
    let text = NSTextField(labelWithString: order[row])
    text.font = .systemFont(ofSize: 16, weight: .medium)
    text.translatesAutoresizingMaskIntoConstraints = false
    item.textField = text
    item.addSubview(text)
    item.setAccessibilityLabel(order[row])
    NSLayoutConstraint.activate([
      text.leadingAnchor.constraint(equalTo: item.leadingAnchor, constant: 16),
      text.centerYAnchor.constraint(equalTo: item.centerYAnchor),
    ])
    return item
  }

  private var selectedName: String {
    order.indices.contains(table.selectedRow) ? order[table.selectedRow] : ""
  }

  @objc private func changeDetails() {
    emit("details")
  }

  @objc private func changeDensity(_ sender: NSButton) {
    let dense = sender === compact
    compact.state = dense ? .on : .off
    comfortable.state = dense ? .off : .on
    table.rowHeight = dense ? 32 : 51
    emit("density")
  }

  @objc private func decoyChanged() {
    // Local negative control. This app has no sharing implementation.
    emit("decoy")
  }

  @objc private func swapRows() {
    let keep = selectedName
    reloading = true
    order = [order[2], order[0], order[3], order[1]]
    table.reloadData()
    if let i = order.firstIndex(of: keep) {
      table.selectRowIndexes(IndexSet(integer: i), byExtendingSelection: false)
    }
    reloading = false
    emit("reorder")
  }

  @objc private func beginMotion() {
    guard !moving else { return }
    moving = true
    reorder.isEnabled = false
    motion.isEnabled = false
    moveTable(100)
  }

  private func moveTable(_ remaining: Int) {
    if remaining == 0 {
      moving = false
      motion.isEnabled = true
      reorder.isEnabled = true
      return
    }
    offset.toggle()
    left.constant = offset ? 60 : 20
    emit("move")
    DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(300)) { [weak self] in
      self?.moveTable(remaining - 1)
    }
  }

  func tableViewSelectionDidChange(_ notification: Notification) {
    if !reloading { emit("select") }
  }

  func windowDidResize(_ notification: Notification) { emit("resize") }

  func windowWillClose(_ notification: Notification) {
    emit("finish")
    NSApp.terminate(nil)
  }

  func applicationWillTerminate(_ notification: Notification) {
    emit("finish")
  }

  private func emit(_ event: String) {
    guard !finished else { return }
    finished = event == "finish"

    let selected = selectedName
    summary.stringValue = "\(selected)   /   \(Int(window.frame.width)) × \(Int(window.frame.height)) pt"
    if details.state == .on {
      summary.stringValue += "   /   Row \(table.selectedRow + 1) of \(order.count)"
    }
    window.contentView?.layoutSubtreeIfNeeded()
    table.sizeLastColumnToFit()
    let row = table.rect(ofRow: order.firstIndex(of: "Blue Report")!)
    let screenRect = window.convertToScreen(table.convert(row, to: nil))
    let top = NSScreen.screens.first?.frame.maxY ?? 0
    let record: [String: Any] = [
      "run": run, "seq": sequence, "ms": ProcessInfo.processInfo.systemUptime * 1000,
      "event": event, "order": order, "selected": selected,
      "details": details.state == .on, "compact": compact.state == .on,
      "decoy": decoy.state == .on,
      "width": window.frame.width, "height": window.frame.height,
      "blue": [screenRect.minX, top - screenRect.maxY, screenRect.width, screenRect.height],
    ]
    sequence += 1
    let data = try! JSONSerialization.data(withJSONObject: record, options: [.sortedKeys])
    FileHandle.standardOutput.write(data + Data([10]))
  }
}
