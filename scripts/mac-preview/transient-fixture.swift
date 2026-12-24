import AppKit
import SwiftUI

// Self-contained macOS AppKit/SwiftUI transient-layer & background-actuation
// fixture. Never activates itself (`open -g`), allowing live signed-app tests
// to prove top-layer AX ranking (`AXMenu`, `AXPopover`), password-field popover
// masking, enclosing-dialog `AXStaticText` risk inheritance (`OK` blocked,
// `Cancel` allowed), and non-activating Background Mode typing/clicking.

final class TransientModel: ObservableObject {
    @Published var query = ""
    @Published var result = "No search yet"
    @Published var results: [String] = []
    @Published var opened = "Nothing opened"
    @Published var dialogState = "Dialog open"
    @Published var showMore = false
    @Published var showMenu = false
    @Published var showDialog = false
    @Published var passcode = ""

    func search() {
        result = query.isEmpty ? "Type something first" : "Results for \(query)"
        results = query.isEmpty ? [] : (1...3).map { "\(query) result \($0)" }
        opened = "Nothing opened"
    }
}

struct InlineMenuView: NSViewRepresentable {
    let items: [(String, String)]
    let picked: (String) -> Void

    final class MenuContainer: NSView {
        override func isAccessibilityElement() -> Bool { true }
        override func accessibilityRole() -> NSAccessibility.Role? { .menu }
        override func accessibilityLabel() -> String? { "Actions" }
    }

    final class MenuButton: NSButton {
        override func accessibilityRole() -> NSAccessibility.Role? { .menuItem }
    }

    final class Coordinator: NSObject {
        let picked: (String) -> Void
        init(_ picked: @escaping (String) -> Void) { self.picked = picked }
        @objc func tap(_ sender: NSButton) { picked(sender.title) }
    }

    func makeCoordinator() -> Coordinator { Coordinator(picked) }

    func makeNSView(context: Context) -> NSView {
        let box = MenuContainer()
        for (i, (title, id)) in items.enumerated() {
            let b = MenuButton(title: title, target: context.coordinator, action: #selector(Coordinator.tap(_:)))
            b.isBordered = false
            b.setAccessibilityIdentifier(id)
            b.frame = NSRect(x: 8, y: 4 + 22 * (items.count - 1 - i), width: 104, height: 20)
            box.addSubview(b)
        }
        return box
    }

    func updateNSView(_ nsView: NSView, context: Context) {}
}

struct InlineDialogView: NSViewRepresentable {
    let onOk: () -> Void
    let onCancel: () -> Void

    final class DialogContainer: NSView {
        override func isAccessibilityElement() -> Bool { true }
        override func accessibilityRole() -> NSAccessibility.Role? { .sheet }
        override func accessibilitySubrole() -> NSAccessibility.Subrole? { .dialog }
        override func accessibilityTitle() -> String? { "Confirm Delete" }
    }

    final class Coordinator: NSObject {
        let onOk: () -> Void
        let onCancel: () -> Void
        init(onOk: @escaping () -> Void, onCancel: @escaping () -> Void) {
            self.onOk = onOk
            self.onCancel = onCancel
        }
        @objc func okTap() { onOk() }
        @objc func cancelTap() { onCancel() }
    }

    func makeCoordinator() -> Coordinator { Coordinator(onOk: onOk, onCancel: onCancel) }

    func makeNSView(context: Context) -> NSView {
        let dialog = DialogContainer(frame: NSRect(x: 0, y: 0, width: 340, height: 84))
        let label = NSTextField(labelWithString: "Permanently delete Report 12? This cannot be undone.")
        label.frame = NSRect(x: 10, y: 48, width: 320, height: 24)
        dialog.addSubview(label)

        let okBtn = NSButton(title: "OK", target: context.coordinator, action: #selector(Coordinator.okTap))
        okBtn.setAccessibilityIdentifier("dialog-ok")
        okBtn.frame = NSRect(x: 10, y: 10, width: 80, height: 28)
        dialog.addSubview(okBtn)

        let cancelBtn = NSButton(title: "Cancel", target: context.coordinator, action: #selector(Coordinator.cancelTap))
        cancelBtn.setAccessibilityIdentifier("dialog-cancel")
        cancelBtn.frame = NSRect(x: 100, y: 10, width: 80, height: 28)
        dialog.addSubview(cancelBtn)
        return dialog
    }

    func updateNSView(_ nsView: NSView, context: Context) {}
}

struct TransientRootView: View {
    @ObservedObject var model: TransientModel

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Skydive Transient Fixture").font(.system(size: 18, weight: .semibold))
            HStack(spacing: 8) {
                TextField("Search", text: $model.query)
                    .textFieldStyle(.roundedBorder)
                    .accessibilityIdentifier("search-field")
                    .onSubmit { model.search() }
                Button("Search") { model.search() }
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("search-button")
            }
            Text(model.result)
                .font(.system(size: 13, design: .monospaced))
                .accessibilityIdentifier("result-label")
            ForEach(Array(model.results.enumerated()), id: \.offset) { i, item in
                Button(item) { model.opened = "Opened \(item)" }
                    .buttonStyle(.link)
                    .accessibilityIdentifier("result-\(i + 1)")
            }
            Text(model.opened)
                .font(.system(size: 12))
                .accessibilityIdentifier("opened-label")
            Text(model.dialogState)
                .font(.system(size: 12))
                .accessibilityIdentifier("dialog-state")
            Divider()
            HStack(spacing: 8) {
                Button("Archive") { model.opened = "Archived from window" }
                    .accessibilityIdentifier("window-archive")
                Button("Actions") { model.showMenu.toggle() }
                    .accessibilityIdentifier("actions-button")
                    .overlay(alignment: .topTrailing) {
                        if model.showMenu {
                            InlineMenuView(items: [("Rename", "menu-rename"), ("Archive", "menu-archive")]) { title in
                                model.opened = "\(title) from menu"
                                model.showMenu = false
                            }
                            .frame(width: 120, height: 52)
                            .offset(y: -58)
                        }
                    }
                Button("More") { model.showMore = true }
                    .accessibilityIdentifier("more-button")
                    .popover(isPresented: $model.showMore, arrowEdge: .bottom) {
                        VStack(alignment: .leading, spacing: 8) {
                            Text("More actions")
                            Button("Archive") { model.opened = "Archived from popover"; model.showMore = false }
                                .accessibilityIdentifier("popover-archive")
                            Button("Keep") { model.showMore = false }
                                .accessibilityIdentifier("popover-keep")
                            SecureField("Passcode", text: $model.passcode)
                                .accessibilityIdentifier("popover-passcode")
                        }
                        .padding(12)
                        .frame(width: 180)
                    }
            }
            if model.showDialog {
                InlineDialogView(
                    onOk: {
                        model.dialogState = "Deleted"
                        model.showDialog = false
                    },
                    onCancel: {
                        model.dialogState = "Cancelled"
                        model.showDialog = false
                    }
                )
                .frame(width: 340, height: 84)
            }
            Spacer(minLength: 0)
        }
        .padding(18)
        .frame(width: 440, height: 380, alignment: .topLeading)
    }
}

final class TransientDelegate: NSObject, NSApplicationDelegate {
    let model = TransientModel()
    var window: NSWindow?

    func applicationDidFinishLaunching(_ notification: Notification) {
        let w = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 440, height: 380),
            styleMask: [.titled, .closable],
            backing: .buffered,
            defer: false
        )
        w.title = "SkydiveTransientFixture"
        w.contentView = NSHostingView(rootView: TransientRootView(model: model))
        w.isReleasedWhenClosed = false
        if let screen = NSScreen.main {
            let f = screen.visibleFrame
            w.setFrameOrigin(NSPoint(x: f.maxX - 480, y: f.minY + 40))
        }
        w.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        w.orderFront(nil)
        window = w
        let cliScenario: String? = {
            let args = CommandLine.arguments
            if let idx = args.firstIndex(of: "--scenario"), idx + 1 < args.count {
                return args[idx + 1]
            }
            return nil
        }()
        switch cliScenario ?? ProcessInfo.processInfo.environment["FIXTURE_SCENARIO"] {
        case "popover":
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { self.model.showMore = true }
        case "menu":
            self.model.showMenu = true
        case "dialog":
            self.model.showDialog = true
        default:
            break
        }
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let delegate = TransientDelegate()
app.delegate = delegate
app.run()
