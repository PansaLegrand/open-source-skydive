// A small control surface, separate from the focusable Tauri composer and
// click-through ink. No capture, key monitoring, model or desktop actions.
import AppKit
import Carbon.HIToolbox

public typealias SkydivePanelAction = @convention(c) (Int32) -> Void
public typealias SkydivePanelApproval = @convention(c) (UInt64) -> Void
private enum Action: Int32 { case type = 1, voice, stop, settings, quit }
private enum Phase: Int32 {
  case idle, working, listening, question, finished, hidden, stopping

  var cancellable: Bool {
    switch self {
    case .working, .listening, .question, .stopping: return true
    default: return false
    }
  }

  var label: String {
    switch self {
    case .working: return "Working"
    case .listening: return "Listening"
    case .question: return "Check request"
    case .finished: return "View result"
    case .stopping: return "Stopping"
    default: return "Skydive"
    }
  }
}

private let mint = NSColor(srgbRed: 0.71, green: 0.96, blue: 0.86, alpha: 1)
private let ink = NSColor(srgbRed: 0.06, green: 0.18, blue: 0.21, alpha: 1)

private final class FloatingPanel: NSPanel {
  override var canBecomeKey: Bool { false }
  override var canBecomeMain: Bool { false }
}

private final class Pill: NSView {
  var hover: ((Bool) -> Void)?
  var capsule = false
  private var tracker: NSTrackingArea?

  override func updateTrackingAreas() {
    super.updateTrackingAreas()
    // inVisibleRect follows the changing hit area. Recreating the tracker on
    // every resize can spuriously collapse the controls beneath the cursor.
    guard tracker == nil else { return }
    let area = NSTrackingArea(
      rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect],
      owner: self, userInfo: nil)
    addTrackingArea(area)
    tracker = area
  }

  override func mouseEntered(with event: NSEvent) { hover?(true) }
  override func mouseExited(with event: NSEvent) { hover?(false) }
  override func draw(_ dirtyRect: NSRect) {
    NSColor.clear.setFill()
    bounds.fill(using: .copy)
    guard capsule else { return }
    let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 1, dy: 1), xRadius: 22, yRadius: 22)
    ink.setFill()
    path.fill()
    mint.withAlphaComponent(0.55).setStroke()
    path.stroke()
  }
}

private class PanelButton: NSButton {
  enum Glyph { case mark, microphone, mute, more, use, stop, dismiss }
  var glyph: Glyph = .mark { didSet { needsDisplay = true } }

  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
  override var isFlipped: Bool { true }
  override func draw(_ dirtyRect: NSRect) {
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    let offset = NSAffineTransform()
    offset.translateX(by: bounds.midX, yBy: bounds.midY)
    offset.concat()
    if isHighlighted {
      NSColor.white.withAlphaComponent(0.2).setFill()
      NSBezierPath(ovalIn: NSRect(x: -18, y: -18, width: 36, height: 36)).fill()
    }
    let path = NSBezierPath()
    path.lineWidth = 2
    path.lineCapStyle = .round
    mint.setFill()
    mint.setStroke()
    switch glyph {
    case .mark:
      let disk = NSBezierPath(ovalIn: NSRect(x: -19, y: -19, width: 38, height: 38))
      ink.setFill()
      disk.fill()
      disk.lineWidth = isHighlighted ? 3 : 1.5
      disk.stroke()
      mint.setFill()
      path.move(to: NSPoint(x: -12, y: -3))
      path.curve(to: NSPoint(x: 11, y: -8),
                 controlPoint1: NSPoint(x: -7, y: -10), controlPoint2: NSPoint(x: 1, y: -12))
      path.line(to: NSPoint(x: 5, y: 6))
      path.line(to: NSPoint(x: -2, y: 12))
      path.line(to: NSPoint(x: -2, y: 3))
      path.line(to: NSPoint(x: 6, y: -5))
      path.line(to: NSPoint(x: -5, y: 0))
      path.fill()
    case .more:
      for x in [-8, 0, 8] {
        NSBezierPath(ovalIn: NSRect(x: x - 2, y: -2, width: 4, height: 4)).fill()
      }
    case .microphone, .mute:
      path.appendRoundedRect(NSRect(x: -3.5, y: -10, width: 7, height: 13), xRadius: 3.5, yRadius: 3.5)
      path.move(to: NSPoint(x: 7.5, y: -1))
      path.appendArc(withCenter: NSPoint(x: 0, y: -1), radius: 7.5, startAngle: 0, endAngle: 180)
      path.move(to: NSPoint(x: 0, y: 7))
      path.line(to: NSPoint(x: 0, y: 11))
      if glyph == .mute {
        path.move(to: NSPoint(x: -10, y: -10))
        path.line(to: NSPoint(x: 10, y: 10))
      }
      path.stroke()
    case .use:
      if isHighlighted { NSColor.white.setFill() }
      NSBezierPath(roundedRect: NSRect(x: -27, y: -17, width: 54, height: 34),
                   xRadius: 17, yRadius: 17).fill()
      ("Use" as NSString).draw(at: NSPoint(x: -12, y: -8),
        withAttributes: [.font: NSFont.systemFont(ofSize: 13, weight: .semibold), .foregroundColor: ink])
    case .stop:
      NSColor(srgbRed: 1, green: 0.93, blue: 0.89, alpha: 1).setFill()
      NSBezierPath(roundedRect: NSRect(x: -36, y: -17, width: 72, height: 34),
                   xRadius: 17, yRadius: 17).fill()
      let red = NSColor(srgbRed: 0.49, green: 0.19, blue: 0.15, alpha: 1)
      red.setFill()
      NSBezierPath(roundedRect: NSRect(x: -24, y: -5, width: 10, height: 10),
                   xRadius: 2, yRadius: 2).fill()
      ("Stop" as NSString).draw(at: NSPoint(x: -8, y: -8),
        withAttributes: [.font: NSFont.systemFont(ofSize: 13, weight: .semibold), .foregroundColor: red])
    case .dismiss:
      path.move(to: NSPoint(x: -5, y: -5))
      path.line(to: NSPoint(x: 5, y: 5))
      path.move(to: NSPoint(x: -5, y: 5))
      path.line(to: NSPoint(x: 5, y: -5))
      path.stroke()
    }
  }
}

private final class UseButton: PanelButton {
  private(set) var token: UInt64 = 0
  private var latest: UInt64 = 0
  private var pressed: UInt64 = 0

  func suggest(_ next: UInt64) {
    guard next != token else { return }
    pressed = 0
    isHighlighted = false
    // Rust issues strictly increasing identifiers. A delayed refresh must
    // never restore a consumed or withdrawn suggestion.
    token = next > latest ? next : 0
    latest = max(latest, next)
    isHidden = token == 0
    if isHidden { setAccessibilityHelp(nil) }
  }

  // Avoid a nested tracking loop. AppKit can deliver replacements, Stop
  // and withdrawals while the mouse is held down.
  override func mouseDown(with event: NSEvent) {
    pressed = token
    isHighlighted = pressed != 0
  }

  private func contains(_ event: NSEvent) -> Bool {
    event.window === window && bounds.contains(convert(event.locationInWindow, from: nil))
  }

  override func mouseDragged(with event: NSEvent) {
    isHighlighted = pressed != 0 && contains(event)
  }

  override func mouseUp(with event: NSEvent) {
    let captured = pressed
    pressed = 0
    isHighlighted = false
    guard captured != 0, captured == token, contains(event) else { return }
    sendAction(action, to: target)
  }
}

// Carbon delivers only the registered combination. Do not install an event
// tap, intercept arbitrary keys, or request input monitoring to wake Skydive.
private let shortcutID = EventHotKeyID(signature: 0x534B5944, id: 1)
private func hotKeyHandler(
  _ next: EventHandlerCallRef?, _ event: EventRef?, _ data: UnsafeMutableRawPointer?
) -> OSStatus {
  guard let event, Thread.isMainThread else { return OSStatus(eventNotHandledErr) }
  var id = EventHotKeyID()
  guard GetEventParameter(event, EventParamName(kEventParamDirectObject),
    EventParamType(typeEventHotKeyID), nil, MemoryLayout<EventHotKeyID>.size, nil, &id) == noErr,
    id.signature == shortcutID.signature, id.id == shortcutID.id
  else { return OSStatus(eventNotHandledErr) }
  let pressed = GetEventKind(event) == UInt32(kEventHotKeyPressed)
  MainActor.assumeIsolated { Surface.current?.shortcut(pressed: pressed) }
  return noErr
}

@MainActor private final class Surface: NSObject {
  static var current: Surface?
  private let panel = FloatingPanel(contentRect: NSRect(x: 0, y: 0, width: 44, height: 44),
    styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
  var visible: Bool { panel.isVisible }
  private let pill = Pill()
  private let mark = PanelButton()
  private let more = PanelButton()
  private let mic = PanelButton()
  private let use = UseButton()
  private let stop = PanelButton()
  private let closeButton = PanelButton()
  private let title = NSTextField(labelWithString: "")
  private let detail = NSTextField(labelWithString: "")
  private let event: SkydivePanelAction
  private let approve: SkydivePanelApproval
  private var phase: Phase = .idle
  private var expanded = false
  private var display: NSNumber?
  private var anchor = 0
  private var registration: EventHotKeyRef?
  private var handler: EventHandlerRef?
  private var keyDown = false

  init(action: @escaping SkydivePanelAction, approval: @escaping SkydivePanelApproval) {
    event = action
    approve = approval
    super.init()
    panel.isFloatingPanel = true
    panel.level = .floating
    panel.isReleasedWhenClosed = false
    panel.hidesOnDeactivate = false
    panel.becomesKeyOnlyIfNeeded = true
    panel.canHide = false
    panel.collectionBehavior = [.canJoinAllSpaces, .stationary, .ignoresCycle, .fullScreenAuxiliary]
    // Idle art has no user content. Hide task details from capture while active.
    panel.sharingType = .readOnly
    panel.backgroundColor = .clear
    panel.isOpaque = false
    panel.animationBehavior = .none
    panel.hasShadow = true
    panel.title = "Open Source Skydive"
    panel.contentView = pill
    pill.hover = { [weak self] inside in self?.showTools(inside) }
    pill.setAccessibilityLabel("Open Source Skydive")
    button(mark, .mark, "Open request field", #selector(compose))
    button(more, .more, "Skydive menu", #selector(menu))
    button(mic, .microphone, "Start hands-free listening", #selector(voice))
    button(use, .use, "Use the suggested window for this request", #selector(useNow))
    button(stop, .stop, "Stop task and sharing", #selector(stopNow))
    stop.sendAction(on: .leftMouseDown)
    button(closeButton, .dismiss, "Dismiss result", #selector(dismiss))
    for field in [title, detail] {
      field.isSelectable = false
      field.addGestureRecognizer(NSClickGestureRecognizer(target: self, action: #selector(compose)))
      field.font = field === title ? .systemFont(ofSize: 15, weight: .semibold) : .systemFont(ofSize: 12)
      field.textColor = field === title ? .white : mint
      field.lineBreakMode = .byWordWrapping
      field.usesSingleLineMode = false
      field.maximumNumberOfLines = 0
      field.cell?.wraps = true
      pill.addSubview(field)
    }

    let center = NotificationCenter.default
    center.addObserver(self, selector: #selector(reflow),
                       name: NSApplication.didChangeScreenParametersNotification, object: nil)
    let workspace = NSWorkspace.shared.notificationCenter
    workspace.addObserver(self, selector: #selector(reflow),
                          name: NSWorkspace.activeSpaceDidChangeNotification, object: nil)
    for notification in [NSWorkspace.willSleepNotification, NSWorkspace.sessionDidResignActiveNotification] {
      workspace.addObserver(self, selector: #selector(lostDesktop), name: notification, object: nil)
    }
    if !CommandLine.arguments.contains("--smoke-test") { registerShortcut() }
    let suffix = registration == nil ? "" : " (⌘⇧Space)"
    mark.toolTip = "Click to type. Use the microphone to listen\(suffix). Right-click for settings."
    mark.setAccessibilityHelp(mark.toolTip)
    mark.setAccessibilityCustomActions([
      NSAccessibilityCustomAction(name: "Toggle hands-free listening") { [weak self] in
        self?.voice()
        return true
      },
      NSAccessibilityCustomAction(name: "Open Skydive settings") { [weak self] in
        self?.settings()
        return true
      },
    ])
  }

  private func button(_ item: PanelButton, _ glyph: PanelButton.Glyph, _ name: String, _ sel: Selector) {
    item.glyph = glyph
    item.title = ""
    item.isBordered = false
    item.refusesFirstResponder = true
    item.setAccessibilityLabel(name)
    item.toolTip = name
    item.target = self
    item.action = sel
    pill.addSubview(item)
  }

  private func registerShortcut() {
    var types = [kEventHotKeyPressed, kEventHotKeyReleased].map {
      EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32($0))
    }
    let target = GetApplicationEventTarget()
    guard InstallEventHandler(target, hotKeyHandler, 2, &types, nil, &handler) == noErr else { return }
    if RegisterEventHotKey(UInt32(kVK_Space), UInt32(cmdKey | shiftKey),
                            shortcutID, target, 0, &registration) != noErr {
      if let handler { RemoveEventHandler(handler) }
      handler = nil
      registration = nil
    }
  }

  func shortcut(pressed: Bool) {
    let wasDown = keyDown
    keyDown = pressed
    if pressed && !wasDown {
      if phase == .idle {
        display = nil
        expanded = false
        reflow()
      }
      voice()
    }
  }

  @objc private func compose() {
    use.suggest(0)
    event(Action.type.rawValue)
  }
  @objc private func voice() {
    use.suggest(0)
    if phase != .stopping { event(Action.voice.rawValue) }
  }
  @objc private func useNow() {
    let token = use.token
    guard token != 0, phase == .listening, panel.isVisible, Surface.current === self else { return }
    use.suggest(0)
    approve(token)
  }
  @objc private func stopNow() {
    use.suggest(0)
    event(Action.stop.rawValue)
  }
  @objc private func settings() { event(Action.settings.rawValue) }
  @objc private func quit() { event(Action.quit.rawValue) }
  @objc private func dismiss() { update(.idle, "", "") }
  @objc private func lostDesktop() {
    keyDown = false
    if phase.cancellable { stopNow() }
  }

  @objc private func menu() {
    pill.menu?.popUp(positioning: nil, at: NSPoint(x: 0, y: -2), in: pill)
  }

  private func buildMenu() -> NSMenu {
    let items = NSMenu()
    func add(_ text: String, _ sel: Selector, _ tag: Int = 0) {
      let item = items.addItem(withTitle: text, action: sel, keyEquivalent: "")
      item.target = self
      item.tag = tag
    }
    if phase.cancellable { add("Stop", #selector(stopNow)) }
    add("Type a request", #selector(compose))
    if phase != .stopping {
      add(phase == .listening ? "Mute microphone" : "Use voice", #selector(voice))
    }
    add("Settings…", #selector(settings))
    items.addItem(.separator())
    add("Move to top left", #selector(move(_:)), -1)
    add("Move to top center", #selector(move(_:)), 0)
    add("Move to top right", #selector(move(_:)), 1)
    if NSScreen.screens.count > 1 { add("Move to next display", #selector(nextDisplay)) }
    items.addItem(.separator())
    add("Quit Open Source Skydive", #selector(quit))
    return items
  }

  @objc private func nextDisplay() {
    let screens = NSScreen.screens
    guard let active = screen(), let index = screens.firstIndex(of: active) else { return }
    display = screens[(index + 1) % screens.count]
      .deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber
    expanded = false
    reflow()
  }

  @objc private func move(_ sender: NSMenuItem) {
    anchor = sender.tag
    expanded = false
    reflow()
  }

  private func showTools(_ inside: Bool) {
    guard phase == .idle, expanded != inside else { return }
    expanded = inside
    reflow()
  }

  func update(_ newPhase: Phase, _ status: String, _ scope: String, _ token: UInt64 = 0) {
    let changed = phase != newPhase
    let previous = use.token
    use.suggest(newPhase == .listening ? token : 0)
    phase = newPhase
    panel.sharingType = newPhase == .idle ? .readOnly : .none
    if changed { expanded = false }
    title.stringValue = status.isEmpty ? phase.label : status
    detail.stringValue = scope
    let suggested = use.token != 0 && previous != use.token
    if suggested { use.setAccessibilityHelp("\(title.stringValue). \(scope)") }
    if changed || pill.menu == nil {
      pill.menu?.cancelTracking()
      pill.menu = buildMenu()
    }
    reflow()
    if (changed || suggested) && phase != .hidden && phase != .idle {
      NSAccessibility.post(element: panel, notification: .announcementRequested, userInfo: [
        .announcement: [title.stringValue, scope, suggested ? "Use the suggested window?" : ""]
          .filter { !$0.isEmpty }.joined(separator: ". "),
        .priority: NSAccessibilityPriorityLevel.medium.rawValue,
      ])
    }
  }

  private func screen() -> NSScreen? {
    let screens = NSScreen.screens
    let number = NSDeviceDescriptionKey("NSScreenNumber")
    if let display, let current = screens.first(where: {
      ($0.deviceDescription[number] as? NSNumber) == display
    }) { return current }
    let point = NSEvent.mouseLocation
    let active = screens.first { $0.frame.contains(point) } ?? NSScreen.main ?? screens.first
    display = active?.deviceDescription[number] as? NSNumber
    return active
  }

  @objc func reflow() {
    guard phase != .hidden else { panel.orderOut(nil); return }
    guard let screen = screen() else {
      if phase.cancellable { stopNow() }
      panel.orderOut(nil)
      return
    }

    var frame = screen.visibleFrame
    if #available(macOS 12.0, *) {
      // Cover neither menu bar nor camera housing, even with an auto-hidden menu.
      let safe = screen.safeAreaInsets
      let full = screen.frame
      frame = frame.intersection(NSRect(
        x: full.minX + safe.left, y: full.minY + safe.bottom,
        width: full.width - safe.left - safe.right, height: full.height - safe.top - safe.bottom))
    }
    let idle = phase == .idle
    let listening = phase == .listening
    let micVisible = (idle && expanded) || listening
    let trailing: CGFloat = phase.cancellable ? 82 : 44
    let useWidth: CGFloat = use.token == 0 ? 0 : 62
    let fixed: CGFloat = 60 + (listening ? 44 : 0) + useWidth + trailing
    let available = min(frame.width - fixed - 16, 260)
    guard frame.width >= 150, frame.height >= 70, idle || available >= 68 else {
      if phase.cancellable { stopNow() }
      panel.orderOut(nil)
      return
    }

    let longest = max(title.intrinsicContentSize.width, detail.intrinsicContentSize.width)
    let textWidth = idle ? 0 : min(available, max(110, ceil(longest) + 5))
    func measured(_ field: NSTextField) -> CGFloat {
      if field.stringValue.isEmpty || idle { return 0 }
      let bounds = NSRect(x: 0, y: 0, width: textWidth, height: 500)
      return ceil(field.cell?.cellSize(forBounds: bounds).height ?? 20)
    }
    let first = measured(title)
    let second = measured(detail)
    let contentHeight = first + second + (second == 0 ? 0 : 2)
    let width = idle ? (expanded ? 132 : 44) : textWidth + fixed
    let height = idle ? 44 : max(52, contentHeight + 16)
    guard height <= frame.height - 8 else {
      if phase.cancellable { stopNow() }
      panel.orderOut(nil)
      return
    }
    // Keep the idle symbol stationary when adjacent controls appear.
    let offset = idle && !expanded ? 44.0 : 0.0
    let x = anchor == 0 ? frame.midX - width/2
      : anchor < 0 ? frame.minX + 8 + offset : frame.maxX - width - 8 - offset
    let target = NSRect(x: floor(x), y: floor(frame.maxY - height - 6),
                        width: width, height: height)
    if panel.frame != target { panel.setFrame(target, display: false, animate: false) }
    let row = floor((height-44)/2)
    pill.capsule = !idle || expanded
    mark.frame = NSRect(x: idle ? (expanded ? 44 : 0) : 4, y: row, width: 44, height: 44)
    more.frame = NSRect(x: 0, y: row, width: 44, height: 44)
    more.isHidden = !idle || !expanded
    mic.glyph = listening ? .mute : .microphone
    let voiceHint = listening ? "Mute microphone" :
      "Speak to Skydive. The configured model can receive final words, date, platform, app names and default browser and run routine tasks. Audio stays local."
    mic.setAccessibilityLabel(voiceHint)
    mic.toolTip = voiceHint
      + (registration == nil ? "" : " (⌘⇧Space)")
    mic.frame = NSRect(x: idle ? 88 : width-trailing-44, y: row, width: 44, height: 44)
    mic.isHidden = !micVisible
    use.frame = NSRect(x: mic.frame.minX-useWidth, y: row, width: useWidth, height: 44)
    use.isHidden = use.token == 0
    stop.frame = NSRect(x: width-trailing, y: row, width: trailing, height: 44)
    stop.isHidden = !phase.cancellable
    closeButton.frame = NSRect(x: width-46, y: row, width: 44, height: 44)
    closeButton.isHidden = phase != .finished
    title.isHidden = idle
    detail.isHidden = idle || second == 0
    let base = floor((height-contentHeight)/2)
    title.frame = NSRect(x: 52, y: base+contentHeight-first, width: textWidth, height: first)
    detail.frame = NSRect(x: 52, y: base, width: textWidth, height: second)
    pill.needsDisplay = true
    panel.invalidateShadow()
    if !panel.isVisible { panel.orderFrontRegardless() }
  }

  func close() {
    use.suggest(0)
    if let registration { UnregisterEventHotKey(registration) }
    if let handler { RemoveEventHandler(handler) }
    NotificationCenter.default.removeObserver(self)
    NSWorkspace.shared.notificationCenter.removeObserver(self)
    pill.menu?.cancelTracking()
    panel.orderOut(nil)
    panel.close()
  }
}

@_cdecl("skydive_panel_start")
public func skydivePanelStart(_ action: @escaping SkydivePanelAction,
                              _ approval: @escaping SkydivePanelApproval) -> Bool {
  guard Thread.isMainThread else { return false }
  return MainActor.assumeIsolated {
    guard Surface.current == nil, !NSScreen.screens.isEmpty else { return false }
    let surface = Surface(action: action, approval: approval)
    Surface.current = surface
    surface.update(.idle, "", "")
    guard surface.visible else {
      surface.close()
      Surface.current = nil
      return false
    }
    return true
  }
}

// Bridge receives trusted, compact UI strings only. Copy bytes before returning
// to Rust; never keep a borrowed C string in an asynchronous closure.
private func panelText(_ pointer: UnsafePointer<CChar>?) -> String {
  guard let pointer, let text = String(validatingUTF8: pointer) else { return "" }
  return String(text.prefix(96)).split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
}

@_cdecl("skydive_panel_update")
public func skydivePanelUpdate(_ state: Int32, _ status: UnsafePointer<CChar>?,
                               _ scope: UnsafePointer<CChar>?, _ token: UInt64) {
  guard let phase = Phase(rawValue: state) else { return }
  let label = panelText(status)
  let secondary = panelText(scope)
  DispatchQueue.main.async { Surface.current?.update(phase, label, secondary, token) }
}

@_cdecl("skydive_panel_close")
public func skydivePanelClose() {
  DispatchQueue.main.async {
    Surface.current?.close()
    Surface.current = nil
  }
}

// Perform the key-window check and orderOut on the same AppKit turn. A
// delayed callback must never hide a newer window or activate another app.
@_cdecl("skydive_yield_composer")
public func skydiveYieldComposer(_ expected: UnsafeMutableRawPointer) -> Bool {
  func yieldOnMain() -> Bool {
    guard let key = NSApp.keyWindow, NSApp.isActive, key.isVisible,
          Unmanaged.passUnretained(key).toOpaque() == expected,
          skydiveForegroundPid() == ProcessInfo.processInfo.processIdentifier,
          NSApp.modalWindow == nil, key.attachedSheet == nil else { return false }
    key.orderOut(nil)
    if NSApp.isActive && skydiveForegroundPid() == ProcessInfo.processInfo.processIdentifier {
      // A nonactivating panel can stay visible while AppKit returns focus.
      // Do not hide a separate document or practice window that became key.
      guard NSApp.keyWindow == nil || NSApp.keyWindow === key else { return false }
      NSApp.hide(nil)
      if NSApp.isHidden { NSApp.unhideWithoutActivation() }
    }
    return !key.isVisible
  }
  return Thread.isMainThread ? yieldOnMain() : DispatchQueue.main.sync(execute: yieldOnMain)
}

// A single small pointer move at the end of a confirmation can settle before
// the composer yields. Never discount a key, click, drag, scroll or tablet.
@_cdecl("skydive_motion_count")
public func skydiveMotionCount() -> UInt32 {
  CGEventSource.counterForEventType(.combinedSessionState, eventType: .mouseMoved)
}

@_cdecl("skydive_only_motion")
public func skydiveOnlyMotion(_ seconds: Double) -> Bool {
  let discrete: [CGEventType] = [.keyDown, .keyUp, .flagsChanged, .scrollWheel,
    .leftMouseDown, .leftMouseUp, .leftMouseDragged, .rightMouseDown, .rightMouseUp,
    .rightMouseDragged, .otherMouseDown, .otherMouseUp, .otherMouseDragged,
    .tabletPointer, .tabletProximity]
  return CGPreflightListenEventAccess() && discrete.allSatisfy {
    CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: $0) >= seconds
  }
}

// One point-in-time foreground check. Includes Skydive's own PID when the
// composer is active. No activation, permission request or window enumeration.
@_cdecl("skydive_foreground_pid")
public func skydiveForegroundPid() -> Int32 {
  autoreleasepool {
    guard let app = NSWorkspace.shared.frontmostApplication,
          !app.isTerminated, app.processIdentifier > 0 else { return 0 }
    return app.processIdentifier
  }
}

// Resolve the user's OS default HTTPS browser bundle path without launching it.
@_cdecl("skydive_default_browser_path")
public func skydiveDefaultBrowserPath(
  _ buffer: UnsafeMutablePointer<UInt8>?,
  _ capacity: Int
) -> Int {
  autoreleasepool {
    guard let buffer, capacity > 0,
          let probe = URL(string: "https://example.com"),
          let bundle = NSWorkspace.shared.urlForApplication(toOpen: probe)
    else { return 0 }
    let bytes = Array(bundle.path.utf8)
    guard !bytes.isEmpty, bytes.count <= capacity else { return 0 }
    buffer.initialize(from: bytes, count: bytes.count)
    return bytes.count
  }
}
