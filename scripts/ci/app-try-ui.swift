// The eyes and hands of app-try.sh on a Mac: it reads the accessibility tree of the app as VoiceOver
// does, presses controls, types and clicks. Usage: app-try-ui <command> [arguments]
//
//   rights                       what macOS allows this program
//   tree <pid>                   every element with its role, words and place. Never a password
//   texts <pid>                  only the words, one per line
//   press <pid> <words>          presses the first control with exactly these words, with a click when
//                                it knows no press
//   focus <pid> <words>          gives the focus to a control
//   place <pid> <words>          the middle of an element: "x y"
//   wait <pid> <words> <secs>    until an element has these words. "Page*" begins so,
//                                "*Page*" has it somewhere
//   gone <pid> <words> <secs>    until none has them
//   type                         types the first line of stdin into what has the focus
//   key <code> [cmd,shift,...]   presses a key by its code
//   click <x> <y> [right]        clicks at a place of the screen
//   windows <pid>                the windows as the window server knows them
//   screen                       the windows that can be seen, of all programs, the front one first
//   icon <pid>                   the middle of the menu bar icon: "x y"
//   ask-to-quit <pid> [logout]   the Apple event of a quit, or the one that a log out sends
//
// Exit 1 when it was not so, 2 on a usage error, 3 when macOS does not allow it.
import AppKit
import ApplicationServices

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
    let app = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(app, 5)
    var found: [Seen] = []
    for window in read(app, kAXWindowsAttribute) as? [AXUIElement] ?? [] { walk(window, 0, &found) }
    for name in [kAXExtrasMenuBarAttribute, kAXMenuBarAttribute] {
        if let bar = read(app, name) { walk(bar as! AXUIElement, 0, &found) }
    }
    return found
}

func fits(_ seen: Seen, _ words: String) -> Bool {
    if words.count > 2 && words.hasPrefix("*") && words.hasSuffix("*") {
        let part = words.dropFirst().dropLast()
        return seen.words.contains { $0.contains(part) }
    }
    if words.count > 1 && words.hasSuffix("*") {
        let start = words.dropLast()
        return seen.words.contains { $0.hasPrefix(start) }
    }
    return seen.words.contains(words)
}

let texts = [kAXStaticTextRole, kAXHeadingRole, kAXGroupRole, kAXWindowRole]

/// A control before a text with the same words.
func find(_ pid: pid_t, _ words: String) -> Seen? {
    let seen = all(pid).filter { fits($0, words) }
    return seen.first { !texts.contains($0.role) } ?? seen.first
}

func needed(_ pid: pid_t, _ words: String) -> Seen {
    guard let one = find(pid, words) else { fail("nothing says \"\(words)\"") }
    return one
}

func post(_ event: CGEvent?) {
    event?.post(tap: .cghidEventTap)
    usleep(30_000)
}

func click(_ at: CGPoint, right: Bool) {
    let button: CGMouseButton = right ? .right : .left
    let kinds: [CGEventType] = right ? [.rightMouseDown, .rightMouseUp] : [.leftMouseDown, .leftMouseUp]
    post(CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: at, mouseButton: .left))
    usleep(100_000)
    for kind in kinds {
        post(CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: at, mouseButton: button))
    }
}

func key(_ code: CGKeyCode, _ flags: CGEventFlags) {
    for isDown in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: isDown)
        event?.flags = flags
        post(event)
    }
}

func type(_ text: String) {
    for letter in text {
        let units = Array(String(letter).utf16)
        for isDown in [true, false] {
            let event = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: isDown)
            event?.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
            post(event)
        }
    }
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
case "press":
    let one = needed(pid(), argument(1))
    if !one.isOn { fail("\"\(argument(1))\" is off") }
    let answer = AXUIElementPerformAction(one.element, kAXPressAction as CFString)
    if answer == .actionUnsupported {
        click(middle(one.element), right: false)
    } else if answer != .success {
        fail("the press was refused: \(answer.rawValue)")
    }
case "focus":
    let one = needed(pid(), argument(1))
    let answer = AXUIElementSetAttributeValue(one.element, kAXFocusedAttribute as CFString, kCFBooleanTrue)
    if answer != .success { fail("the focus was refused: \(answer.rawValue)") }
case "place":
    let at = middle(needed(pid(), argument(1)).element)
    print("\(Int(at.x)) \(Int(at.y))")
case "wait", "gone":
    let until = Date().addingTimeInterval(number(2))
    while (find(pid(), argument(1)) != nil) != (command == "wait") {
        if Date() > until { fail("after \(argument(2)) s: \(command) \"\(argument(1))\"") }
        usleep(200_000)
    }
case "type":
    guard let line = readLine() else { fail("nothing to type", 2) }
    type(line)
case "key":
    let names: [String: CGEventFlags] = ["cmd": .maskCommand, "shift": .maskShift, "alt": .maskAlternate]
    let flags = arguments.count > 1 ? argument(1).split(separator: ",").compactMap { names[String($0)] } : []
    key(CGKeyCode(number(0)), CGEventFlags(flags))
case "click":
    click(CGPoint(x: number(0), y: number(1)), right: arguments.last == "right")
case "windows":
    let list = CGWindowListCopyWindowInfo([.optionAll], kCGNullWindowID) as? [[String: Any]] ?? []
    for one in list where one[kCGWindowOwnerPID as String] as? pid_t == pid() {
        let name = one[kCGWindowName as String] as? String ?? ""
        let isOn = one[kCGWindowIsOnscreen as String] as? Bool ?? false
        let alpha = one[kCGWindowAlpha as String] as? Double ?? 0
        let layer = one[kCGWindowLayer as String] as? Int ?? 0
        let place = CGRect(dictionaryRepresentation: one[kCGWindowBounds as String] as! CFDictionary) ?? .zero
        print("\(isOn && alpha > 0 ? "seen" : "hidden") \"\(name)\" layer \(layer) \(place)")
    }
case "screen":
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    for one in list where one[kCGWindowAlpha as String] as? Double ?? 0 > 0 {
        let owner = one[kCGWindowOwnerName as String] as? String ?? "?"
        print("\(owner): \"\(one[kCGWindowName as String] as? String ?? "")\"")
    }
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
