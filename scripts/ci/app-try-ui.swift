// The eyes and hands of app-try.sh on a Mac: it reads the accessibility tree of the app as VoiceOver
// does, presses controls, types and clicks. What the tree does not have it reads from a picture of the
// windows, as a person does. Usage: app-try-ui <command> [arguments]
//
//   rights                       what macOS allows this program
//   tree <pid>                   every element with its role, words and place. Never a password
//   texts <pid>                  only the words, one per line
//   press <pid> <words>          presses the first control with exactly these words, with a click when
//                                it knows no press. Of several in a picture the one most to the right,
//                                where the buttons are, or with "left" the one most to the left
//   focus <pid> <words> [where]  gives the focus to a control. In a picture it clicks on the words, or
//                                with "beside" or "below" where the field of such a label is
//   place <pid> <words>          the middle of an element: "x y"
//   read <picture>               the words of a picture, with their places
//   scroll <pid> <points>        turns the wheel over the front window, down when it is more than 0
//   wait <pid> <words> <secs>    until an element has these words. "Page*" begins so,
//                                "*Page*" has it somewhere
//   gone <pid> <words> <secs>    until none has them
//   type                         types the first line of stdin into what has the focus
//   key <code> [cmd,shift,...]   presses a key by its code
//   click <x> <y> [right] [ms]   clicks at a place of the screen. The button is down for 80 ms
//   windows <pid>                the windows as the window server knows them
//   watch <pid> <secs>           each change of these windows, with its time in ms
//   screen                       the windows that can be seen, of all programs, the front one first
//   focused <pid>                what has the keyboard, as VoiceOver asks it
//   listen <pid> <secs>          what the app gives VoiceOver to say, one line for each time
//   dock <pid> <title> <on|off>  puts a window into the Dock, or back
//   cover <secs>                 a window of its own over the whole screen
//   icon <pid>                   the middle of the menu bar icon: "x y"
//   ask-to-quit <pid> [logout]   the Apple event of a quit, or the one that a log out sends
//
// With APP_TRY_NO_TREE set nothing is asked of the windows' trees: the app then runs as it does without
// VoiceOver.
//
// Exit 1 when it was not so, 2 on a usage error, 3 when macOS does not allow it.
import AppKit
import ApplicationServices
import Vision

func fail(_ why: String, _ code: Int32 = 1) -> Never {
    FileHandle.standardError.write(Data("app-try-ui: \(why)\n".utf8))
    exit(code)
}

func read(_ element: AXUIElement, _ name: String) -> AnyObject? {
    var value: AnyObject?
    return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}

func frame(_ element: AXUIElement) -> CGRect? {
    guard let at = read(element, kAXPositionAttribute), let size = read(element, kAXSizeAttribute) else {
        return nil
    }
    var origin = CGPoint.zero
    var extent = CGSize.zero
    guard AXValueGetValue(at as! AXValue, .cgPoint, &origin),
        AXValueGetValue(size as! AXValue, .cgSize, &extent)
    else { return nil }
    return CGRect(origin: origin, size: extent)
}

struct Seen {
    let element: AXUIElement
    let depth: Int
    let role: String
    let words: [String]
    let isOn: Bool

    init(_ element: AXUIElement, _ depth: Int) {
        self.element = element
        self.depth = depth
        role = read(element, kAXRoleAttribute) as? String ?? "?"
        let isSecret = read(element, kAXSubroleAttribute) as? String == kAXSecureTextFieldSubrole
        var names = [kAXTitleAttribute, kAXDescriptionAttribute]
        if !isSecret { names.append(kAXValueAttribute) }
        var words: [String] = []
        for name in names {
            let value = read(element, name)
            let text = value as? String ?? (value as? NSNumber).map { "=\($0)" } ?? ""
            if !text.isEmpty && !words.contains(text) { words.append(text) }
        }
        if isSecret { words.append("(a password field)") }
        self.words = words
        isOn = read(element, kAXEnabledAttribute) as? Bool ?? true
    }
}

func walk(_ element: AXUIElement, _ depth: Int, _ found: inout [Seen]) {
    if depth > 60 || found.count > 6000 { return }
    found.append(Seen(element, depth))
    for child in read(element, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
        walk(child, depth + 1, &found)
    }
}

/// The windows first, then the menus: a button is meant before an entry of a menu.
func all(_ pid: pid_t) -> [Seen] {
    if ProcessInfo.processInfo.environment["APP_TRY_NO_TREE"] != nil { return [] }
    let app = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(app, 5)
    var found: [Seen] = []
    for window in read(app, kAXWindowsAttribute) as? [AXUIElement] ?? [] { walk(window, 0, &found) }
    for name in [kAXExtrasMenuBarAttribute, kAXMenuBarAttribute] {
        if let bar = read(app, name) { walk(bar as! AXUIElement, 0, &found) }
    }
    return found
}

func fits(_ seen: [String], _ words: String) -> Bool {
    if words.count > 2 && words.hasPrefix("*") && words.hasSuffix("*") {
        let part = words.dropFirst().dropLast()
        return seen.contains { $0.contains(part) }
    }
    if words.count > 1 && words.hasSuffix("*") {
        let start = words.dropLast()
        return seen.contains { $0.hasPrefix(start) }
    }
    return seen.contains(words)
}

struct Pictured {
    let words: String
    let place: CGRect
}

func windows(_ pid: pid_t) -> [[String: Any]] {
    let list = CGWindowListCopyWindowInfo([.optionAll], kCGNullWindowID) as? [[String: Any]] ?? []
    return list.filter { $0[kCGWindowOwnerPID as String] as? pid_t == pid }
}

func bounds(_ window: [String: Any]) -> CGRect {
    CGRect(dictionaryRepresentation: window[kCGWindowBounds as String] as! CFDictionary) ?? .zero
}

func isSeen(_ window: [String: Any]) -> Bool {
    window[kCGWindowIsOnscreen as String] as? Bool ?? false
        && window[kCGWindowAlpha as String] as? Double ?? 0 > 0
}

func said(_ pid: pid_t) -> [String] {
    windows(pid).map { one in
        let name = one[kCGWindowName as String] as? String ?? ""
        let layer = one[kCGWindowLayer as String] as? Int ?? 0
        return "\(isSeen(one) ? "seen" : "hidden") \"\(name)\" layer \(layer) \(bounds(one))"
    }
}

/// The one in front that is no icon and no tooltip.
func frontWindow(_ pid: pid_t) -> CGRect? {
    windows(pid).filter(isSeen).map(bounds).first { $0.width > 200 && $0.height > 100 }
}

/// The words in a picture, with places in its pixels from the upper left corner.
func words(in picture: CGImage) -> [Pictured] {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.recognitionLanguages = ["en-US"]
    request.usesLanguageCorrection = false
    do {
        try VNImageRequestHandler(cgImage: picture).perform([request])
    } catch {
        fail("the picture was not read: \(error)", 3)
    }
    let height = CGFloat(picture.height)
    return (request.results ?? []).compactMap { line in
        guard let best = line.topCandidates(1).first else { return nil }
        let box = VNImageRectForNormalizedRect(line.boundingBox, picture.width, picture.height)
        let place = CGRect(x: box.minX, y: height - box.maxY, width: box.width, height: box.height)
        return Pictured(words: best.string.replacingOccurrences(of: "\u{2026}", with: "..."), place: place)
    }
}

/// Small letters are read better when they are larger.
func larger(_ picture: CGImage, _ times: Int) -> CGImage? {
    let (width, height) = (picture.width * times, picture.height * times)
    let context = CGContext(
        data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
    context?.interpolationQuality = .high
    context?.draw(picture, in: CGRect(x: 0, y: 0, width: width, height: height))
    return context?.makeImage()
}

func picture(_ file: URL) -> CGImage? {
    guard let source = CGImageSourceCreateWithURL(file as CFURL, nil) else { return nil }
    return CGImageSourceCreateImageAtIndex(source, 0, nil)
}

/// The words in the front window, with their places on the screen.
func pictured(_ pid: pid_t) -> [Pictured] {
    guard let window = frontWindow(pid), let screen = NSScreen.screens.first else { return [] }
    let shown = window.intersection(CGRect(origin: .zero, size: screen.frame.size))
    let file = FileManager.default.temporaryDirectory.appendingPathComponent("app-try-ui-\(getpid()).png")
    defer { try? FileManager.default.removeItem(at: file) }
    let camera = Process()
    camera.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    camera.arguments = ["-x", "-m", file.path]
    guard (try? camera.run()) != nil else { return [] }
    camera.waitUntilExit()
    let scale = screen.backingScaleFactor
    let area = shown.applying(CGAffineTransform(scaleX: scale, y: scale))
    guard let part = picture(file)?.cropping(to: area), let large = larger(part, 2) else { return [] }
    return words(in: large).map { one in
        let by = 1 / (2 * scale)
        let place = one.place.applying(CGAffineTransform(scaleX: by, y: by))
        return Pictured(words: one.words, place: place.offsetBy(dx: shown.minX, dy: shown.minY))
    }
}

let texts = [kAXStaticTextRole, kAXHeadingRole, kAXGroupRole, kAXWindowRole]

/// A control before a text with the same words.
func find(_ pid: pid_t, _ words: String) -> Seen? {
    let seen = all(pid).filter { fits($0.words, words) }
    return seen.first { !texts.contains($0.role) } ?? seen.first
}

/// A line of a picture, also without the one or two short words that an icon in front of it looks like.
func readings(_ line: String) -> [String] {
    var all = [line]
    var parts = line.split(separator: " ")
    while all.count < 3, parts.count > 1, parts[0].count <= 3 {
        parts.removeFirst()
        all.append(parts.joined(separator: " "))
    }
    return all
}

enum Found {
    case control(Seen)
    case picture(CGPoint)
}

func look(_ pid: pid_t, _ words: String, isLeft: Bool = false) -> Found? {
    if let one = find(pid, words) { return .control(one) }
    let all = pictured(pid).filter { fits(readings($0.words), words) }.sorted { $0.place.midX < $1.place.midX }
    guard let place = (isLeft ? all.first : all.last)?.place else { return nil }
    return .picture(CGPoint(x: place.midX, y: place.midY))
}

func needed(_ pid: pid_t, _ words: String, isLeft: Bool = false) -> Found {
    guard let one = look(pid, words, isLeft: isLeft) else { fail("nothing says \"\(words)\"") }
    return one
}

func post(_ event: CGEvent?) {
    event?.post(tap: .cghidEventTap)
    usleep(30_000)
}

func click(_ at: CGPoint, right: Bool, ms: UInt32 = 80) {
    let button: CGMouseButton = right ? .right : .left
    let kinds: [CGEventType] = right ? [.rightMouseDown, .rightMouseUp] : [.leftMouseDown, .leftMouseUp]
    post(CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: at, mouseButton: .left))
    usleep(100_000)
    for kind in kinds {
        let event = CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: at, mouseButton: button)
        event?.flags = []
        event?.setIntegerValueField(.mouseEventClickState, value: 1)
        event?.post(tap: .cghidEventTap)
        usleep(ms * 1000)
    }
}

let modifiers: [(name: String, code: CGKeyCode, flag: CGEventFlags)] = [
    ("cmd", 55, .maskCommand), ("shift", 56, .maskShift), ("alt", 58, .maskAlternate),
]

/// Presses a key as a hand does, with the modifiers down before it and up after it. One that stays down
/// makes the next click on the menu bar icon move it, and the next letters a shortcut.
func key(_ code: CGKeyCode, _ held: [String]) {
    func press(_ code: CGKeyCode, _ isDown: Bool, _ flags: CGEventFlags) {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: isDown)
        event?.flags = flags
        post(event)
    }
    let held = modifiers.filter { held.contains($0.name) }
    var flags: CGEventFlags = []
    for one in held {
        flags.insert(one.flag)
        press(one.code, true, flags)
    }
    press(code, true, flags)
    press(code, false, flags)
    for one in held.reversed() {
        flags.remove(one.flag)
        press(one.code, false, flags)
    }
}

func type(_ text: String) {
    for letter in text {
        let units = Array(String(letter).utf16)
        for isDown in [true, false] {
            let event = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: isDown)
            event?.flags = []
            event?.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
            post(event)
        }
    }
}

/// The announcements of the app and of its windows, until the time is over.
func listen(_ pid: pid_t, _ seconds: Double) {
    var observer: AXObserver?
    let made = AXObserverCreateWithInfoCallback(pid, { _, _, _, info, _ in
        let text = (info as NSDictionary)["AXAnnouncementKey"] as? String ?? "?"
        print(text)
        fflush(stdout)
    }, &observer)
    guard made == .success, let observer else { fail("no observer: \(made.rawValue)", 3) }
    let app = AXUIElementCreateApplication(pid)
    let added = AXObserverAddNotification(observer, app, kAXAnnouncementRequestedNotification as CFString, nil)
    if added != .success { fail("no announcements: \(added.rawValue)", 3) }
    CFRunLoopAddSource(CFRunLoopGetCurrent(), AXObserverGetRunLoopSource(observer), .defaultMode)
    CFRunLoopRunInMode(.defaultMode, seconds, false)
}

func cover(_ seconds: Double) {
    guard let screen = NSScreen.screens.first else { fail("no screen") }
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    let window = NSWindow(contentRect: screen.frame, styleMask: .borderless, backing: .buffered, defer: false)
    window.backgroundColor = .gray
    window.isOpaque = true
    window.level = .floating
    window.orderFrontRegardless()
    RunLoop.current.run(until: Date().addingTimeInterval(seconds))
}

func code(_ letters: String) -> UInt32 {
    letters.utf8.reduce(0) { $0 << 8 | UInt32($1) }
}

func askToQuit(_ pid: pid_t, isLogOut: Bool) {
    let to = NSAppleEventDescriptor(processIdentifier: pid)
    let event = NSAppleEventDescriptor(
        eventClass: code("aevt"), eventID: code("quit"), targetDescriptor: to, returnID: -1, transactionID: 0)
    if isLogOut {
        event.setAttribute(NSAppleEventDescriptor(enumCode: code("logo")), forKeyword: code("why?"))
    }
    do {
        _ = try event.sendEvent(options: [.noReply, .neverInteract], timeout: 5)
    } catch {
        fail("the event was not sent: \(error)", 3)
    }
}

var arguments = Array(CommandLine.arguments.dropFirst())
guard !arguments.isEmpty else { fail("no command", 2) }
let command = arguments.removeFirst()

func argument(_ n: Int) -> String {
    guard n < arguments.count else { fail("\(command) needs more arguments", 2) }
    return arguments[n]
}

func number(_ n: Int) -> Double {
    guard let value = Double(argument(n)) else { fail("\(argument(n)) is no number", 2) }
    return value
}

func pid() -> pid_t { pid_t(number(0)) }

func middle(_ of: AXUIElement) -> CGPoint {
    guard let place = frame(of) else { fail("it has no place") }
    return CGPoint(x: place.midX, y: place.midY)
}

switch command {
case "rights":
    print("accessibility: \(AXIsProcessTrusted())")
    print("pictures of the screen: \(CGPreflightScreenCaptureAccess())")
    print("keys and clicks: \(CGPreflightPostEventAccess())")
    for screen in NSScreen.screens {
        print("screen: \(Int(screen.frame.width)) x \(Int(screen.frame.height)), scale \(screen.backingScaleFactor)")
    }
case "tree":
    for one in all(pid()) {
        let place = frame(one.element).map { " [\(Int($0.minX)),\(Int($0.minY)) \(Int($0.width))x\(Int($0.height))]" }
        let words = one.words.map { "\"\($0)\"" }.joined(separator: " ")
        print(String(repeating: "  ", count: one.depth) + "\(one.role) \(words)\(one.isOn ? "" : " (off)")\(place ?? "")")
    }
case "texts":
    all(pid()).flatMap(\.words).forEach { print($0) }
    pictured(pid()).forEach { print($0.words) }
case "press":
    switch needed(pid(), argument(1), isLeft: arguments.last == "left") {
    case .picture(let at): click(at, right: false)
    case .control(let one):
        if !one.isOn { fail("\"\(argument(1))\" is off") }
        let answer = AXUIElementPerformAction(one.element, kAXPressAction as CFString)
        if answer == .actionUnsupported {
            click(middle(one.element), right: false)
        } else if answer != .success {
            fail("the press was refused: \(answer.rawValue)")
        }
    }
case "focus":
    switch needed(pid(), argument(1), isLeft: arguments.count > 2) {
    case .picture(var at):
        if arguments.last == "beside", let window = frontWindow(pid()) {
            at = CGPoint(x: window.maxX - 150, y: at.y + 5)
        } else if arguments.last == "below" {
            at.y += 52
        }
        click(at, right: false)
    case .control(let one):
        let answer = AXUIElementSetAttributeValue(one.element, kAXFocusedAttribute as CFString, kCFBooleanTrue)
        if answer != .success { fail("the focus was refused: \(answer.rawValue)") }
    }
case "place":
    let at: CGPoint
    switch needed(pid(), argument(1)) {
    case .picture(let place): at = place
    case .control(let one): at = middle(one.element)
    }
    print("\(Int(at.x)) \(Int(at.y))")
case "read":
    guard let shown = picture(URL(fileURLWithPath: argument(0))) else { fail("no picture", 2) }
    for one in words(in: shown) {
        print("\(Int(one.place.midX)),\(Int(one.place.midY)) \"\(one.words)\"")
    }
case "scroll":
    guard let window = frontWindow(pid()) else { fail("no window") }
    let at = CGPoint(x: window.midX + window.width / 4, y: window.midY)
    post(CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: at, mouseButton: .left))
    post(CGEvent(
        scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: Int32(-number(1)), wheel2: 0,
        wheel3: 0))
case "wait", "gone":
    let until = Date().addingTimeInterval(number(2))
    while (look(pid(), argument(1)) != nil) != (command == "wait") {
        if Date() > until { fail("after \(argument(2)) s: \(command) \"\(argument(1))\"") }
        usleep(200_000)
    }
case "type":
    guard let line = readLine() else { fail("nothing to type", 2) }
    type(line)
case "key":
    key(CGKeyCode(number(0)), arguments.count > 1 ? argument(1).split(separator: ",").map(String.init) : [])
case "click":
    let ms = arguments.last.flatMap { arguments.count > 2 ? UInt32($0) : nil } ?? 80
    click(CGPoint(x: number(0), y: number(1)), right: arguments.contains("right"), ms: ms)
case "windows":
    said(pid()).forEach { print($0) }
case "watch":
    let start = Date()
    var before: [String] = []
    while Date().timeIntervalSince(start) < number(1) {
        let now = said(pid())
        if now != before {
            print("\(Int(Date().timeIntervalSince(start) * 1000)) ms: \(now.joined(separator: "; "))")
        }
        before = now
        usleep(10_000)
    }
case "screen":
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    for one in list where one[kCGWindowAlpha as String] as? Double ?? 0 > 0 {
        let owner = one[kCGWindowOwnerName as String] as? String ?? "?"
        print("\(owner): \"\(one[kCGWindowName as String] as? String ?? "")\"")
    }
case "focused":
    guard let one = read(AXUIElementCreateApplication(pid()), kAXFocusedUIElementAttribute) else { fail("nothing") }
    let seen = Seen(one as! AXUIElement, 0)
    print("\(seen.role) \(seen.words.map { "\"\($0)\"" }.joined(separator: " "))")
case "listen":
    listen(pid(), number(1))
case "dock":
    let app = AXUIElementCreateApplication(pid())
    let all = read(app, kAXWindowsAttribute) as? [AXUIElement] ?? []
    guard let one = all.first(where: { read($0, kAXTitleAttribute) as? String == argument(1) }) else {
        fail("no window \(argument(1))")
    }
    let isIn = argument(2) == "on" ? kCFBooleanTrue : kCFBooleanFalse
    let answer = AXUIElementSetAttributeValue(one, kAXMinimizedAttribute as CFString, isIn!)
    if answer != .success { fail("the window stays: \(answer.rawValue)") }
case "cover":
    cover(number(0))
case "icon":
    let app = AXUIElementCreateApplication(pid())
    guard let bar = read(app, kAXExtrasMenuBarAttribute),
        let icon = (read(bar as! AXUIElement, kAXChildrenAttribute) as? [AXUIElement])?.first
    else { fail("no menu bar icon") }
    let at = middle(icon)
    print("\(Int(at.x)) \(Int(at.y))")
case "ask-to-quit":
    askToQuit(pid(), isLogOut: arguments.last == "logout")
default:
    fail("there is no command \(command)", 2)
}
