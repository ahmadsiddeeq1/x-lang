// The X app runtime for iOS: the app's services (navigation, sheets, menus, notices, sign-in, files) and the
// lock that gives the app's values to one thread at a time.
import Foundation
import SwiftUI
import UIKit
import PhotosUI
import UniformTypeIdentifiers

/// The app's values are used by one thread at a time: the screens (on the main thread) and the actions (each on
/// a thread of its own, so an action can wait for the network while the screens go on). A thread that waits lets
/// go of the lock until the wait is over. The lock can be taken again by the thread that holds it.
enum Gil {
    private static let cond = NSCondition()
    private static var owner: Thread? = nil
    private static var depth = 0

    struct Held {
        let depth: Int
        let now: Int
    }

    static func lock() {
        let me = Thread.current
        cond.lock()
        if owner === me {
            depth += 1
            cond.unlock()
            return
        }
        while owner != nil { cond.wait() }
        owner = me
        depth = 1
        cond.unlock()
    }

    static func unlock() {
        cond.lock()
        if owner === Thread.current {
            depth -= 1
            if depth == 0 {
                owner = nil
                cond.broadcast()
            }
        }
        cond.unlock()
    }

    /// Lets go of the lock (however many times this thread took it), to take it again with `reacquire`.
    static func release() -> Held {
        cond.lock()
        defer { cond.unlock() }
        guard owner === Thread.current else { return Held(depth: 0, now: 0) }
        let h = Held(depth: depth, now: Rt.nowDepth)
        Rt.nowDepth = 0
        owner = nil
        depth = 0
        cond.broadcast()
        return h
    }

    static func reacquire(_ h: Held) {
        if h.depth == 0 { return }
        let me = Thread.current
        cond.lock()
        while owner != nil { cond.wait() }
        owner = me
        depth = h.depth
        Rt.nowDepth = h.now
        cond.unlock()
    }
}

final class Box<T> {
    var v: T
    init(_ v: T) { self.v = v }
}

/// A debounced action: a newer one cancels it.
final class Job {
    var cancelled = false
}

enum Wait {
    /// Waits for `done(value)` without holding the lock. Only actions wait: a view's values can't.
    static func forIt<T>(_ start: (@escaping (T) -> Void) -> Void) throws -> T {
        if Thread.isMainThread || Rt.nowDepth > 0 {
            throw XError("server_error", "this waits for something, so it can't give a value here: call it in an action", 500)
        }
        let sem = DispatchSemaphore(value: 0)
        let box = Box<T?>(nil)
        let h = Gil.release()
        start { v in
            box.v = v
            sem.signal()
        }
        sem.wait()
        Gil.reacquire(h)
        if let j = Thread.current.threadDictionary["x.job"] as? Job, j.cancelled { throw Cancelled() }
        return box.v!
    }
}

/// For `native swift` fns: runs `f` on the main thread (UIKit wants most things there) and gives its value.
func onMain<T>(_ f: @escaping @MainActor () throws -> T) throws -> T {
    if Thread.isMainThread { return try mainHere(f) }
    let h = Gil.release()
    defer { Gil.reacquire(h) }
    let box = Box<Result<T, Error>?>(nil)
    DispatchQueue.main.sync {
        box.v = Result { try mainHere(f) }
    }
    return try box.v!.get()
}

/// For `native swift` fns: waits until the fn's code calls `done(value)`, once, from any thread.
func waitFor<T>(_ start: (@escaping (T) -> Void) -> Void) throws -> T {
    return try Wait.forIt(start)
}

/// Calls a main-thread fn; the caller is on the main thread.
func mainHere<T>(_ f: @MainActor () throws -> T) throws -> T {
    return try withoutActuallyEscaping(f) { g in
        try unsafeBitCast(g, to: (() throws -> T).self)()
    }
}

final class Store: ObservableObject {
    @Published var version = 0
}

final class NavEntry {
    let id: Int
    let path: String
    let inst: Inst
    init(_ id: Int, _ path: String, _ inst: Inst) {
        self.id = id
        self.path = path
        self.inst = inst
    }
}

final class SheetE: Identifiable {
    let id: Int
    let inst: Inst
    let height: String?
    init(_ id: Int, _ inst: Inst, _ height: String?) {
        self.id = id
        self.inst = inst
        self.height = height
    }
}

final class ToastE: Identifiable {
    let id: Int
    let msg: String
    let err: Bool
    init(_ id: Int, _ msg: String, _ err: Bool) {
        self.id = id
        self.msg = msg
        self.err = err
    }
}

/// The app's services: navigation, sheets, menus, notices, sign-in, files.
enum Rt {
    static let store = Store()
    static var iid = 0
    static var epoch = 0
    static var token: String? = nil
    static var me: Any? = nil
    static var nav: [NavEntry] = []
    static var sheets: [SheetE] = []
    static var menu: [MenuItem]? = nil
    static var toasts: [ToastE] = []
    static var offline = false
    static var problems: [String] = []
    /// Code that must not wait runs inside `now` (a view's values, a state's first value).
    static var nowDepth = 0
    private static var nid = 0
    private static var watching = false
    private static var debs: [String: Job] = [:]
    private static let pendLock = NSLock()
    private static var pending = false

    static func start() {
        let d = UserDefaults.standard
        token = d.string(forKey: "x.token")
        if let s = d.string(forKey: "x.me"), let j = try? JParser.parse(s) { me = hyd(j) }
        if nav.isEmpty { go(A.home, Missing.v) }
        if let dev = A.dev, !watching {
            watching = true
            watch(dev)
        }
    }

    /// `x run ios`: new screens from the dev server, and the problems in the sources being edited.
    private static func watch(_ dev: String) {
        let t = Thread {
            var build: String? = nil
            while true {
                if let text = fetch(dev + "/_x/dev"), let j = (try? JParser.parse(text)) as? XMap {
                    let b = j.ostr("build")
                    var ok = true
                    if let old = build, old != b {
                        // the new screens, or (when they don't come) another try in a second
                        if let app = fetch(dev + "/_x/ios.json") {
                            Gil.lock()
                            reload(app)
                            Gil.unlock()
                        } else {
                            ok = false
                        }
                    }
                    if ok { build = b }
                    let list = (j.oarr("problems") ?? []).map { show($0) }
                    Gil.lock()
                    if list != problems {
                        problems = list
                        dirty()
                    }
                    Gil.unlock()
                }
                Thread.sleep(forTimeInterval: 1)
            }
        }
        t.start()
    }

    /// A page's text, for the dev watcher (a thread of its own, so it may wait).
    private static func fetch(_ url: String) -> String? {
        guard let u = URL(string: url) else { return nil }
        var req = URLRequest(url: u)
        req.timeoutInterval = 5
        req.cachePolicy = .reloadIgnoringLocalCacheData
        let sem = DispatchSemaphore(value: 0)
        let box = Box<String?>(nil)
        URLSession.shared.dataTask(with: req) { d, r, e in
            if e == nil, let d = d, (r as? HTTPURLResponse)?.statusCode == 200 { box.v = String(decoding: d, as: UTF8.self) }
            sem.signal()
        }.resume()
        sem.wait()
        return box.v
    }

    private static func reload(_ text: String) {
        A.load(text)
        Enums.clear()
        Interp.reset()
        let paths = nav.map { $0.path }
        for e in nav { e.inst.dead = true }
        for s in sheets { s.inst.dead = true }
        nav.removeAll()
        sheets.removeAll()
        menu = nil
        for p in paths { nav.append(entry(p, Missing.v)) }
        epoch += 1
        dirty()
    }

    /// The views run again soon (once for many changes).
    static func dirty() {
        pendLock.lock()
        let was = pending
        pending = true
        pendLock.unlock()
        if was { return }
        DispatchQueue.main.async {
            pendLock.lock()
            pending = false
            pendLock.unlock()
            store.version &+= 1
        }
    }

    static func now<T>(_ f: () throws -> T) rethrows -> T {
        nowDepth += 1
        defer { nowDepth -= 1 }
        return try f()
    }

    /// Runs `f` on a thread of its own, holding the lock.
    static func spawn(_ job: Job? = nil, _ f: @escaping () -> Void) {
        let t = Thread {
            if let j = job { Thread.current.threadDictionary["x.job"] = j }
            Gil.lock()
            f()
            Gil.unlock()
        }
        t.stackSize = 8 << 20
        t.start()
    }

    /// An action: errors it doesn't catch show as notices; the views refresh after it.
    static func run(_ c: Cx, _ f: XMap) {
        spawn {
            do {
                _ = try Interp.runAction(f, c)
            } catch is Cancelled {
            } catch {
                if !(error is XError) { print("x: action:", error) }
                fail(c.inst, error)
            }
            dirty()
        }
    }

    static func debounce(_ c: Cx, _ key: String, _ ms: Int, _ f: XMap) {
        let k = "\(c.inst?.id ?? 0):\(key)"
        debs[k]?.cancelled = true
        let job = Job()
        debs[k] = job
        DispatchQueue.global().asyncAfter(deadline: .now() + .milliseconds(ms)) {
            spawn(job) {
                if job.cancelled { return }
                do {
                    _ = try Interp.runAction(f, c)
                } catch is Cancelled {
                } catch {
                    fail(c.inst, error)
                }
                dirty()
            }
        }
    }

    static func toast(_ m: String, _ err: Bool) {
        nid += 1
        let t = ToastE(nid, m, err)
        toasts.append(t)
        while toasts.count > 3 { toasts.removeFirst() }
        dirty()
        DispatchQueue.main.asyncAfter(deadline: .now() + (err ? 5 : 3)) {
            Gil.lock()
            toasts.removeAll { $0 === t }
            Gil.unlock()
            dirty()
        }
    }

    /// Field errors show under their inputs; the notice says what no input on the screen shows.
    static func fail(_ inst: Inst?, _ e: Any?) {
        let err: XError
        if let x = e as? XError {
            err = x
        } else if let x = e as? Error {
            err = errv(x)
        } else {
            err = XError("error", show(e), 400)
        }
        var m: String? = err.message
        if let errors = err.errors, let inst = inst {
            inst.errs.removeAll()
            var other: String? = nil
            for k in errors.keys {
                let v = errors.get(k)
                let text = (v as? XList).map { show($0.a.first ?? nil) } ?? show(v)
                inst.errs[k] = text
                if !inst.ikeys.contains(k) && other == nil { other = text }
            }
            m = other
        }
        if let m = m, !m.isEmpty { toast(m, true) }
        dirty()
    }

    static func needLogin() -> Bool {
        if token != nil { return true }
        if let l = A.login {
            go(l, Missing.v)
        } else {
            toast(A.locale == "ar" ? "سجّل الدخول أولاً." : "Sign in first.", true)
        }
        return false
    }

    // ------------------------------------------------------------ navigation

    private static func matchRoute(_ path: String) -> (String, XMap)? {
        let p0 = path.split(separator: "?", maxSplits: 1, omittingEmptySubsequences: false).first.map(String.init) ?? ""
        let segs = p0.split(separator: "/").map { String($0).removingPercentEncoding ?? String($0) }
        for name in A.uis.keys {
            guard let d = A.uis.oobj(name), d.ostr("k") == "screen", let route = d.get("route") as? String else { continue }
            let rs = route.split(separator: "/").map(String.init)
            if rs.count != segs.count { continue }
            let props = XMap()
            var ok = true
            for (i, pat) in rs.enumerated() {
                if pat.hasPrefix(":") {
                    props.set(String(pat.dropFirst()), segs[i])
                } else if pat != segs[i] {
                    ok = false
                }
            }
            if !ok { continue }
            for pv in d.oarr("p") ?? [] {
                let p = (pv as? [Any?]) ?? []
                let n = sAt(p, 0)
                if props.has(n) && (sAt(p, 2) == "int" || sAt(p, 2) == "num") {
                    let x: Double? = Double(show(props.get(n)))
                    props.set(n, x)
                }
            }
            return (name, props)
        }
        return nil
    }

    private static func entry(_ path: String, _ with: Any?) -> NavEntry {
        let inst: Inst
        if let m = matchRoute(path), let d = A.uis.oobj(m.0) {
            if !(with is Missing) {
                for pv in d.oarr("p") ?? [] {
                    let n = sAt((pv as? [Any?]) ?? [], 0)
                    if !m.1.has(n) {
                        m.1.set(n, with)
                        break
                    }
                }
            }
            inst = Inst(m.0, d, m.1, nil)
            inst.start()
        } else {
            let props = XMap()
            props.set("path", path)
            inst = Inst("#404", XMap(), props, nil)
        }
        nid += 1
        return NavEntry(nid, path, inst)
    }

    static func go(_ path: String, _ with: Any?) {
        for s in sheets { s.inst.dead = true }
        sheets.removeAll()
        menu = nil
        nav.append(entry(path, with))
        dirty()
    }

    static func back() {
        if menu != nil {
            menu = nil
        } else if let sh = sheets.last {
            closeSheet(sh)
        } else if nav.count > 1 {
            nav.removeLast().inst.dead = true
        } else {
            nav.removeAll()
            nav.append(entry(A.home, Missing.v))
        }
        dirty()
    }

    static func closeSheet(_ sh: SheetE) {
        sheets.removeAll { $0 === sh }
        sh.inst.dead = true
        dirty()
    }

    private static let routeVar = try! NSRegularExpression(pattern: ":(\\w+)")
    private static let uriSafe = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_.!~*'()")

    static func open(_ from: Inst?, _ name: String, _ props: XMap) throws {
        guard let d = A.uis.oobj(name) else { throw XError("server_error", "no sheet named " + name, 500) }
        if d.ostr("k") == "sheet" {
            menu = nil
            let inst = Inst(name, d, props, nil)
            inst.start()
            let h = d.get("height")
            nid += 1
            sheets.append(SheetE(nid, inst, h == nil ? nil : show(h)))
            dirty()
            return
        }
        let route = d.ostr("route")
        let ns = route as NSString
        var path = ""
        var last = 0
        for m in routeVar.matches(in: route, range: fullRange(route)) {
            path += ns.substring(with: NSRange(location: last, length: m.range.location - last))
            let v = show(idOf(props.get(ns.substring(with: m.range(at: 1)))))
            path += v.addingPercentEncoding(withAllowedCharacters: uriSafe) ?? v
            last = m.range.location + m.range.length
        }
        path += ns.substring(from: last)
        go(path, Missing.v)
    }

    static func openMenu(_ items: [MenuItem]) {
        menu = items
        dirty()
    }

    // ------------------------------------------------------------ the device

    static func copy(_ text: String) {
        Task { @MainActor in UIPasteboard.general.string = text }
    }

    static func haptic(_ kind: String) {
        Task { @MainActor in
            if kind == "select" {
                UISelectionFeedbackGenerator().selectionChanged()
            } else {
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
            }
        }
    }

    static func markOffline(_ on: Bool) {
        if on == offline { return }
        offline = on
        dirty()
    }

    static func setAuth(_ t: String, _ user: Any?) {
        Net.forgetReplies()
        token = t
        me = user
        let d = UserDefaults.standard
        d.set(t, forKey: "x.token")
        if let u = user {
            d.set(jtext(toJ(u, true)), forKey: "x.me")
        } else {
            d.removeObject(forKey: "x.me")
        }
        epoch += 1
        dirty()
    }

    static func clearAuth() {
        if token == nil && me == nil { return }
        Net.forgetReplies()
        token = nil
        me = nil
        let d = UserDefaults.standard
        d.removeObject(forKey: "x.token")
        d.removeObject(forKey: "x.me")
        epoch += 1
        dirty()
    }

    /// `photo.pick()`: the photo library for images, the files app for the rest. Nil when the person cancels.
    static func pickFile(_ accept: String) throws -> PickedFile? {
        let f: PickedFile? = try Wait.forIt { done in
            Task { @MainActor in FilePick.shared.start(accept, done) }
        }
        return f
    }
}

// ------------------------------------------------------------ files

@MainActor
func topController() -> UIViewController? {
    let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
    let wins = scenes.flatMap { $0.windows }
    var vc = (wins.first { $0.isKeyWindow } ?? wins.first)?.rootViewController
    while let p = vc?.presentedViewController, !p.isBeingDismissed { vc = p }
    return vc
}

/// The system's pickers. Image types only (image/png, image/*) open the photo library; other types open Files.
/// The delegate methods are called on the main thread.
@MainActor
final class FilePick: NSObject, UIDocumentPickerDelegate, PHPickerViewControllerDelegate, UIAdaptivePresentationControllerDelegate {
    static let shared = FilePick()
    private var done: ((PickedFile?) -> Void)? = nil
    private var png = false

    func start(_ accept: String, _ cb: @escaping (PickedFile?) -> Void) {
        finish(nil)
        done = cb
        let types = FilePick.types(accept)
        guard let top = topController() else {
            finish(nil)
            return
        }
        if !types.isEmpty && types.allSatisfy({ $0.conforms(to: .image) }) {
            png = types.count == 1 && types[0] == .png
            var cfg = PHPickerConfiguration()
            cfg.filter = .images
            cfg.selectionLimit = 1
            let p = PHPickerViewController(configuration: cfg)
            p.delegate = self
            p.presentationController?.delegate = self
            top.present(p, animated: true)
        } else {
            let p = UIDocumentPickerViewController(forOpeningContentTypes: types.isEmpty ? [.item] : types, asCopy: true)
            p.delegate = self
            p.allowsMultipleSelection = false
            p.presentationController?.delegate = self
            top.present(p, animated: true)
        }
    }

    /// The picked file (nil: none) goes to the action that waits for it, once.
    func finish(_ f: PickedFile?) {
        let cb = done
        done = nil
        cb?(f)
    }

    private static func types(_ accept: String) -> [UTType] {
        var out: [UTType] = []
        for raw in accept.split(separator: ",") {
            let t = raw.trimmingCharacters(in: .whitespaces).lowercased()
            if t.isEmpty { continue }
            var u: UTType? = nil
            if t.hasPrefix(".") {
                u = UTType(filenameExtension: String(t.dropFirst()))
            } else if t == "*/*" || t == "*" {
                u = .item
            } else if t.hasSuffix("/*") {
                switch t {
                case "image/*": u = .image
                case "video/*": u = .movie
                case "audio/*": u = .audio
                case "text/*": u = .text
                default: u = .item
                }
            } else {
                u = UTType(mimeType: t)
            }
            if let u = u, !out.contains(u) { out.append(u) }
        }
        return out
    }

    nonisolated func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        var f: PickedFile? = nil
        if let u = urls.first {
            let size = (try? u.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
            let type = UTType(filenameExtension: u.pathExtension)?.preferredMIMEType ?? "application/octet-stream"
            f = PickedFile(url: u, name: u.lastPathComponent, size: size, type: type)
        }
        let picked = f
        MainActor.assumeIsolated { self.finish(picked) }
    }

    nonisolated func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
        MainActor.assumeIsolated { self.finish(nil) }
    }

    nonisolated func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
        MainActor.assumeIsolated { self.finish(nil) }
    }

    nonisolated func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
        MainActor.assumeIsolated {
            picker.dismiss(animated: true)
            guard let item = results.first?.itemProvider, item.canLoadObject(ofClass: UIImage.self) else {
                self.finish(nil)
                return
            }
            let png = self.png
            let suggested = item.suggestedName ?? ""
            let base = suggested.isEmpty ? "photo" : suggested
            item.loadObject(ofClass: UIImage.self) { obj, _ in
                // the photo as a file the API can take: PNG when the picker asked for PNG, else JPEG
                var out: PickedFile? = nil
                if let img = obj as? UIImage, let data = png ? img.pngData() : img.jpegData(compressionQuality: 0.88) {
                    let name = base + (png ? ".png" : ".jpg")
                    let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + "-" + name)
                    if (try? data.write(to: url)) != nil {
                        out = PickedFile(url: url, name: name, size: data.count, type: png ? "image/png" : "image/jpeg")
                    }
                }
                let picked = out
                Task { @MainActor in FilePick.shared.finish(picked) }
            }
        }
    }
}
