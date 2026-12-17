// The X app runtime for iOS: the screens on SwiftUI. Each element of a view line becomes a SwiftUI view; the
// views run again after every action, like the web runtime's. View code holds the lock while it reads values.
import SwiftUI
import UIKit
import ImageIO

// ------------------------------------------------------------ colors

enum Pal {
    private static let light: [String: UInt32] = [
        "brand": 0x6C3BFF, "accent": 0xFFB300, "error": 0xD93025, "muted": 0x6B7280, "text": 0x111827,
        "bg": 0xF4F4F6, "surface": 0xFFFFFF, "surface_high": 0xF1F2F4, "line": 0xE5E7EB, "gray": 0x6B7280,
        "grey": 0x6B7280, "success": 0x16A34A, "warning": 0xD97706, "danger": 0xDC2626, "info": 0x2563EB,
        "indigo": 0x4F46E5, "blue": 0x2563EB, "green": 0x16A34A, "red": 0xDC2626, "amber": 0xD97706,
        "orange": 0xEA580C, "purple": 0x9333EA, "pink": 0xDB2777, "teal": 0x0D9488, "cyan": 0x0891B2,
        "black": 0x111827, "white": 0xFFFFFF,
    ]
    private static let dark: [String: UInt32] = [
        "text": 0xF3F4F6, "muted": 0x9CA3AF, "bg": 0x0B0C0F, "surface": 0x16181D, "surface_high": 0x23262D,
        "line": 0x2C3038, "black": 0xF3F4F6,
    ]
    static var isDark = false

    static func rgb(_ v: UInt32, _ a: Double) -> Color {
        return Color(.sRGB, red: Double((v >> 16) & 0xFF) / 255, green: Double((v >> 8) & 0xFF) / 255, blue: Double(v & 0xFF) / 255, opacity: a)
    }

    static func hex(_ s: String) -> Color? {
        var h = s.trimmingCharacters(in: .whitespaces)
        if h.hasPrefix("#") { h.removeFirst() }
        if h.count == 3 { h = h.map { "\($0)\($0)" }.joined() }
        guard h.count == 6 || h.count == 8, let v = UInt64(h, radix: 16) else { return nil }
        if h.count == 8 { return rgb(UInt32(truncatingIfNeeded: v >> 8), Double(v & 0xFF) / 255) }
        return rgb(UInt32(truncatingIfNeeded: v), 1)
    }

    static func c(_ name: String?) -> Color? {
        guard let name = name, !name.isEmpty else { return nil }
        if name.hasPrefix("#") { return hex(name) }
        if let s = A.colors.get(name) as? String { return hex(s) }
        if name == "primary" { return c("brand") }
        if isDark, let v = dark[name] { return rgb(v, 1) }
        if let v = light[name] { return rgb(v, 1) }
        return nil
    }

    static var text: Color { return c("text") ?? .primary }
    static var muted: Color { return c("muted") ?? .secondary }
    static var brand: Color { return c("brand") ?? .accentColor }
    static var surface: Color { return c("surface") ?? .white }
    static var surfaceHigh: Color { return c("surface_high") ?? .gray }
    static var line: Color { return c("line") ?? .gray }
    static var err: Color { return c("error") ?? .red }
}

// ------------------------------------------------------------ pictures

/// A picture by its address: from the API's server, a file the person picked, or a data: URL.
func resolveUrl(_ u: String) -> String {
    if u.hasPrefix("http://") || u.hasPrefix("https://") || u.hasPrefix("file:") || u.hasPrefix("data:") { return u }
    if u.hasPrefix("/") {
        if let r = A.api.range(of: "^https?://[^/]+", options: .regularExpression) { return String(A.api[r]) + u }
        return u
    }
    return A.api + "/" + u
}

/// A reference that doesn't keep its object (for a reply that may come after its view has gone).
final class WeakRef<T: AnyObject> {
    weak var v: T?
    init(_ v: T) { self.v = v }
}

final class ImgLoader: ObservableObject {
    @Published var image: UIImage? = nil
    private var url: String? = nil
    private static let cache: NSCache<NSString, UIImage> = {
        let c = NSCache<NSString, UIImage>()
        c.countLimit = 64
        return c
    }()

    func load(_ src: String?) {
        if src == url { return }
        url = src
        guard let src = src, !src.isEmpty else {
            image = nil
            return
        }
        if let hit = ImgLoader.cache.object(forKey: src as NSString) {
            image = hit
            return
        }
        image = nil
        let me = WeakRef(self)
        ImgLoader.fetch(src) { img in
            DispatchQueue.main.async {
                if let img = img { ImgLoader.cache.setObject(img, forKey: src as NSString) }
                guard let l = me.v, l.url == src else { return }
                l.image = img
            }
        }
    }

    private static func fetch(_ src: String, _ done: @escaping (UIImage?) -> Void) {
        if src.hasPrefix("data:") {
            DispatchQueue.global(qos: .userInitiated).async {
                guard let comma = src.firstIndex(of: ","), src[..<comma].hasSuffix(";base64"),
                      let data = Data(base64Encoded: String(src[src.index(after: comma)...])) else {
                    done(nil)
                    return
                }
                done(ImgLoader.decode(data))
            }
            return
        }
        guard let u = URL(string: src) else {
            done(nil)
            return
        }
        if u.isFileURL {
            DispatchQueue.global(qos: .userInitiated).async {
                guard let data = try? Data(contentsOf: u) else {
                    done(nil)
                    return
                }
                done(ImgLoader.decode(data))
            }
            return
        }
        var req = URLRequest(url: u)
        req.timeoutInterval = 30
        URLSession.shared.dataTask(with: req) { d, r, e in
            let status = (r as? HTTPURLResponse)?.statusCode ?? 0
            guard e == nil, (200...299).contains(status), let data = d else {
                done(nil)
                return
            }
            done(ImgLoader.decode(data))
        }.resume()
    }

    /// The picture at most 1600 pixels across, so big photos don't fill the memory.
    static func decode(_ data: Data) -> UIImage? {
        guard let src = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        let opts: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: 1600,
        ]
        guard let cg = CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary) else { return nil }
        return UIImage(cgImage: cg)
    }
}

// ------------------------------------------------------------ the app

struct XRoot: View {
    @ObservedObject private var store = Rt.store
    @Environment(\.colorScheme) private var scheme

    init() {}

    var body: some View {
        let v = store.version
        Gil.lock()
        defer { Gil.unlock() }
        Pal.isDark = scheme == .dark
        let rtl = A.rtl
        let canBack = Rt.nav.count > 1
        var screen = AnyView(Color.clear)
        if let top = Rt.nav.last { screen = AnyView(ScreenView(e: top, v: v).id(top.id)) }
        return AnyView(
            screen
                .overlay(alignment: .leading) {
                    if canBack { BackEdge() }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .background(Pal.surface.ignoresSafeArea())
                .foregroundStyle(Pal.text)
                .tint(Pal.brand)
                .sheet(item: sheetBinding(0)) { s in SheetHost(index: 0, sh: s) }
                .modifier(TopLayer(isTop: Rt.sheets.isEmpty, v: v))
                .environment(\.layoutDirection, rtl ? .rightToLeft : .leftToRight)
                .onChange(of: scheme) { _, _ in Rt.dirty() }
        )
    }
}

struct ScreenView: View {
    let e: NavEntry
    let v: Int

    var body: some View {
        Gil.lock()
        defer { Gil.unlock() }
        if e.inst.name == "#404" { return notFound() }
        let content = renderInst(e.inst, .col(0), v)
        return AnyView(VStack(alignment: .leading, spacing: 0) { content }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading))
    }
}

struct SheetH: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = max(value, nextValue()) }
}

/// A sheet: as tall as what it shows (or `height 50%`), over the screen or over another sheet.
struct SheetHost: View {
    let index: Int
    let sh: SheetE
    @ObservedObject private var store = Rt.store
    @State private var h: CGFloat = 0

    init(index: Int, sh: SheetE) {
        self.index = index
        self.sh = sh
    }

    var body: some View {
        let v = store.version
        Gil.lock()
        defer { Gil.unlock() }
        let isTop = Rt.sheets.last === sh
        let rtl = A.rtl
        let content = renderInst(sh.inst, .col(0), v)
        let inner = VStack(alignment: .leading, spacing: 0) { content }
            .padding(.top, 12)
            .frame(maxWidth: .infinity, alignment: .topLeading)
        var frac: CGFloat? = nil
        if let t = sh.height, let d = Double(t.trimmingCharacters(in: CharacterSet(charactersIn: "% "))) {
            frac = CGFloat(min(100, max(10, d))) / 100
        }
        let sized: AnyView
        if let f = frac {
            sized = AnyView(inner.frame(maxHeight: .infinity, alignment: .top).presentationDetents([.fraction(f)]))
        } else {
            let hh = h
            sized = AnyView(
                ScrollView {
                    inner.background(GeometryReader { g in Color.clear.preference(key: SheetH.self, value: g.size.height) })
                }
                .scrollBounceBehavior(.basedOnSize)
                .scrollDismissesKeyboard(.interactively)
                .onPreferenceChange(SheetH.self) { nh in
                    Task { @MainActor in
                        if abs(nh - h) > 0.5 { h = nh }
                    }
                }
                .presentationDetents([.height(max(120, hh + 34))])
            )
        }
        return AnyView(
            sized
                .presentationDragIndicator(.visible)
                .presentationBackground(Pal.surface)
                .foregroundStyle(Pal.text)
                .tint(Pal.brand)
                .sheet(item: sheetBinding(index + 1)) { s in SheetHost(index: index + 1, sh: s) }
                .modifier(TopLayer(isTop: isTop, v: v))
                .environment(\.layoutDirection, rtl ? .rightToLeft : .leftToRight)
        )
    }
}

/// The sheet at `i` while it is open; closing it by a swipe closes it in the app too.
@MainActor
func sheetBinding(_ i: Int) -> Binding<SheetE?> {
    let shown: SheetE? = i < Rt.sheets.count ? Rt.sheets[i] : nil
    return Binding(
        get: { shown },
        set: { nv in
            guard nv == nil, let s = shown else { return }
            Gil.lock()
            if Rt.sheets.contains(where: { $0 === s }) { Rt.closeSheet(s) }
            Gil.unlock()
        })
}

func menuBinding(_ shown: Bool) -> Binding<Bool> {
    return Binding(
        get: { shown },
        set: { nv in
            if nv { return }
            Gil.lock()
            Rt.menu = nil
            Gil.unlock()
            Rt.dirty()
        })
}

/// What shows over the top screen or sheet: notices, the menu, and (in `x run ios`) the problems.
struct TopLayer: ViewModifier {
    let isTop: Bool
    let v: Int

    func body(content: Content) -> some View {
        Gil.lock()
        defer { Gil.unlock() }
        let menu = isTop ? Rt.menu : nil
        let toasts = isTop ? Rt.toasts : []
        let offline = isTop && Rt.offline
        let problems = isTop ? Rt.problems : []
        let ar = A.locale == "ar"
        return content
            .overlay(alignment: .bottom) { notices(toasts, offline, ar) }
            .overlay(alignment: .top) { problemsView(problems) }
            .confirmationDialog("", isPresented: menuBinding(menu != nil), titleVisibility: .hidden) {
                ForEach(menu ?? []) { it in
                    Button(it.label, role: it.error ? ButtonRole.destructive : nil) {
                        Gil.lock()
                        Rt.menu = nil
                        Gil.unlock()
                        Rt.run(it.c, it.act)
                        Rt.dirty()
                    }
                }
            }
    }
}

/// Swiping in from the screen's leading edge goes back, as in other iPhone apps.
struct BackEdge: View {
    var body: some View {
        Color.clear
            .frame(width: 14)
            .frame(maxHeight: .infinity)
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 10).onEnded { g in
                if abs(g.translation.width) > 60 && abs(g.translation.height) < 100 {
                    Gil.lock()
                    Rt.back()
                    Gil.unlock()
                }
            })
    }
}

@MainActor
func notices(_ toasts: [ToastE], _ offline: Bool, _ ar: Bool) -> some View {
    VStack(spacing: 8) {
        if offline {
            Text(ar ? "لا يوجد اتصال: تُعرض بيانات محفوظة" : "Offline: showing saved data")
                .font(.system(size: 13))
                .foregroundColor(.white)
                .padding(.horizontal, 14)
                .padding(.vertical, 6)
                .background(Capsule().fill(Color(.sRGB, red: 55 / 255, green: 65 / 255, blue: 81 / 255, opacity: 0.9)))
        }
        ForEach(toasts) { t in
            Text(t.msg)
                .font(.system(size: 15))
                .foregroundColor(.white)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .background(
                    RoundedRectangle(cornerRadius: 12).fill(
                        t.err ? Color(.sRGB, red: 180 / 255, green: 35 / 255, blue: 24 / 255, opacity: 0.95)
                            : Color(.sRGB, red: 17 / 255, green: 24 / 255, blue: 39 / 255, opacity: 0.95)))
                .transition(.opacity)
        }
    }
    .padding(16)
    .allowsHitTesting(false)
    .animation(.easeOut(duration: 0.2), value: toasts.map { $0.id })
}

/// `x run ios`: the sources being edited have problems; the app still runs the last version that passed.
@MainActor
func problemsView(_ ps: [String]) -> some View {
    VStack(alignment: .leading, spacing: 4) {
        ForEach(Array(ps.prefix(5).enumerated()), id: \.offset) { _, p in
            Text(p).font(.system(size: 13)).foregroundColor(.white)
        }
        if ps.count > 5 {
            Text("+\(ps.count - 5)").font(.system(size: 13)).foregroundColor(.white)
        }
    }
    .padding(12)
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(RoundedRectangle(cornerRadius: 12).fill(Color(.sRGB, red: 180 / 255, green: 35 / 255, blue: 24 / 255, opacity: 0.95)))
    .padding(8)
    .opacity(ps.isEmpty ? 0 : 1)
    .allowsHitTesting(false)
}

@MainActor
func notFound() -> AnyView {
    let ar = A.locale == "ar"
    return AnyView(
        VStack(spacing: 12) {
            XIcon(name: "explore_off", size: 48, color: Pal.muted)
            Text(ar ? "الصفحة غير موجودة" : "Page not found").font(.system(size: 18, weight: .semibold))
            xButton(ar ? "الرئيسية" : "Home") {
                Gil.lock()
                Rt.go(A.home, Missing.v)
                Gil.unlock()
            }
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity))
}

/// A block's view: a spinner while its data loads, an error with "Try again" if it fails.
@MainActor
func renderInst(_ i: Inst, _ scope: Scope, _ v: Int) -> AnyView {
    i.syncLoads()
    let loads = i.loadOrder.compactMap { i.loads[$0] as? Load }
    if let failed = loads.first(where: { !$0.loaded && $0.error != nil }) {
        return errorBox(i, failed.error?.message ?? "")
    }
    if loads.contains(where: { !$0.loaded }) {
        return AnyView(ProgressView().tint(Pal.brand).frame(maxWidth: .infinity).padding(32))
    }
    i.ikeys.removeAll()
    let c = Cx(i, nil)
    let views = i.views.compactMap { $0 as? XMap }
    if views.count == 1 { return one(node(views[0], c, scope, v, "0")) }
    var ks: [KV] = []
    for (k, n) in views.enumerated() { ks += node(n, c, .col(0), v, "\(k)") }
    return AnyView(VStack(alignment: .leading, spacing: 0) { ForEach(ks) { $0.view } }.frame(maxWidth: .infinity, alignment: .leading))
}

@MainActor
func errorBox(_ i: Inst, _ msg: String) -> AnyView {
    let ar = A.locale == "ar"
    return AnyView(
        VStack(spacing: 12) {
            XIcon(name: "error", size: 40, color: Pal.err)
            Text(msg).multilineTextAlignment(.center)
            xButton(ar ? "إعادة المحاولة" : "Try again") {
                Gil.lock()
                for n in i.loadOrder {
                    if let l = i.loads[n] as? Load, l.error != nil { l.run() }
                }
                Gil.unlock()
                Rt.dirty()
            }
        }
        .padding(32)
        .frame(maxWidth: .infinity))
}

// ------------------------------------------------------------ elements

/// Where an element sits: in a row, a stack, or a column (0 lines its children up at the start, 1 in the
/// middle, 2 at the end).
enum Scope {
    case none
    case row
    case box
    case col(Int)

    var colOrBox: Bool {
        switch self {
        case .col, .box: return true
        default: return false
        }
    }
}

/// A view with the key that keeps its state while it stays on screen (a list's row, a component).
struct KV: Identifiable {
    let id: String
    let view: AnyView
}

/// A value in a view: errors show as nothing (and in the log).
func vv(_ e: Any?, _ c: Cx) -> Any? {
    guard let e = e else { return nil }
    do {
        return try Rt.now { try Interp.ev(e, c) }
    } catch {
        print("x: view:", errv(error).message)
        return nil
    }
}

func vText(_ e: Any?, _ c: Cx) -> String { return show(vv(e, c)) }

func nums(_ n: XMap, _ k: String, _ c: Cx) -> [CGFloat]? {
    guard let a = n.oarr(k) else { return nil }
    return a.map { CGFloat(num(vv($0, c))) }
}

func colorOf(_ n: XMap, _ c: Cx) -> Color? {
    if !n.has("color") { return nil }
    return Pal.c(show(vv(n.get("color"), c)))
}

func gap(_ n: XMap, _ c: Cx) -> CGFloat {
    return n.has("gap") ? CGFloat(num(vv(n.get("gap"), c))) : 0
}

func textSize(_ n: XMap, _ c: Cx, _ def: CGFloat = 16) -> CGFloat {
    if let fs = n.onum("fs") { return CGFloat(fs) }
    if let s = nums(n, "size", c), let f = s.first { return f }
    return def
}

func padInsets(_ n: XMap, _ c: Cx) -> EdgeInsets {
    guard let p = nums(n, "pad", c), !p.isEmpty else { return EdgeInsets() }
    if p.count == 1 { return EdgeInsets(top: p[0], leading: p[0], bottom: p[0], trailing: p[0]) }
    return EdgeInsets(top: p[1], leading: p[0], bottom: p.count > 3 ? p[3] : p[1], trailing: p.count > 2 ? p[2] : p[0])
}

func keyOf(_ x: Any?, _ i: Int) -> String {
    if let m = x as? XMap, let id = m.get("id") { return "r" + show(id) }
    if let e = x as? XEnum { return "v" + e.value }
    return "i\(i)"
}

private let STRETCH: Set<String> = ["col", "row", "list", "stack", "text", "button", "input", "divider", "empty", "chip", "component"]

/// A column stretches its children across, as on the web, unless they have a size or line up themselves; a
/// column, row or list that lines up its children (`center`, `end`) is as wide as its column.
func stretches(_ n: XMap, _ scope: Scope, _ el: String) -> Bool {
    let center = n.obool("center")
    let end = n.obool("end")
    if n.has("size") || n.has("w") { return false }
    if (el == "col" || el == "row" || el == "list" || el == "stack") && (center || end) { return scope.colOrBox }
    if !STRETCH.contains(el) || center || end { return false }
    switch scope {
    case .col(0), .box: return true
    default: return false
    }
}

/// `w 50`: half as wide as the space the element is given.
struct FracW: Layout {
    let f: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let s = subviews.first else { return .zero }
        var w: CGFloat? = nil
        if let pw = proposal.width, pw.isFinite { w = pw * f }
        let size = s.sizeThatFits(ProposedViewSize(width: w, height: proposal.height))
        return CGSize(width: w ?? size.width, height: size.height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, anchor: .topLeading, proposal: ProposedViewSize(width: bounds.width, height: bounds.height))
    }
}

private let BOXES: Set<String> = ["col", "row", "list", "stack"]

/// As wide as what it holds, but no wider than its space: a box that shrinks to fit, as on the web.
struct ShrinkFit: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let s = subviews.first else { return .zero }
        var w = s.sizeThatFits(.unspecified).width
        if let pw = proposal.width, pw.isFinite { w = min(w, pw) }
        return s.sizeThatFits(ProposedViewSize(width: w, height: proposal.height))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, anchor: .topLeading, proposal: ProposedViewSize(width: bounds.width, height: bounds.height))
    }
}

/// A text across its column: it lines up as the text around it does (a centered column centers it).
struct Fill: ViewModifier {
    let v: VerticalAlignment
    @Environment(\.multilineTextAlignment) private var ta

    func body(content: Content) -> some View {
        let h: HorizontalAlignment = ta == .center ? .center : (ta == .trailing ? .trailing : .leading)
        return content.frame(maxWidth: .infinity, alignment: Alignment(horizontal: h, vertical: v))
    }
}

struct PressStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.opacity(configuration.isPressed ? 0.7 : 1)
    }
}

@MainActor
func hideKeyboard() {
    UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
}

@MainActor
func xButton(_ label: String, _ action: @escaping () -> Void) -> some View {
    let brand = Pal.brand
    return Button(action: {
        hideKeyboard()
        action()
    }) {
        Text(label)
            .font(.system(size: 16, weight: .semibold))
            .foregroundColor(.white)
            .padding(.horizontal, 18)
            .padding(.vertical, 11)
            .frame(minHeight: 44)
            .background(RoundedRectangle(cornerRadius: 12).fill(brand))
    }
    .buttonStyle(PressStyle())
}

@MainActor
func one(_ ks: [KV]) -> AnyView {
    if ks.count == 1 { return ks[0].view }
    if ks.isEmpty { return AnyView(EmptyView()) }
    return AnyView(VStack(alignment: .leading, spacing: 0) { ForEach(ks) { $0.view } })
}

@MainActor
func kids(_ n: XMap, _ c: Cx, _ scope: Scope, _ v: Int) -> [KV] {
    var out: [KV] = []
    for (i, k) in (n.oarr("k") ?? []).enumerated() {
        guard let kn = k as? XMap else { continue }
        out += node(kn, c, scope, v, "\(i)")
    }
    return out
}

/// An element of a view: nothing when its `if` is false; a `for` gives its children once for each item.
@MainActor
func node(_ n: XMap, _ c: Cx, _ scope: Scope, _ v: Int, _ key: String) -> [KV] {
    if n.has("if") && !truthy(vv(n.get("if"), c)) { return [] }
    let el = n.ostr("e")
    if el == "for" {
        let vars = n.oarr("vars") ?? []
        var out: [KV] = []
        var seen = Set<String>()
        for (i, p) in pairs(vv(n.get("src"), c)).enumerated() {
            var k = key + "/" + keyOf(p.0, i)
            if !seen.insert(k).inserted { k += "#\(i)" }
            let fr = Fr(c.fr)
            fr.put(sAt(vars, 0), p.0)
            if vars.count > 1 { fr.put(sAt(vars, 1), p.1) }
            for kv in kids(n, Cx(c.inst, fr), scope, v) { out.append(KV(id: k + "/" + kv.id, view: kv.view)) }
        }
        return out
    }
    return [KV(id: key, view: element(n, el, c, scope, v))]
}

@MainActor
func element(_ n: XMap, _ el: String, _ c: Cx, _ scope: Scope, _ v: Int) -> AnyView {
    switch el {
    case "col":
        let center = n.obool("center")
        let end = n.obool("end")
        let ks = kids(n, c, .col(center ? 1 : (end ? 2 : 0)), v)
        let col = VStack(alignment: center ? .center : (end ? .trailing : .leading), spacing: gap(n, c)) { ForEach(ks) { $0.view } }
        // a centered column centers the text in it, as text-align does on the web
        return mods(center ? AnyView(col.multilineTextAlignment(.center)) : AnyView(col), n, c, scope, el)
    case "row":
        let ks = kids(n, c, .row, v)
        let row = HStack(alignment: .center, spacing: gap(n, c)) { ForEach(ks) { $0.view } }
        return mods(n.obool("center") ? AnyView(row.multilineTextAlignment(.center)) : AnyView(row), n, c, scope, el)
    case "stack":
        let ks = kids(n, c, .box, v)
        return mods(AnyView(ZStack(alignment: .topLeading) { ForEach(ks) { $0.view } }), n, c, scope, el)
    case "text":
        return textNode(n, c, scope)
    case "icon":
        let icon = XIcon(name: vText(n.get("x"), c), size: textSize(n, c, 24), color: colorOf(n, c))
        return mods(AnyView(icon), n, c, scope, el)
    case "image":
        return imageNode(n, c, scope)
    case "avatar":
        let size = nums(n, "size", c)?.first ?? 40
        return mods(AnyView(AvatarView(d: avatarData(vv(n.get("x"), c)), size: size, brand: Pal.brand)), n, c, scope, el)
    case "button":
        return buttonNode(n, c, scope)
    case "icon_button":
        let name = vText(n.get("x"), c)
        let size = textSize(n, c, 24)
        let col = colorOf(n, c) ?? Pal.text
        let tap = n.oobj("tap")
        let b = Button(action: {
            if let t = tap { Rt.run(c, t) }
        }) {
            XIcon(name: name, size: size, color: col).frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
        }
        .buttonStyle(PressStyle())
        return mods(AnyView(b), n, c, scope, el, clicks: false)
    case "input":
        c.inst?.ikeys.insert(n.ostr("bind"))
        return mods(AnyView(InputView(n: n, c: c, v: v)), n, c, scope, el, clicks: false)
    case "segmented":
        return segmentedNode(n, c, scope)
    case "chip":
        return chipNode(n, c, scope)
    case "tag":
        let col = colorOf(n, c)
        let t = Text(vText(n.get("x"), c))
            .font(.system(size: 12, weight: .semibold))
            .foregroundColor(col ?? Pal.muted)
            .padding(.horizontal, 10)
            .padding(.vertical, 2)
            .background(Capsule().fill(col.map { $0.opacity(0.14) } ?? Pal.surfaceHigh))
        return mods(AnyView(t), n, c, scope, el)
    case "divider":
        return mods(AnyView(Rectangle().fill(Pal.line).frame(height: 1)), n, c, scope, el)
    case "space":
        if let sz = n.onum("n") { return AnyView(Color.clear.frame(width: CGFloat(sz), height: CGFloat(sz))) }
        switch scope {
        case .row, .col: return AnyView(Spacer(minLength: 0))
        default: return AnyView(EmptyView())
        }
    case "spinner":
        let sz = CGFloat(n.onum("n") ?? 24)
        let p = ProgressView()
            .progressViewStyle(.circular)
            .tint(colorOf(n, c) ?? Pal.brand)
            .controlSize(sz >= 36 ? .large : .regular)
            .frame(width: sz, height: sz)
        return mods(AnyView(p), n, c, scope, el)
    case "list":
        return listNode(n, c, scope, v)
    case "empty":
        return mods(emptyNode(n, c), n, c, scope, el)
    case "#c":
        return compNode(n, c, scope, v)
    default:
        return AnyView(EmptyView())
    }
}

/// What every element can have, from the inside out: padding (inside a box that scrolls, as on the web), the
/// scrolling, its size, its background, taps, and where it sits in its column.
@MainActor
func mods(_ view: AnyView, _ n: XMap, _ c: Cx, _ scope: Scope, _ el: String, clicks: Bool = true, selfStretch: Bool = false, skipPad: Bool = false) -> AnyView {
    var v = view
    let center = n.obool("center")
    let end = n.obool("end")
    let lines = el == "col" || el == "row" || el == "list"
    let ha: HorizontalAlignment = center ? .center : (end ? .trailing : .leading)
    let va: VerticalAlignment = (el == "row" || (el == "col" && center)) ? .center : .top
    let al = Alignment(horizontal: ha, vertical: va)
    if !skipPad && n.has("pad") { v = AnyView(v.padding(padInsets(n, c))) }
    if n.obool("scroll") {
        let inner = v
        if el == "row" {
            v = AnyView(ScrollView(.horizontal, showsIndicators: false) { inner })
        } else {
            let top = Alignment(horizontal: ha, vertical: .top)
            v = AnyView(ScrollView(.vertical) { inner.frame(maxWidth: .infinity, alignment: top) }.scrollDismissesKeyboard(.interactively))
        }
    }
    if let s = nums(n, "size", c), let w = s.first, el != "text", el != "icon", el != "image" {
        v = AnyView(v.frame(width: w, height: s.count > 1 ? s[1] : w, alignment: al))
    } else if let w = n.onum("w") {
        let inner = v
        v = AnyView(FracW(f: CGFloat(w) / 100).callAsFunction { inner })
    } else if !selfStretch && stretches(n, scope, el) {
        v = el == "text" ? AnyView(v.modifier(Fill(v: va))) : AnyView(v.frame(maxWidth: .infinity, alignment: al))
    } else if BOXES.contains(el) && !n.obool("scroll") && !n.obool("expand") {
        // a column or row that doesn't stretch is as wide as what it holds (no wider than its space), as on the web
        let inner = v
        v = AnyView(ShrinkFit().callAsFunction { inner })
    }
    if n.obool("expand") {
        switch scope {
        case .col: v = AnyView(v.frame(maxHeight: .infinity, alignment: al))
        case .row: v = AnyView(v.frame(maxWidth: .infinity, alignment: al))
        default: v = AnyView(v.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: al))
        }
    }
    if n.has("bg"), let col = Pal.c(show(vv(n.get("bg"), c))) { v = AnyView(v.background(col)) }
    if clicks {
        let tap = n.oobj("tap")
        if let lp = n.oobj("long_press") {
            v = AnyView(v.contentShape(Rectangle()).onTapGesture {
                if let t = tap { Rt.run(c, t) }
            }.onLongPressGesture {
                Rt.run(c, lp)
            })
        } else if let t = tap {
            let inner = v
            let fg = Pal.text
            v = AnyView(Button(action: { Rt.run(c, t) }) { inner.foregroundStyle(fg).contentShape(Rectangle()) }.buttonStyle(PressStyle()))
        }
    }
    if case .col = scope, !lines, center || end {
        v = AnyView(v.frame(maxWidth: .infinity, alignment: center ? .center : .trailing))
    }
    return v
}

@MainActor
func textNode(_ n: XMap, _ c: Cx, _ scope: Scope) -> AnyView {
    var t = Text(vText(n.get("x"), c)).font(.system(size: textSize(n, c, 16), weight: n.obool("bold") ? .semibold : .regular))
    if n.obool("italic") { t = t.italic() }
    if let col = colorOf(n, c) { t = t.foregroundColor(col) }
    var view: AnyView
    if n.obool("ellipsis") {
        view = AnyView(t.lineLimit(1).truncationMode(.tail))
    } else {
        view = AnyView(t.fixedSize(horizontal: false, vertical: true))
    }
    // without `center` a text lines up as the text around it does
    if n.obool("center") { view = AnyView(view.multilineTextAlignment(.center)) }
    return mods(view, n, c, scope, "text")
}

@MainActor
func buttonNode(_ n: XMap, _ c: Cx, _ scope: Scope) -> AnyView {
    let label = vText(n.get("x"), c)
    let col = colorOf(n, c) ?? Pal.brand
    let fs = CGFloat(n.onum("fs") ?? 16)
    let tap = n.oobj("tap")
    let wide = stretches(n, scope, "button")
    let b = Button(action: {
        // like a button on the web, a tap takes the focus from the text box (and closes the keyboard); an
        // icon_button leaves it, so a chat's send button keeps the keyboard open
        hideKeyboard()
        if let t = tap { Rt.run(c, t) }
    }) {
        Text(label)
            .font(.system(size: fs, weight: .semibold))
            .foregroundColor(.white)
            .multilineTextAlignment(.center)
            .padding(.horizontal, 18)
            .padding(.vertical, 11)
            .frame(maxWidth: wide ? .infinity : nil, minHeight: 44)
            .background(RoundedRectangle(cornerRadius: 12).fill(col))
            .contentShape(RoundedRectangle(cornerRadius: 12))
    }
    .buttonStyle(PressStyle())
    return mods(AnyView(b), n, c, scope, "button", clicks: false, selfStretch: true)
}

@MainActor
func chipNode(_ n: XMap, _ c: Cx, _ scope: Scope) -> AnyView {
    let col = colorOf(n, c)
    let tap = n.oobj("tap")
    let label = vText(n.get("x"), c)
    let av: AvatarD? = n.has("avatar") ? avatarData(vv(n.get("avatar"), c)) : nil
    let wide = stretches(n, scope, "chip")
    let brand = Pal.brand
    let fg = col ?? Pal.text
    let fill = col.map { $0.opacity(0.12) } ?? Pal.surface
    let stroke = col.map { $0.opacity(0.45) } ?? Pal.line
    let b = Button(action: {
        if let t = tap { Rt.run(c, t) }
    }) {
        HStack(spacing: 6) {
            if let av = av { AvatarView(d: av, size: 22, brand: brand) }
            Text(label).font(.system(size: 14)).foregroundColor(fg).lineLimit(1)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 6)
        .frame(maxWidth: wide ? .infinity : nil, minHeight: 34, alignment: .leading)
        .background(Capsule().fill(fill))
        .overlay(Capsule().stroke(stroke, lineWidth: 1))
        .contentShape(Capsule())
    }
    .buttonStyle(PressStyle())
    return mods(AnyView(b), n, c, scope, "chip", clicks: false, selfStretch: true)
}

@MainActor
func segmentedNode(_ n: XMap, _ c: Cx, _ scope: Scope) -> AnyView {
    guard let inst = c.inst else { return AnyView(EmptyView()) }
    let k = n.ostr("bind")
    var owner: Inst? = inst
    while let o = owner, !o.hasState(k) { owner = o.lex }
    let holder = owner ?? inst
    var vals: [Any?] = []
    var labels: [String] = []
    for ov in n.oarr("opts") ?? [] {
        let o = (ov as? [Any?]) ?? []
        vals.append(vv(at(o, 0), c))
        labels.append(sAt(o, 1))
    }
    let options = vals
    let cur = holder.s.get(k)
    let sel = options.firstIndex { eq($0, cur) } ?? -1
    let change = n.oobj("change")
    let pick = Binding<Int>(
        get: { sel },
        set: { i in
            guard i >= 0 && i < options.count else { return }
            Gil.lock()
            holder.s.set(k, options[i])
            Gil.unlock()
            if let ch = change { Rt.run(c, ch) }
            Rt.dirty()
        })
    let p = Picker("", selection: pick) {
        ForEach(labels.indices, id: \.self) { i in Text(labels[i]).tag(i) }
    }
    .pickerStyle(.segmented)
    .fixedSize()
    return mods(AnyView(p), n, c, scope, "segmented", clicks: false)
}

@MainActor
func emptyNode(_ n: XMap, _ c: Cx) -> AnyView {
    let title = vText(n.get("title"), c)
    let msg: String? = n.has("msg") ? vText(n.get("msg"), c) : nil
    let muted = Pal.muted
    return AnyView(
        VStack(spacing: 8) {
            XIcon(name: n.ostr("icon"), size: 48, color: muted)
            Text(title).font(.system(size: 16, weight: .semibold)).multilineTextAlignment(.center)
            if let m = msg {
                Text(m).font(.system(size: 14)).foregroundColor(muted).multilineTextAlignment(.center)
            }
        }
        .padding(32)
        .frame(maxWidth: .infinity))
}

/// `list source as x`: a paged source loads more near its end, and pulls down to refresh.
@MainActor
func listNode(_ n: XMap, _ c: Cx, _ scope: Scope, _ v: Int) -> AnyView {
    let src = vv(n.get("src"), c)
    let paged = src as? Paged
    let items = arr(src)
    let name = n.ostr("as")
    let g = gap(n, c)
    if items.isEmpty, let e = n.oobj("empty"), !(paged?.loading ?? false) {
        return mods(one(node(e, c, .col(0), v, "e")), n, c, scope, "list")
    }
    let center = n.obool("center")
    let end = n.obool("end")
    let ia: HorizontalAlignment = center ? .center : (end ? .trailing : .leading)
    var rows: [KV] = []
    var seen = Set<String>()
    for (i, x) in items.enumerated() {
        var k = keyOf(x, i)
        if !seen.insert(k).inserted { k += "#\(i)" }
        let ks = kids(n, Cx(c.inst, Fr(c.fr, [name: x])), .col(center ? 1 : (end ? 2 : 0)), v)
        let row = VStack(alignment: ia, spacing: 0) { ForEach(ks) { $0.view } }
            .frame(maxWidth: .infinity, alignment: Alignment(horizontal: ia, vertical: .center))
        rows.append(KV(id: k, view: AnyView(row)))
    }
    let loading = paged?.loading ?? false
    let count = rows.count
    let tint = Pal.brand
    if n.obool("expand") {
        let pad = padInsets(n, c)
        let lazy = LazyVStack(alignment: .leading, spacing: g) {
            ForEach(Array(rows.enumerated()), id: \.element.id) { i, r in
                r.view.onAppear {
                    if let p = paged, i >= count - 3 {
                        Gil.lock()
                        p.more()
                        Gil.unlock()
                    }
                }
            }
            if paged != nil && loading && count > 0 {
                ProgressView().tint(tint).frame(maxWidth: .infinity).padding(16)
            }
        }
        var view = AnyView(ScrollView { lazy.padding(pad) }.scrollDismissesKeyboard(.interactively))
        if let p = paged {
            if count == 0 && loading {
                view = AnyView(ProgressView().tint(tint).frame(maxWidth: .infinity, maxHeight: .infinity))
            } else {
                view = AnyView(view.refreshable {
                    Gil.lock()
                    p.load(true)
                    Gil.unlock()
                    while true {
                        try? await Task.sleep(nanoseconds: 150_000_000)
                        Gil.lock()
                        let busy = p.loading
                        Gil.unlock()
                        if !busy { break }
                    }
                })
            }
        }
        if center { view = AnyView(view.multilineTextAlignment(.center)) }
        return mods(view, n, c, scope, "list", skipPad: true)
    }
    let done = paged?.done ?? true
    let col = VStack(alignment: .leading, spacing: g) {
        ForEach(rows) { $0.view }
        if let p = paged {
            if loading {
                ProgressView().tint(tint).frame(maxWidth: .infinity).padding(16)
            } else if !done && count > 0 {
                Color.clear.frame(height: 1).onAppear {
                    Gil.lock()
                    p.more()
                    Gil.unlock()
                }
            }
        }
    }
    return mods(center ? AnyView(col.multilineTextAlignment(.center)) : AnyView(col), n, c, scope, "list")
}

// ------------------------------------------------------------ components

/// `Tile(c)`: a component, found among the nested ones first. Its root sits in the parent's column or row,
/// as on the web.
@MainActor
func compNode(_ n: XMap, _ c: Cx, _ scope: Scope, _ v: Int) -> AnyView {
    let name = n.ostr("c")
    var owner: Inst? = c.inst
    var def: XMap? = nil
    while let o = owner {
        if let d = o.comps.oobj(name) {
            def = d
            break
        }
        owner = o.lex
    }
    if def == nil { def = A.uis.oobj(name) }
    guard let d = def else { return AnyView(EmptyView()) }
    let props = XMap()
    for av in n.oarr("a") ?? [] {
        let p = (av as? [Any?]) ?? []
        props.set(sAt(p, 0), vv(at(p, 1), c))
    }
    let comp = CompView(name: name, def: d, owner: owner, props: props, scope: scope, v: v)
    return mods(AnyView(comp), n, c, scope, "component", selfStretch: true)
}

final class InstBox: ObservableObject {
    var inst: Inst? = nil

    deinit {
        let i = inst
        Gil.lock()
        i?.dead = true
        Gil.unlock()
    }
}

/// A component keeps its states while it stays on screen.
struct CompView: View {
    let name: String
    let def: XMap
    let owner: Inst?
    let props: XMap
    let scope: Scope
    let v: Int
    @StateObject private var box = InstBox()

    init(name: String, def: XMap, owner: Inst?, props: XMap, scope: Scope, v: Int) {
        self.name = name
        self.def = def
        self.owner = owner
        self.props = props
        self.scope = scope
        self.v = v
    }

    var body: some View {
        Gil.lock()
        defer { Gil.unlock() }
        let inst: Inst
        if let i = box.inst, i.name == name, !i.dead {
            i.props = props
            inst = i
        } else {
            box.inst?.dead = true
            let i = Inst(name, def, props, owner)
            i.start()
            box.inst = i
            inst = i
        }
        return renderInst(inst, scope, v)
    }
}

// ------------------------------------------------------------ text boxes

func keyboard(_ kind: String) -> UIKeyboardType {
    switch kind {
    case "email": return .emailAddress
    case "tel": return .phonePad
    case "number": return .decimalPad
    case "url": return .URL
    default: return .default
    }
}

func contentType(_ kind: String) -> UITextContentType? {
    switch kind {
    case "email": return .emailAddress
    case "password": return .password
    case "tel": return .telephoneNumber
    case "url": return .URL
    default: return nil
    }
}

/// The text a box shows: a number box keeps what is being typed ("1." on the way to 1.5) while it is still
/// the same number.
func inputText(_ cur: Any?, _ kind: String, _ draft: String?) -> String {
    if let e = cur as? Editor { return e.text }
    if kind == "number", let d = draft {
        let t = latin(d).trimmingCharacters(in: .whitespaces)
        if t.isEmpty {
            if cur == nil { return d }
        } else if let x = Double(t), let y = cur as? Double, x == y {
            return d
        } else if let s = cur as? String, s == d {
            return d
        }
    }
    return show(cur)
}

struct InputView: View {
    let n: XMap
    let c: Cx
    let v: Int
    @State private var draft: String? = nil
    @FocusState private var focused: Bool

    init(n: XMap, c: Cx, v: Int) {
        self.n = n
        self.c = c
        self.v = v
    }

    var body: some View {
        Gil.lock()
        defer { Gil.unlock() }
        guard let inst = c.inst else { return AnyView(EmptyView()) }
        let k = n.ostr("bind")
        var owner: Inst? = inst
        while let o = owner, !o.hasState(k) { owner = o.lex }
        let holder = owner ?? inst
        let kind = n.ostr("kind", "text")
        let lines = nums(n, "lines", c) ?? []
        let l0 = lines.first ?? 1
        let l1 = lines.count > 1 ? lines[1] : l0
        let lo = max(1, ti(Double(l0)))
        let hi = max(lo, ti(Double(l1)))
        let mx: Int? = n.has("max") ? ti(num(vv(n.get("max"), c))) : nil
        let readonly = n.has("readonly") && truthy(vv(n.get("readonly"), c))
        let hint = n.has("hint") ? vText(n.get("hint"), c) : ""
        let err = inst.errs[k]
        let change = n.oobj("change")
        if let ed = holder.s.get(k) as? Editor {
            ed.focus = { Task { @MainActor in focused = true } }
            ed.unfocus = { Task { @MainActor in focused = false } }
        }
        let text = Binding<String>(
            get: {
                Gil.lock()
                defer { Gil.unlock() }
                return inputText(holder.s.get(k), kind, draft)
            },
            set: { nv in
                var t = nv
                if let m = mx, t.count > m { t = String(t.prefix(m)) }
                Gil.lock()
                if let e = holder.s.get(k) as? Editor {
                    e.text = t
                    e.caret = (t as NSString).length
                } else if kind == "number" {
                    let tt = latin(t).trimmingCharacters(in: .whitespaces)
                    if tt.isEmpty {
                        holder.s.set(k, nil)
                    } else if let d = Double(tt) {
                        holder.s.set(k, d)
                    } else {
                        holder.s.set(k, t)
                    }
                } else {
                    holder.s.set(k, t)
                }
                inst.errs.removeValue(forKey: k)
                Gil.unlock()
                if kind == "number" { draft = t }
                if let ch = change { Rt.run(c, ch) }
                Rt.dirty()
            })
        let prompt = Text(hint).foregroundColor(Pal.muted)
        var field: AnyView
        if kind == "password" {
            field = AnyView(SecureField("", text: text, prompt: prompt))
        } else if hi > 1 {
            field = AnyView(TextField("", text: text, prompt: prompt, axis: .vertical).lineLimit(lo...hi))
        } else {
            field = AnyView(TextField("", text: text, prompt: prompt))
        }
        let plain = kind == "email" || kind == "url" || kind == "password"
        let errCol = Pal.err
        let ring = err != nil ? errCol : (focused ? Pal.brand : Pal.line)
        field = AnyView(
            field
                .keyboardType(keyboard(kind))
                .textContentType(contentType(kind))
                .textInputAutocapitalization(plain ? TextInputAutocapitalization.never : TextInputAutocapitalization.sentences)
                .autocorrectionDisabled(plain)
                .focused($focused)
                .disabled(readonly)
                .font(.system(size: 16))
                .foregroundColor(Pal.text)
                .padding(.horizontal, 14)
                .padding(.vertical, 11)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 12).fill(Pal.surface))
                .overlay(RoundedRectangle(cornerRadius: 12).stroke(ring, lineWidth: err != nil || focused ? 1.5 : 1)))
        return AnyView(
            VStack(alignment: .leading, spacing: 4) {
                field
                if let e = err {
                    Text(e).font(.system(size: 13)).foregroundColor(errCol)
                }
            })
    }
}

// ------------------------------------------------------------ icons, pictures, avatars

struct XIcon: View {
    let name: String
    let size: CGFloat
    let color: Color?

    var body: some View {
        Group {
            if let s = Icons.symbol(name) {
                Image(systemName: s)
                    .font(.system(size: size * 0.8))
                    .rotationEffect(.degrees(Icons.turn(name)))
                    .flipsForRightToLeftLayoutDirection(Icons.mirrored(name, s))
                    .frame(width: size, height: size)
            } else {
                Circle().frame(width: size * 0.4, height: size * 0.4).frame(width: size, height: size)
            }
        }
        .foregroundColor(color)
    }
}

@MainActor
func imageNode(_ n: XMap, _ c: Cx, _ scope: Scope) -> AnyView {
    let sv = vv(n.get("x"), c)
    let src = sv == nil ? "" : show(sv)
    let size = nums(n, "size", c)
    let ph = Pal.surfaceHigh
    let view: AnyView
    if src.isEmpty {
        let s = size?.first ?? 48
        view = AnyView(XIcon(name: "image", size: 24, color: Pal.muted).frame(width: s, height: s).background(RoundedRectangle(cornerRadius: 12).fill(ph)))
    } else {
        let w = size?.first
        let h: CGFloat? = (size?.count ?? 0) > 1 ? size?[1] : w
        view = AnyView(RemoteImage(url: resolveUrl(src), w: w, h: h, ph: ph))
    }
    return mods(view, n, c, scope, "image")
}

struct RemoteImage: View {
    let url: String
    let w: CGFloat?
    let h: CGFloat?
    let ph: Color
    @StateObject private var loader = ImgLoader()

    init(url: String, w: CGFloat?, h: CGFloat?, ph: Color) {
        self.url = url
        self.w = w
        self.h = h
        self.ph = ph
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 12)
        return Group {
            if let ui = loader.image {
                if let w = w, let h = h {
                    Image(uiImage: ui).resizable().scaledToFill().frame(width: w, height: h).clipShape(shape)
                } else {
                    Image(uiImage: ui)
                        .resizable()
                        .aspectRatio(ui.size.width / max(1, ui.size.height), contentMode: .fit)
                        .frame(maxWidth: .infinity)
                        .clipShape(shape)
                }
            } else if let w = w, let h = h {
                shape.fill(ph).frame(width: w, height: h)
            } else {
                shape.fill(ph).frame(maxWidth: .infinity).frame(height: 160)
            }
        }
        .onAppear { loader.load(url) }
        .onChange(of: url) { _, nu in loader.load(nu) }
    }
}

struct AvatarD: Equatable {
    let url: String?
    let initials: String
}

func avatarData(_ u: Any?) -> AvatarD {
    return AvatarD(url: userImage(u).map { resolveUrl($0) }, initials: initials(u))
}

func userImage(_ u: Any?) -> String? {
    guard let m = u as? XMap else { return nil }
    for k in ["avatar_url", "photo_url", "image_url", "avatar", "photo", "image", "picture"] {
        let x = m.get(k)
        if let s = x as? String, !s.isEmpty { return s }
        if let o = x as? XMap, let s = o.get("url") as? String { return s }
    }
    return nil
}

func initials(_ u: Any?) -> String {
    var n = ""
    if let s = u as? String {
        n = s
    } else if let m = u as? XMap {
        n = show(m.get("name") ?? m.get("title"))
    }
    let w = n.split(whereSeparator: { $0.isWhitespace }).map(String.init)
    let a = w.first.map { String($0.prefix(1)) } ?? "?"
    let b = w.count > 1 ? String(w[w.count - 1].prefix(1)) : ""
    return (a + b).uppercased()
}

struct AvatarView: View {
    let d: AvatarD
    let size: CGFloat
    let brand: Color
    @StateObject private var loader = ImgLoader()

    init(d: AvatarD, size: CGFloat, brand: Color) {
        self.d = d
        self.size = size
        self.brand = brand
    }

    var body: some View {
        ZStack {
            Circle().fill(brand.opacity(0.14))
            if let ui = loader.image {
                Image(uiImage: ui).resizable().scaledToFill()
            } else {
                Text(d.initials).font(.system(size: size * 0.38, weight: .semibold)).foregroundColor(brand)
            }
        }
        .frame(width: size, height: size)
        .clipShape(Circle())
        .onAppear { loader.load(d.url) }
        .onChange(of: d.url) { _, nu in loader.load(nu) }
    }
}
