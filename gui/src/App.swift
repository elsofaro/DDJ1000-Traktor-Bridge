import AppKit
import SwiftUI
import Foundation

private let appName = "DDJ-1000 Bridge"
private let releaseVersion = "1.1"
private enum Profile: String, CaseIterable, Identifiable {
    case tp3, tp4
    var id: String { rawValue }
    var name: String { self == .tp3 ? "Traktor Pro 3" : "Traktor Pro 4" }
    var supported: String { self == .tp3 ? "3.11.1" : "4.5.0" }
    var flag: String { self == .tp3 ? "--tp3" : "--tp4" }
    var directory: String { self == .tp3 ? "Traktor 3 Pro" : "Traktor 4 Pro" }
    var mappingName: String { self == .tp3 ? "DDJ1000-Traktor3-1.1.tsi" : "DDJ1000-Traktor4-1.1.tsi" }
    var traktorURL: URL { URL(fileURLWithPath: "/Applications/Native Instruments/" + name + "/" + (self == .tp3 ? "Traktor.app" : "Traktor Pro 4.app")) }
}
private enum Job: String {
    case check = "Checking QML", install = "Installing QML", bridge = "Bridge", selfTest = "Offline test"
}
private enum QMLStatus {
    case unknown, ready, needsInstall, unavailable
    var title: String {
        switch self {
        case .unknown: return "Not checked"
        case .ready: return "Installed"
        case .needsInstall: return "Install required"
        case .unavailable: return "Check failed"
        }
    }
    var color: Color {
        switch self {
        case .ready: return .green
        case .needsInstall: return .orange
        case .unavailable: return .red
        case .unknown: return Color.secondary
        }
    }
}
private func bridgeURL() -> URL {
    Bundle.main.resourceURL!.appendingPathComponent("ddj1000-bridge-1.1", isDirectory: false)
}
private func explicitArguments(_ profile: Profile, _ job: Job) -> [String] {
    switch job {
    case .bridge: return [profile.flag]
    case .check: return ["--check-qml", profile.flag]
    case .install: return ["--install-qml-gui", profile.flag]
    case .selfTest: return ["--check", "--offline", profile.flag]
    }
}
private let logLimit = 150_000

private final class BridgeModel: ObservableObject {
    @Published var profile = Profile(rawValue: UserDefaults.standard.string(forKey: "traktorProfile") ?? "") ?? .tp3
    @Published private(set) var qml: QMLStatus = .unknown
    @Published private(set) var job: Job?
    @Published private(set) var listening = false
    @Published private(set) var controllerConnected = false
    @Published private(set) var traktorDataReceived = false
    @Published private(set) var stopping = false
    @Published private(set) var log = "Ready. Choose your version of Traktor, then check the display module.\n"
    @Published private(set) var message = "Select the Traktor version you want to use."
    @Published var confirmInstall = false
    private var child: Process?
    private var channel: Pipe?
    private var token = UUID()
    private var allOutput = ""
    private var partial = ""
    private var requestedStop = false

    var canChangeProfile: Bool { job == nil }
    var running: Bool { job == .bridge && child?.isRunning == true }
    var activityTitle: String {
        if stopping { return "Stopping" }
        if job == .bridge {
            if controllerConnected && traktorDataReceived { return "DDJ connected · Traktor data received" }
            if controllerConnected { return "DDJ connected · awaiting Traktor" }
            if traktorDataReceived { return "Traktor data received · awaiting DDJ" }
            if listening { return "Listening · awaiting devices" }
            return "Starting"
        }
        return job?.rawValue ?? "Stopped"
    }
    var activityColor: Color {
        if job == .bridge && controllerConnected && traktorDataReceived { return .green }
        if job != nil { return .orange }
        return Color.secondary
    }
    var installAllowed: Bool { job == nil }
    var startAllowed: Bool { job == nil && qml == .ready }
    var isInstalling: Bool { job == .install }

    func changeProfile(_ value: Profile) {
        guard canChangeProfile else { return }
        profile = value
        UserDefaults.standard.set(value.rawValue, forKey: "traktorProfile")
        qml = .unknown
        message = "Selected \(value.name). Checking the display module…"
        checkQML()
    }
    func checkQML() { guard job == nil else { return }; launch(.check) }
    func start() { guard startAllowed else { return }; launch(.bridge) }
    func selfTest() { guard job == nil else { return }; launch(.selfTest) }
    func requestInstall() { guard installAllowed else { return }; confirmInstall = true }
    func installQML() { guard installAllowed else { return }; launch(.install) }

    private func append(_ text: String) {
        log += text
        if log.count > logLimit {
            log = "… earlier messages omitted …\n" + String(log.suffix(logLimit))
        }
    }
    private func accept(_ data: Data, token expected: UUID) {
        guard expected == token else { return }
        let text = String(decoding: data, as: UTF8.self)
        append(text)
        if allOutput.count < 150_000 { allOutput += text }
        partial += text
        let lines = partial.split(separator: "\n", omittingEmptySubsequences: false)
        partial = String(lines.last ?? "")
        for line in lines.dropLast() { inspect(String(line)) }
    }
    private func inspect(_ line: String) {
        if job == .bridge {
            if line.contains("listening on http://127.0.0.1:18765") {
                listening = true
                updateLiveMessage()
            }
            if line.contains("HID session accepted") {
                controllerConnected = true
                updateLiveMessage()
            }
            if line.contains("HID session:") && line.contains("retry") {
                controllerConnected = false
                message = "Waiting for DDJ-1000. Check USB, power, and any software using the controller."
            }
            // Deck loaded/status lines are produced by actual HTTP requests from QML.
            // This indicates data has arrived at least once, not a continuous heartbeat.
            if line.hasPrefix("Deck ") && line.contains(": loaded=") {
                traktorDataReceived = true
                updateLiveMessage()
            }
        }
    }
    private func updateLiveMessage() {
        if controllerConnected && traktorDataReceived {
            message = "DDJ connected and Traktor deck data received. Load a track to verify the displays."
        } else if controllerConnected {
            message = "DDJ connected; awaiting Traktor deck data. Open Traktor and ensure D2 is active in Controller Manager."
        } else if traktorDataReceived {
            message = "Traktor deck data received. Connect the DDJ-1000 with USB and power."
        } else {
            message = "Bridge is listening. Open \(profile.name), connect DDJ-1000 and ensure D2 is active."
        }
    }
    private func launch(_ next: Job) {
        guard job == nil else { return }
        let url = bridgeURL()
        guard FileManager.default.isExecutableFile(atPath: url.path) else {
            message = "The embedded bridge is missing or not executable. Reinstall this application."
            if next != .bridge { qml = .unavailable }
            append("\nError: \(message)\n")
            return
        }
        let startID = UUID()
        token = startID
        allOutput = ""; partial = ""; requestedStop = false; stopping = false
        if next == .bridge { listening = false; controllerConnected = false; traktorDataReceived = false }
        let runner = Process()
        let pipe = Pipe()
        runner.executableURL = url
        runner.arguments = explicitArguments(profile, next)
        // No shell interpolation. The child always gets a selected profile.
        runner.standardOutput = pipe
        runner.standardError = pipe
        runner.standardInput = FileHandle.nullDevice
        // Do not change global working directories; the embedded bridge is self-contained.
        runner.currentDirectoryURL = FileManager.default.homeDirectoryForCurrentUser
        child = runner; channel = pipe; job = next
        append("\n[\(profile.name) · \(next.rawValue)]\n")
        message = next == .install ? "The macOS administrator prompt may appear. Do not reopen Traktor until this finishes." : next.rawValue + "…"

        do {
            try runner.run()
            // Read until EOF on a background queue. Output and completion callbacks are
            // submitted in order to the main queue, so no final error lines are lost.
            try? pipe.fileHandleForWriting.close()
            DispatchQueue.global(qos: .utility).async { [weak self] in
                while true {
                    let data = pipe.fileHandleForReading.availableData
                    if data.isEmpty { break }
                    DispatchQueue.main.async { self?.accept(data, token: startID) }
                }
                runner.waitUntilExit()
                let status = runner.terminationStatus
                let signal = runner.terminationReason == .uncaughtSignal
                DispatchQueue.main.async {
                    guard let self = self, self.token == startID else { return }
                    self.finish(next, exit: status, signal: signal)
                }
            }
        }
        catch {
            child = nil; channel = nil; job = nil
            message = "Could not start the embedded bridge: \(error.localizedDescription)"
            if next != .bridge { qml = .unavailable }
            append("\nError: \(message)\n")
        }
    }
    private func finish(_ prior: Job, exit: Int32, signal: Bool) {
        if !partial.isEmpty { inspect(partial); partial = "" }
        channel?.fileHandleForReading.readabilityHandler = nil
        child = nil; channel = nil; job = nil; stopping = false
        if prior == .bridge {
            listening = false; controllerConnected = false; traktorDataReceived = false
            if requestedStop {
                message = "Bridge stopped."
            } else if allOutput.localizedCaseInsensitiveContains("address already in use") || allOutput.localizedCaseInsensitiveContains("os error 48") {
                message = "Port 18765 is already in use. Stop the previous CLI bridge or other app manually, then try Start again."
            } else {
                message = "Bridge exited unexpectedly (\(signal ? "signal" : "code") \(exit)). Read the log and retry."
            }
        } else if prior == .check {
            if exit != 0 { qml = .unavailable; message = "Could not check the module. Inspect the log; verify the installed Traktor version." }
            else if allOutput.localizedCaseInsensitiveContains("already current") || allOutput.localizedCaseInsensitiveContains("QML ready") {
                qml = .ready; message = "Display module is installed. Start the bridge, then ensure the D2 device is active in Traktor."
            } else if allOutput.localizedCaseInsensitiveContains("patch can be prepared") || allOutput.localizedCaseInsensitiveContains("install required") {
                qml = .needsInstall; message = "Install the display module once, with Traktor fully closed."
            } else {
                qml = .unknown; message = "Check completed. Read the log to confirm the module status."
            }
        } else if prior == .install {
            if exit == 0 {
                message = "Installation finished. Verifying the module…"
                append("[Exit \(exit)]\n")
                checkQML()
                return
            }
            qml = .unavailable; message = "Installation did not complete. Close Traktor, check the log and retry."
        } else {
            message = exit == 0 ? "Offline checks passed." : "Offline check failed; inspect the log."
        }
        append("[\(prior.rawValue) finished: \(signal ? "signal" : "exit") \(exit)]\n")
    }

    func stop() {
        guard job == .bridge, let runner = child, runner.isRunning, !stopping else { return }
        requestedStop = true; stopping = true; message = "Stopping the bridge…"
        runner.interrupt() // same graceful signal as Ctrl+C, scoped to this Process.
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.0) { [weak self, weak runner] in
            guard let self = self, let runner = runner, self.child === runner, runner.isRunning else { return }
            runner.terminate() // only this application's child.
        }
    }
    func stopForAppExit() {
        if let runner = child, runner.isRunning {
            if job == .bridge { runner.interrupt(); if runner.isRunning { runner.terminate() } }
            else if job != .install { runner.terminate() }
        }
    }
    func clearLog() { log = "" }
    func copyLog() { NSPasteboard.general.clearContents(); NSPasteboard.general.setString(log, forType: .string) }
    func saveLog() {
        let panel = NSSavePanel(); panel.nameFieldStringValue = "DDJ1000-bridge-\(profile.rawValue).log"
        if panel.runModal() == .OK, let url = panel.url {
            do { try log.write(to: url, atomically: true, encoding: .utf8); message = "Log saved." }
            catch { message = "Could not save log: \(error.localizedDescription)" }
        }
    }
    func openTraktor() {
        if qml != .ready { message = "Install the display module before opening Traktor."; return }
        guard FileManager.default.fileExists(atPath: profile.traktorURL.path) else {
            message = "Traktor not found at its standard location. Verify the installation."
            return
        }
        NSWorkspace.shared.openApplication(at: profile.traktorURL, configuration: NSWorkspace.OpenConfiguration()) { _, error in
            if let error = error { DispatchQueue.main.async { self.message = "Could not open Traktor: \(error.localizedDescription)" } }
        }
    }
    func showMapping() {
        let fm = FileManager.default
        let desktop = fm.homeDirectoryForCurrentUser.appendingPathComponent("Desktop/Bridge Traktor DDJ-1000")
        let besideApp = Bundle.main.bundleURL.deletingLastPathComponent()
        let rootCandidates = [besideApp, besideApp.deletingLastPathComponent(), desktop]
        let candidates = [Bundle.main.resourceURL!.appendingPathComponent(profile.mappingName), besideApp.appendingPathComponent(profile.mappingName)] + rootCandidates.map { $0.appendingPathComponent(profile.directory).appendingPathComponent(profile.mappingName) }
        if let file = candidates.first(where: { fm.fileExists(atPath: $0.path) }) {
            NSWorkspace.shared.activateFileViewerSelecting([file])
            message = "Import this TSI in Traktor Preferences → Import. Assign DDJ-1000 ports to both Native and Beat FX entries."
        } else {
            message = "Locate \(profile.mappingName) in your download, then import it in Traktor Preferences."
            let panel = NSOpenPanel(); panel.title = "Locate the TSI mapping"; panel.allowsMultipleSelection = false
            panel.canChooseDirectories = false; panel.canChooseFiles = true; panel.allowedFileTypes = ["tsi"]
            if panel.runModal() == .OK, let file = panel.url { NSWorkspace.shared.activateFileViewerSelecting([file]) }
        }
    }
}

private struct LogView: NSViewRepresentable {
    let text: String
    func makeNSView(context: Context) -> NSScrollView {
        let textView = NSTextView()
        textView.isEditable = false; textView.isSelectable = true
        textView.isRichText = false
        textView.font = NSFont.monospacedSystemFont(ofSize: 11, weight: .regular)
        textView.textColor = .labelColor; textView.backgroundColor = .textBackgroundColor
        textView.textContainerInset = NSSize(width: 11, height: 9)
        textView.autoresizingMask = [.width]
        textView.isVerticallyResizable = true; textView.isHorizontallyResizable = false
        textView.textContainer?.widthTracksTextView = true
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true; scroll.autohidesScrollers = true; scroll.borderType = .bezelBorder
        scroll.documentView = textView
        return scroll
    }
    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let view = scroll.documentView as? NSTextView, view.string != text else { return }
        let nearBottom = scroll.documentVisibleRect.maxY >= view.bounds.maxY - 30.0
        view.string = text
        if nearBottom { view.scrollToEndOfDocument(nil) }
    }
}
private struct Badge: View {
    let title: String
    let color: Color
    var body: some View {
        HStack(spacing: 7) {
            Circle().fill(color).frame(width: 9, height: 9)
            Text(title).font(.system(size: 12, weight: .semibold))
        }.padding(.horizontal, 10).padding(.vertical, 7).background(Color(NSColor.controlBackgroundColor)).cornerRadius(7)
    }
}
private struct SectionCard<Content: View>: View {
    let title: String
    let content: Content
    init(_ title: String, @ViewBuilder content: () -> Content) { self.title = title; self.content = content() }
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(title.uppercased()).font(.system(size: 10, weight: .semibold)).tracking(1.0).foregroundColor(.secondary)
            content
        }.padding(16).frame(maxWidth: .infinity, alignment: .leading)
         .background(Color(NSColor.controlBackgroundColor)).cornerRadius(10)
    }
}
private struct BridgeView: View {
    @ObservedObject var model: BridgeModel
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(alignment: .center) {
                ZStack {
                    RoundedRectangle(cornerRadius: 13).fill(Color(red: 0.03, green: 0.32, blue: 0.43)).frame(width: 48, height: 48)
                    Image(systemName: "waveform.path").font(.system(size: 27, weight: .medium)).foregroundColor(.white)
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text("DDJ-1000 Bridge").font(.system(size: 26, weight: .bold))
                    Text("Traktor integration • macOS • v1.1").font(.system(size: 12)).foregroundColor(.secondary)
                }
                Spacer()
                Badge(title: model.activityTitle, color: model.activityColor)
            }
            SectionCard("1 / Traktor profile") {
                Picker("Traktor version", selection: Binding(get: { model.profile }, set: { model.changeProfile($0) })) {
                    ForEach(Profile.allCases) { p in Text("\(p.name)  \(p.supported)").tag(p) }
                }.pickerStyle(SegmentedPickerStyle()).disabled(!model.canChangeProfile)
                Text("Choose the installed version. Close Traktor before installing its display module.")
                    .font(.system(size: 11)).foregroundColor(.secondary)
            }
            HStack(alignment: .top, spacing: 12) {
                SectionCard("2 / Display module") {
                    Badge(title: model.qml.title, color: model.qml.color)
                    HStack {
                        Button("Check QML", action: model.checkQML).disabled(!model.canChangeProfile)
                        Button("Install QML…", action: model.requestInstall).disabled(!model.installAllowed)
                    }
                    Text("Install only once or after a Traktor update. Existing QML is backed up.")
                        .font(.system(size: 11)).foregroundColor(.secondary).fixedSize(horizontal: false, vertical: true)
                }
                SectionCard("3 / Start or stop") {
                    HStack(spacing: 10) {
                        Button(action: model.start) {
                            Label("Start bridge", systemImage: "play.fill")
                        }.keyboardShortcut(.defaultAction).disabled(!model.startAllowed)
                        Button(action: model.stop) {
                            Label("Stop", systemImage: "stop.fill")
                        }.disabled(!model.running || model.stopping)
                    }
                    HStack {
                        Button("Open Traktor", action: model.openTraktor).disabled(model.qml != .ready || model.isInstalling)
                        Button("Show mapping", action: model.showMapping)
                    }
                    Text("Open the correct Traktor version after starting the bridge. Import the matching TSI once.")
                        .font(.system(size: 11)).foregroundColor(.secondary).fixedSize(horizontal: false, vertical: true)
                }
            }
            SectionCard("4 / Controller Manager — one-time setup") {
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: "1.circle.fill").foregroundColor(Color.accentColor)
                    Text("Add → Pre-mapped → Traktor Kontrol → D2. If D2 already exists, do not add it again. No physical D2 or MIDI ports are required. Leave X1 unchanged.")
                        .font(.system(size: 12)).fixedSize(horizontal: false, vertical: true)
                }
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: "2.circle.fill").foregroundColor(Color.accentColor)
                    Text("Import the version-matched TSI. For Native V1.1 and Beat FX V1.1, set In-Port and Out-Port to DDJ-1000; disable old DDJ mappings.")
                        .font(.system(size: 12)).fixedSize(horizontal: false, vertical: true)
                }
                Badge(title: model.traktorDataReceived ? "Traktor deck data received" : "No Traktor deck data received yet",
                      color: model.traktorDataReceived ? .green : .secondary)
            }
            HStack(alignment: .center, spacing: 7) {
                Image(systemName: "info.circle").foregroundColor(Color.accentColor)
                Text(model.message).font(.system(size: 12)).lineLimit(2)
                Spacer(minLength: 0)
            }.padding(10).background(Color.accentColor.opacity(0.08)).cornerRadius(7)
            HStack {
                Text("Activity log").font(.system(size: 14, weight: .semibold))
                Spacer()
                Button("Offline test", action: model.selfTest).disabled(!model.canChangeProfile)
                Button("Copy", action: model.copyLog)
                Button("Save…", action: model.saveLog)
                Button("Clear", action: model.clearLog)
            }
            LogView(text: model.log).frame(minHeight: 140)
            Text("Local bridge only • 127.0.0.1:18765 • Close this window to stop the bridge.")
                .font(.system(size: 10)).foregroundColor(.secondary)
        }.padding(22).frame(minWidth: 760, minHeight: 700)
        .alert(isPresented: $model.confirmInstall) {
            Alert(title: Text("Install display module?"),
                  message: Text("Quit \(model.profile.name) completely. This updates its D2.qml after making a verified backup. A macOS administrator prompt may appear."),
                  primaryButton: .default(Text("Install"), action: model.installQML),
                  secondaryButton: .cancel())
        }
    }
}
private final class AppDelegate: NSObject, NSApplicationDelegate {
    private let model = BridgeModel()
    private var window: NSWindow?
    func applicationDidFinishLaunching(_ notification: Notification) {
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 850, height: 780),
                           styleMask: [.titled, .closable, .miniaturizable, .resizable],
                           backing: .buffered, defer: false)
        win.title = "\(appName) \(releaseVersion)"
        win.contentView = NSHostingView(rootView: BridgeView(model: model))
        win.minSize = NSSize(width: 760, height: 710); win.center()
        win.makeKeyAndOrderFront(nil); window = win
        NSApplication.shared.activate(ignoringOtherApps: true)
        model.checkQML()
    }
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        if model.isInstalling {
            let alert = NSAlert(); alert.messageText = "QML installation is in progress"
            alert.informativeText = "Wait until the installer has finished before quitting."
            alert.runModal()
            window?.makeKeyAndOrderFront(nil)
            return .terminateCancel
        }
        return .terminateNow
    }
    func applicationWillTerminate(_ notification: Notification) { model.stopForAppExit() }
}

// Offline self-test enters the same embedded executable using the same profile/args
// without opening the GUI, touching Traktor, or requiring a controller.
if CommandLine.arguments.contains("--self-test") {
    let file = bridgeURL()
    guard FileManager.default.isExecutableFile(atPath: file.path) else {
        fputs("Embedded bridge not found or executable\n", stderr); exit(2)
    }
    for p in Profile.allCases {
        let process = Process(); process.executableURL = file
        process.arguments = explicitArguments(p, .selfTest)
        process.standardOutput = FileHandle.standardOutput
        process.standardError = FileHandle.standardError
        process.standardInput = FileHandle.nullDevice
        do {
            try process.run(); process.waitUntilExit()
            guard process.terminationStatus == 0 else { exit(process.terminationStatus) }
        } catch { fputs("\(error)\n", stderr); exit(3) }
    }
    print("GUI bundle self-test passed for both Traktor profiles.")
    exit(0)
}

let app = NSApplication.shared
private let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
let mainMenu = NSMenu()
let appMenuItem = NSMenuItem(); mainMenu.addItem(appMenuItem)
let appMenu = NSMenu()
appMenu.addItem(withTitle: "Quit \(appName)", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
appMenuItem.submenu = appMenu
app.mainMenu = mainMenu
app.run()
