// The X app runtime for iOS: values. Every X app uses this same file; the app itself is app.json, which
// `x build ios` writes beside it. It follows the web runtime (x.js): numbers are doubles, rows are maps, and
// arithmetic with null gives null. Lists and maps are shared, as on the web: a change to one shows everywhere.
import Foundation

let DAY = 86_400_000

final class XTime { let ms: Int; init(_ ms: Int) { self.ms = ms } }
final class XDate { let days: Int; init(_ days: Int) { self.days = days } }
final class XDur { let ms: Int; init(_ ms: Int) { self.ms = ms } }
final class XEnumType { let name: String; init(_ name: String) { self.name = name } }

final class XEnum {
    let type: String
    let value: String
    let label: String
    let cols: XMap
    init(_ type: String, _ value: String, _ label: String, _ cols: XMap) {
        self.type = type
        self.value = value
        self.label = label
        self.cols = cols
    }
}

final class XError: Error, @unchecked Sendable {
    let code: String
    let message: String
    let status: Int
    let errors: XMap?
    let data: Any?
    init(_ code: String, _ message: String?, _ status: Int = 400, _ errors: XMap? = nil, _ data: Any? = nil) {
        self.code = code
        self.message = message ?? human(code)
        self.status = status
        self.errors = errors
        self.data = data
    }
}

/// A fn used as a value: a lambda, a fn given by name, a list method's argument worked out per item.
final class XFn {
    let call: ([Any?]) throws -> Any?
    init(_ call: @escaping ([Any?]) throws -> Any?) { self.call = call }
}

/// `sort(price desc)`: the argument, sorted the other way.
final class Desc {
    let f: Any?
    init(_ f: Any?) { self.f = f }
}

/// A name that isn't anything (and `go` without `with`).
final class Missing {
    static let v = Missing()
}

/// Values with members of their own: paged sources, text boxes, file pickers.
protocol XObj: AnyObject {
    func prop(_ k: String) throws -> Any?
    func call(_ m: String, _ a: [Any?]) throws -> Any?
}

/// A list.
final class XList {
    var a: [Any?]
    init(_ a: [Any?] = []) { self.a = a }
}

/// A map (a row, an object); its keys keep their order.
final class XMap {
    private(set) var keys: [String] = []
    private var vals: [Any?] = []
    private var index: [String: Int] = [:]

    init() {}

    var count: Int { return keys.count }

    func has(_ k: String) -> Bool { return index[k] != nil }

    func get(_ k: String) -> Any? {
        if let i = index[k] { return vals[i] }
        return nil
    }

    func set(_ k: String, _ v: Any?) {
        if let i = index[k] {
            vals[i] = v
            return
        }
        index[k] = keys.count
        keys.append(k)
        vals.append(v)
    }
}

// The app description (app.json) is maps and arrays: these read it.
extension XMap {
    func ostr(_ k: String, _ def: String = "") -> String { return (get(k) as? String) ?? def }
    func oobj(_ k: String) -> XMap? { return get(k) as? XMap }
    func oarr(_ k: String) -> [Any?]? { return get(k) as? [Any?] }
    func obool(_ k: String) -> Bool { return (get(k) as? Bool) ?? false }
    func onum(_ k: String) -> Double? { return get(k) as? Double }
}

func at(_ a: [Any?], _ i: Int) -> Any? {
    if i < 0 || i >= a.count { return nil }
    return a[i]
}
func sAt(_ a: [Any?], _ i: Int) -> String { return (at(a, i) as? String) ?? "" }
func aAt(_ a: [Any?], _ i: Int) -> [Any?] { return (at(a, i) as? [Any?]) ?? [] }
func oAt(_ a: [Any?], _ i: Int) -> XMap? { return at(a, i) as? XMap }
func bAt(_ a: [Any?], _ i: Int) -> Bool { return (at(a, i) as? Bool) ?? false }
func nAt(_ a: [Any?], _ i: Int) -> Double { return (at(a, i) as? Double) ?? 0 }

/// A double as an Int (Int(_:) stops the app on NaN and on numbers too big for it).
func ti(_ d: Double) -> Int {
    if d.isNaN { return 0 }
    if d >= 9.2e18 { return Int.max }
    if d <= -9.2e18 { return Int.min }
    return Int(d)
}
func idiv(_ a: Int, _ b: Int) -> Int {
    let q = a / b
    return (a % b != 0 && (a < 0) != (b < 0)) ? q - 1 : q
}
func imod(_ a: Int, _ b: Int) -> Int {
    let r = a % b
    return (r != 0 && (r < 0) != (b < 0)) ? r + b : r
}

func human(_ code: Any?) -> String {
    let s = show(code).replacingOccurrences(of: "_", with: " ")
    guard let f = s.first else { return s }
    return String(f).uppercased() + String(s.dropFirst())
}

// ------------------------------------------------------------ enums

final class EnumInfo {
    let all: [XEnum]
    let map: [String: XEnum]
    let fns: XMap
    init(_ all: [XEnum], _ map: [String: XEnum], _ fns: XMap) {
        self.all = all
        self.map = map
        self.fns = fns
    }
}

enum Enums {
    static var cache: [String: EnumInfo] = [:]

    static func clear() { cache.removeAll() }

    static func of(_ type: String) -> EnumInfo? {
        if let e = cache[type] { return e }
        guard let d = A.enums.oobj(type) else { return nil }
        let cols = d.oarr("c") ?? []
        var all: [XEnum] = []
        var map: [String: XEnum] = [:]
        for r in d.oarr("v") ?? [] {
            guard let row = r as? [Any?] else { continue }
            let c = XMap()
            let cv = aAt(row, 2)
            for (j, col) in cols.enumerated() {
                c.set((col as? String) ?? "", hyd(at(cv, j)))
            }
            let name = sAt(row, 0)
            let label = (at(row, 1) as? String) ?? human(name)
            let e = XEnum(type, name, label, c)
            all.append(e)
            map[name] = e
        }
        let info = EnumInfo(all, map, d.oobj("f") ?? XMap())
        cache[type] = info
        return info
    }
}

func enumVal(_ type: String, _ v: Any?) -> XEnum? {
    guard let e = Enums.of(type) else { return nil }
    if let x = v as? XEnum { return e.map[x.value] }
    guard let x = v else { return nil }
    return e.map[show(x)]
}

// ------------------------------------------------------------ JSON in

/// JSON as values: objects as maps (their keys in order), arrays as arrays, numbers as doubles. Replies are
/// read with hyd, which makes X lists and maps of these.
struct JParser {
    struct Bad: Error {}

    private let b: [UInt8]
    private var i = 0

    private init(_ s: String) { b = Array(s.utf8) }

    static func parse(_ s: String) throws -> Any? {
        var p = JParser(s)
        let v = try p.value()
        p.ws()
        if p.i != p.b.count { throw Bad() }
        return v
    }

    private mutating func ws() {
        while i < b.count {
            let c = b[i]
            if c == 0x20 || c == 0x0A || c == 0x0D || c == 0x09 { i += 1 } else { break }
        }
    }

    private mutating func value() throws -> Any? {
        ws()
        guard i < b.count else { throw Bad() }
        let c = b[i]
        if c == 0x7B { return try object() }
        if c == 0x5B { return try array() }
        if c == 0x22 { return try string() }
        if c == 0x74 {
            try word("true")
            return true
        }
        if c == 0x66 {
            try word("false")
            return false
        }
        if c == 0x6E {
            try word("null")
            return nil
        }
        return try number()
    }

    private mutating func word(_ w: String) throws {
        for x in w.utf8 {
            guard i < b.count, b[i] == x else { throw Bad() }
            i += 1
        }
    }

    private mutating func object() throws -> XMap {
        let m = XMap()
        i += 1
        ws()
        if i < b.count && b[i] == 0x7D {
            i += 1
            return m
        }
        while true {
            ws()
            guard i < b.count, b[i] == 0x22 else { throw Bad() }
            let k = try string()
            ws()
            guard i < b.count, b[i] == 0x3A else { throw Bad() }
            i += 1
            let v = try value()
            m.set(k, v)
            ws()
            guard i < b.count else { throw Bad() }
            if b[i] == 0x2C {
                i += 1
                continue
            }
            if b[i] == 0x7D {
                i += 1
                return m
            }
            throw Bad()
        }
    }

    private mutating func array() throws -> [Any?] {
        var out: [Any?] = []
        i += 1
        ws()
        if i < b.count && b[i] == 0x5D {
            i += 1
            return out
        }
        while true {
            let v = try value()
            out.append(v)
            ws()
            guard i < b.count else { throw Bad() }
            if b[i] == 0x2C {
                i += 1
                continue
            }
            if b[i] == 0x5D {
                i += 1
                return out
            }
            throw Bad()
        }
    }

    private mutating func hex4() throws -> UInt32 {
        guard i + 4 <= b.count else { throw Bad() }
        var v: UInt32 = 0
        for _ in 0..<4 {
            let c = b[i]
            let d: UInt32
            if c >= 0x30 && c <= 0x39 {
                d = UInt32(c - 0x30)
            } else if c >= 0x61 && c <= 0x66 {
                d = UInt32(c - 0x61) + 10
            } else if c >= 0x41 && c <= 0x46 {
                d = UInt32(c - 0x41) + 10
            } else {
                throw Bad()
            }
            v = v * 16 + d
            i += 1
        }
        return v
    }

    private mutating func string() throws -> String {
        i += 1
        let start = i
        while i < b.count && b[i] != 0x22 && b[i] != 0x5C { i += 1 }
        guard i < b.count else { throw Bad() }
        if b[i] == 0x22 {
            let s = String(decoding: b[start..<i], as: UTF8.self)
            i += 1
            return s
        }
        var buf = Array(b[start..<i])
        while i < b.count {
            let c = b[i]
            if c == 0x22 {
                i += 1
                return String(decoding: buf, as: UTF8.self)
            }
            if c != 0x5C {
                buf.append(c)
                i += 1
                continue
            }
            i += 1
            guard i < b.count else { throw Bad() }
            let e = b[i]
            i += 1
            switch e {
            case 0x22: buf.append(0x22)
            case 0x5C: buf.append(0x5C)
            case 0x2F: buf.append(0x2F)
            case 0x62: buf.append(0x08)
            case 0x66: buf.append(0x0C)
            case 0x6E: buf.append(0x0A)
            case 0x72: buf.append(0x0D)
            case 0x74: buf.append(0x09)
            case 0x75:
                var u = try hex4()
                if u >= 0xD800 && u < 0xDC00 && i + 1 < b.count && b[i] == 0x5C && b[i + 1] == 0x75 {
                    i += 2
                    let lo = try hex4()
                    if lo >= 0xDC00 && lo < 0xE000 {
                        u = 0x10000 + ((u - 0xD800) << 10) + (lo - 0xDC00)
                    } else {
                        u = 0xFFFD
                    }
                }
                let rep: Unicode.Scalar = "\u{FFFD}"
                let scalar = Unicode.Scalar(u) ?? rep
                buf.append(contentsOf: Array(String(Character(scalar)).utf8))
            default:
                throw Bad()
            }
        }
        throw Bad()
    }

    private mutating func number() throws -> Double {
        let start = i
        while i < b.count {
            let c = b[i]
            if (c >= 0x30 && c <= 0x39) || c == 0x2D || c == 0x2B || c == 0x2E || c == 0x65 || c == 0x45 {
                i += 1
            } else {
                break
            }
        }
        guard i > start, let d = Double(String(decoding: b[start..<i], as: UTF8.self)) else { throw Bad() }
        return d
    }
}

// ------------------------------------------------------------ JSON out

indirect enum JV {
    case null
    case bool(Bool)
    case num(Double)
    case str(String)
    case arr([JV])
    case obj([(String, JV)])
}

func jtext(_ j: JV) -> String {
    var s = ""
    jwrite(j, &s)
    return s
}

func jwrite(_ j: JV, _ s: inout String) {
    switch j {
    case .null:
        s += "null"
    case .bool(let b):
        s += b ? "true" : "false"
    case .num(let d):
        s += jnum(d)
    case .str(let t):
        jstr(t, &s)
    case .arr(let a):
        s += "["
        for (i, x) in a.enumerated() {
            if i > 0 { s += "," }
            jwrite(x, &s)
        }
        s += "]"
    case .obj(let o):
        s += "{"
        for (i, kv) in o.enumerated() {
            if i > 0 { s += "," }
            jstr(kv.0, &s)
            s += ":"
            jwrite(kv.1, &s)
        }
        s += "}"
    }
}

func jnum(_ d: Double) -> String {
    if d.isNaN || d.isInfinite { return "null" }
    if d == d.rounded(.down) && abs(d) < 9e15 { return String(Int64(d)) }
    return "\(d)"
}

func jstr(_ t: String, _ s: inout String) {
    s += "\""
    for u in t.unicodeScalars {
        switch u {
        case "\"": s += "\\\""
        case "\\": s += "\\\\"
        case "\n": s += "\\n"
        case "\r": s += "\\r"
        case "\t": s += "\\t"
        default:
            if u.value < 0x20 {
                let h = String(u.value, radix: 16)
                s += "\\u" + String(repeating: "0", count: 4 - h.count) + h
            } else {
                s.unicodeScalars.append(u)
            }
        }
    }
    s += "\""
}

// ------------------------------------------------------------ dates

private let isoRe = try! NSRegularExpression(pattern: "^(\\d{4})-(\\d{2})-(\\d{2})T(\\d{2}):(\\d{2})(?::(\\d{2})(?:\\.(\\d+))?)?(Z|[+-]\\d{2}:?\\d{2})$")
private let dateRe = try! NSRegularExpression(pattern: "^(\\d{4})-(\\d{2})-(\\d{2})$")

func fullRange(_ s: String) -> NSRange { return NSRange(location: 0, length: (s as NSString).length) }

/// The first match's groups (0 is the whole match), or nil when it doesn't match.
func groups(_ re: NSRegularExpression, _ s: String) -> [String?]? {
    let ns = s as NSString
    guard let m = re.firstMatch(in: s, range: fullRange(s)) else { return nil }
    var out: [String?] = []
    for g in 0..<m.numberOfRanges {
        let r = m.range(at: g)
        if r.location == NSNotFound { out.append(nil) } else { out.append(ns.substring(with: r)) }
    }
    return out
}

func daysFromCivil(_ y0: Int, _ m: Int, _ d: Int) -> Int {
    let y = m <= 2 ? y0 - 1 : y0
    let era = (y >= 0 ? y : y - 399) / 400
    let yoe = y - era * 400
    let mp = (m + 9) % 12
    let doy = (153 * mp + 2) / 5 + d - 1
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy
    return era * 146097 + doe - 719468
}

func civil(_ z0: Int) -> (Int, Int, Int) {
    let z = z0 + 719468
    let era = (z >= 0 ? z : z - 146096) / 146097
    let doe = z - era * 146097
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365
    let y = yoe + era * 400
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100)
    let mp = (5 * doy + 2) / 153
    let d = doy - (153 * mp + 2) / 5 + 1
    let m = mp < 10 ? mp + 3 : mp - 9
    return (m <= 2 ? y + 1 : y, m, d)
}

func parseTime(_ s: String) -> Int? {
    guard let g = groups(isoRe, s) else { return nil }
    func n(_ i: Int) -> Int { return Int(g[i] ?? "") ?? 0 }
    let y = n(1)
    let mo = n(2)
    let d = n(3)
    let h = n(4)
    let mi = n(5)
    let se = n(6)
    if mo < 1 || mo > 12 || d < 1 || d > 31 || h > 23 || mi > 59 || se > 60 { return nil }
    var ms = 0
    if let f = g[7] { ms = Int(String((f + "00").prefix(3))) ?? 0 }
    var off = 0
    let z = g[8] ?? "Z"
    if z != "Z" {
        let digits = String(z.dropFirst()).replacingOccurrences(of: ":", with: "")
        let oh = Int(String(digits.prefix(2))) ?? 0
        let om = Int(String(digits.dropFirst(2))) ?? 0
        off = (oh * 60 + om) * (z.hasPrefix("-") ? -1 : 1)
    }
    let days = daysFromCivil(y, mo, d)
    return ((days * 86400 + h * 3600 + mi * 60 + se) - off * 60) * 1000 + ms
}

func parseDate(_ s: String) -> XDate? {
    guard let g = groups(dateRe, s) else { return nil }
    let y = Int(g[1] ?? "") ?? 0
    let m = Int(g[2] ?? "") ?? 0
    let d = Int(g[3] ?? "") ?? 0
    let days = daysFromCivil(y, m, d)
    let c = civil(days)
    if c.0 != y || c.1 != m || c.2 != d { return nil }
    return XDate(days)
}

/// A reply's JSON as values: times, dates and enum values by the field's name.
func hyd(_ v: Any?, _ k: String? = nil) -> Any? {
    guard let v = v else { return nil }
    if let a = v as? [Any?] {
        var out: [Any?] = []
        for x in a { out.append(hyd(x, k)) }
        return XList(out)
    }
    if let o = v as? XMap {
        let m = XMap()
        for kk in o.keys { m.set(kk, hyd(o.get(kk), kk)) }
        return m
    }
    if let s = v as? String {
        if let k = k, let tags = A.fields.get(k) as? [Any?] {
            for t in tags {
                guard let t = t as? String else { continue }
                if t == "@t" {
                    if let ms = parseTime(s) { return XTime(ms) }
                } else if t == "@d" {
                    if let d = parseDate(s) { return d }
                } else if let e = enumVal(t, s) {
                    return e
                }
            }
        }
        if s.count >= 16 && s.contains("T"), let ms = parseTime(s) { return XTime(ms) }
        return s
    }
    if let i = v as? Int { return Double(i) }
    return v
}

func isoUTC(_ ms: Int) -> String {
    let secs = idiv(ms, 1000)
    let rest = imod(ms, 1000)
    let days = idiv(secs, 86400)
    let sod = imod(secs, 86400)
    let c = civil(days)
    var s = pad(c.0, 4) + "-" + p2(c.1) + "-" + p2(c.2) + "T" + p2(sod / 3600) + ":" + p2((sod % 3600) / 60) + ":" + p2(sod % 60)
    if rest != 0 { s += "." + pad(rest, 3) }
    return s + "Z"
}

func pad(_ n: Int, _ w: Int) -> String {
    let s = String(abs(n))
    let z = s.count < w ? String(repeating: "0", count: w - s.count) : ""
    return (n < 0 ? "-" : "") + z + s
}
func p2(_ n: Int) -> String { return pad(n, 2) }

/// The plain JSON a value is sent as: rows go as their id.
func toJ(_ v: Any?, _ top: Bool = true) -> JV {
    guard let v = v else { return .null }
    if let x = v as? XEnum { return .str(x.value) }
    if let x = v as? XTime { return .str(isoUTC(x.ms)) }
    if let x = v as? XDate { return .str(dateText(x.days)) }
    if let x = v as? XDur { return .num((Double(x.ms) / 1000).rounded()) }
    if let x = v as? Editor { return .str(x.text) }
    if let x = v as? XPicker {
        if let n = x.name { return .str(n) }
        return .null
    }
    if let x = v as? Double { return .num(x) }
    if let x = v as? Int { return .num(Double(x)) }
    if let x = v as? XList {
        var out: [JV] = []
        for y in x.a { out.append(toJ(y, false)) }
        return .arr(out)
    }
    if let x = v as? XMap {
        if !top, let id = x.get("id") { return toJ(id, false) }
        var out: [(String, JV)] = []
        for k in x.keys { out.append((k, toJ(x.get(k), false))) }
        return .obj(out)
    }
    if let x = v as? String { return .str(x) }
    if let x = v as? Bool { return .bool(x) }
    return .str(show(v))
}

func idOf(_ v: Any?) -> Any? {
    if let m = v as? XMap, let id = m.get("id") { return id }
    return v
}

// ------------------------------------------------------------ truth, text, equality

func truthy(_ v: Any?) -> Bool {
    guard let v = v else { return false }
    if let b = v as? Bool { return b }
    if let d = v as? Double { return d != 0 }
    if let s = v as? String { return !s.isEmpty }
    if let l = v as? XList { return !l.a.isEmpty }
    return true
}

func fmtNum(_ n: Double) -> String {
    if n.isNaN { return "NaN" }
    if n.isInfinite { return n > 0 ? "Infinity" : "-Infinity" }
    if n == n.rounded(.down) && abs(n) < 1e15 { return String(Int64(n)) }
    return "\(n)"
}

func show(_ v: Any?) -> String {
    guard let v = v else { return "" }
    if let s = v as? String { return s }
    if let d = v as? Double { return fmtNum(d) }
    if let b = v as? Bool { return b ? "true" : "false" }
    if let e = v as? XEnum { return e.value }
    if let t = v as? XTime { return fmtTime(t.ms, "Y-m-d H:i") }
    if let d = v as? XDate { return dateText(d.days) }
    if let d = v as? XDur { return durText(d.ms) }
    if let e = v as? XError { return e.message }
    if let t = v as? XEnumType { return t.name }
    if let e = v as? Editor { return e.text }
    if let p = v as? XPicker { return p.name ?? "" }
    if let l = v as? XList { return l.a.map { show($0) }.joined(separator: ", ") }
    if v is XFn { return "" }
    if let m = v as? XMap { return jtext(toJ(m, true)) }
    if let p = v as? Paged { return p.items.a.map { show($0) }.joined(separator: ", ") }
    if let r = v as? XRegex { return r.re.pattern }
    if let i = v as? Int { return String(i) }
    return "\(v)"
}

func prim(_ v: Any?) -> Any? {
    guard let v = v else { return nil }
    if let e = v as? XEnum { return e.value }
    if let t = v as? XTime { return Double(t.ms) }
    if let d = v as? XDur { return Double(d.ms) }
    if let d = v as? XDate { return Double(d.days) }
    if let e = v as? Editor { return e.text }
    if let p = v as? XPicker {
        if let u = p.url { return "#file" + u.absoluteString }
        return nil
    }
    if let i = v as? Int { return Double(i) }
    if let m = v as? XMap, let id = m.get("id") { return "#row" + show(id) }
    return v
}

func eq(_ a: Any?, _ b: Any?) -> Bool {
    let x = prim(a)
    let y = prim(b)
    if x == nil && y == nil { return true }
    guard let xx = x, let yy = y else { return false }
    if let p = xx as? Double, let q = yy as? Double { return p == q }
    if let p = xx as? String, let q = yy as? String { return p == q }
    if let p = xx as? Bool, let q = yy as? Bool { return p == q }
    if let p = xx as? XList, let q = yy as? XList {
        if p.a.count != q.a.count { return false }
        for i in 0..<p.a.count where !eq(p.a[i], q.a[i]) { return false }
        return true
    }
    if let p = xx as? XMap, let q = yy as? XMap { return jtext(toJ(p, true)) == jtext(toJ(q, true)) }
    if let p = xx as? XEnumType, let q = yy as? XEnumType { return p.name == q.name }
    if xx is Double || xx is String || xx is Bool || yy is Double || yy is String || yy is Bool { return false }
    return (xx as AnyObject) === (yy as AnyObject)
}

func cmp(_ a: Any?, _ b: Any?) -> Int {
    let x = prim(a)
    let y = prim(b)
    if x == nil && y == nil { return 0 }
    guard let xx = x else { return -1 }
    guard let yy = y else { return 1 }
    if let p = xx as? Double, let q = yy as? Double { return p < q ? -1 : (p > q ? 1 : 0) }
    if let p = xx as? String, let q = yy as? String { return p < q ? -1 : (p > q ? 1 : 0) }
    if let p = xx as? Bool, let q = yy as? Bool { return p == q ? 0 : (p ? 1 : -1) }
    let s = show(xx)
    let t = show(yy)
    return s < t ? -1 : (s > t ? 1 : 0)
}

func inList(_ a: Any?, _ b: Any?) -> Bool {
    guard let b = b else { return false }
    if let s = b as? String { return s.contains(show(a)) }
    if let p = b as? Paged { return p.items.a.contains { eq($0, a) } }
    if let l = b as? XList { return l.a.contains { eq($0, a) } }
    if let m = b as? XMap { return m.has(show(a)) }
    return false
}

func num(_ v: Any?) -> Double {
    guard let v = v else { return 0 }
    if let d = v as? Double { return d }
    if let b = v as? Bool { return b ? 1 : 0 }
    if let s = v as? String { return Double(s.trimmingCharacters(in: .whitespacesAndNewlines)) ?? 0 }
    if let i = v as? Int { return Double(i) }
    if let d = prim(v) as? Double { return d }
    return 0
}

func xadd(_ a: Any?, _ b: Any?) -> Any? {
    if a is String || (b is String && a != nil) { return show(a) + show(b) }
    guard let a = a, let b = b else { return nil }
    if let x = a as? XTime, let y = b as? XDur { return XTime(x.ms + y.ms) }
    if let x = a as? XDur, let y = b as? XTime { return XTime(x.ms + y.ms) }
    if let x = a as? XDate, let y = b as? XDur { return XDate(x.days + idiv(y.ms, DAY)) }
    if let x = a as? XDur, let y = b as? XDur { return XDur(x.ms + y.ms) }
    if let l = a as? XList {
        var out = l.a
        if let m = b as? XList { out += m.a } else { out.append(b) }
        return XList(out)
    }
    if let x = a as? XMap, let y = b as? XMap {
        let o = XMap()
        for k in x.keys { o.set(k, x.get(k)) }
        for k in y.keys { o.set(k, y.get(k)) }
        return o
    }
    return num(a) + num(b)
}

func xsub(_ a: Any?, _ b: Any?) -> Any? {
    guard let a = a, let b = b else { return nil }
    if let x = a as? XTime, let y = b as? XTime { return XDur(x.ms - y.ms) }
    if let x = a as? XTime, let y = b as? XDur { return XTime(x.ms - y.ms) }
    if let x = a as? XDate, let y = b as? XDate { return XDur((x.days - y.days) * DAY) }
    if let x = a as? XDate, let y = b as? XDur { return XDate(x.days - idiv(y.ms, DAY)) }
    if let x = a as? XDur, let y = b as? XDur { return XDur(x.ms - y.ms) }
    return num(a) - num(b)
}

func xmul(_ a: Any?, _ b: Any?) -> Any? {
    guard let a = a, let b = b else { return nil }
    if let x = a as? XDur { return XDur(ti(Double(x.ms) * num(b))) }
    if let y = b as? XDur { return XDur(ti(Double(y.ms) * num(a))) }
    return num(a) * num(b)
}

func xdiv(_ a: Any?, _ b: Any?) throws -> Any? {
    guard let a = a, let b = b else { return nil }
    if let x = a as? XDur, let y = b as? XDur {
        if y.ms == 0 { return nil }
        return Double(x.ms) / Double(y.ms)
    }
    if num(b) == 0 { throw XError("server_error", "division by zero", 500) }
    if let x = a as? XDur { return XDur(ti(Double(x.ms) / num(b))) }
    return num(a) / num(b)
}

func xmod(_ a: Any?, _ b: Any?) throws -> Any? {
    guard let a = a, let b = b else { return nil }
    let m = abs(num(b))
    if m == 0 { throw XError("server_error", "division by zero", 500) }
    return (num(a).truncatingRemainder(dividingBy: m) + m).truncatingRemainder(dividingBy: m)
}

func xneg(_ a: Any?) -> Any? {
    guard let a = a else { return nil }
    if let d = a as? XDur { return XDur(-d.ms) }
    return -num(a)
}

func xrange(_ a: Any?, _ b: Any?) -> XList {
    var out: [Any?] = []
    var i = num(a)
    let hi = num(b)
    while i <= hi && out.count < 10_000_000 {
        out.append(i)
        i += 1
    }
    return XList(out)
}

// ------------------------------------------------------------ time, in the app's zone

enum Zone {
    static var tz: TimeZone = TimeZone(identifier: A.timezone) ?? TimeZone(secondsFromGMT: A.tzmin * 60) ?? TimeZone(secondsFromGMT: 0)!

    static func offsetMs(_ utcMs: Int) -> Int {
        return tz.secondsFromGMT(for: Date(timeIntervalSince1970: Double(utcMs) / 1000)) * 1000
    }
}

func nowMs() -> Int { return Int(Date().timeIntervalSince1970 * 1000) }

func toLocal(_ ms: Int) -> Int { return ms + Zone.offsetMs(ms) }

func toUtc(_ local: Int) -> Int {
    let guess = local - Zone.offsetMs(local)
    return local - Zone.offsetMs(guess)
}

struct Parts {
    let y: Int
    let mo: Int
    let d: Int
    let h: Int
    let mi: Int
    let s: Int
    let wd: Int
}

func parts(_ localMs: Int) -> Parts {
    let secs = idiv(localMs, 1000)
    let days = idiv(secs, 86400)
    let sod = imod(secs, 86400)
    let c = civil(days)
    return Parts(y: c.0, mo: c.1, d: c.2, h: sod / 3600, mi: (sod % 3600) / 60, s: sod % 60, wd: imod(days + 3, 7) + 1)
}

final class Names {
    let dl: [String]
    let ds: [String]
    let ml: [String]
    let ms: [String]
    let am: String
    let pm: String

    static var shared = Names()

    private static func monFirst(_ a: [String]) -> [String] {
        if a.count != 7 { return a }
        return Array(a[1...]) + [a[0]]
    }

    init() {
        let en = A.locale == "en"
        let id = en ? "en_US_POSIX" : (A.region.isEmpty ? A.locale : A.locale + "_" + A.region)
        let f = DateFormatter()
        f.locale = Locale(identifier: id)
        dl = Names.monFirst(f.weekdaySymbols)
        ds = Names.monFirst(f.shortWeekdaySymbols)
        ml = f.standaloneMonthSymbols
        ms = f.shortStandaloneMonthSymbols
        am = en ? "AM" : f.amSymbol
        pm = en ? "PM" : f.pmSymbol
    }
}

func fmtLocal(_ localMs: Int, _ pattern: String) -> String {
    let p = parts(localMs)
    let n = Names.shared
    let h12 = p.h % 12 == 0 ? 12 : p.h % 12
    var out = ""
    var esc = false
    for ch in pattern {
        if esc {
            out.append(ch)
            esc = false
            continue
        }
        switch ch {
        case "\\": esc = true
        case "d": out += p2(p.d)
        case "j": out += String(p.d)
        case "D": out += n.ds.indices.contains(p.wd - 1) ? n.ds[p.wd - 1] : ""
        case "l": out += n.dl.indices.contains(p.wd - 1) ? n.dl[p.wd - 1] : ""
        case "N": out += String(p.wd)
        case "m": out += p2(p.mo)
        case "n": out += String(p.mo)
        case "M": out += n.ms.indices.contains(p.mo - 1) ? n.ms[p.mo - 1] : ""
        case "F": out += n.ml.indices.contains(p.mo - 1) ? n.ml[p.mo - 1] : ""
        case "Y": out += String(p.y)
        case "y": out += p2(p.y % 100)
        case "H": out += p2(p.h)
        case "G": out += String(p.h)
        case "h": out += p2(h12)
        case "g": out += String(h12)
        case "i": out += p2(p.mi)
        case "s": out += p2(p.s)
        case "A": out += p.h < 12 ? n.am : n.pm
        case "a": out += (p.h < 12 ? n.am : n.pm).lowercased()
        default: out.append(ch)
        }
    }
    return out
}

func fmtTime(_ ms: Int, _ pattern: String) -> String { return fmtLocal(toLocal(ms), pattern) }
func dateText(_ days: Int) -> String { return fmtLocal(days * DAY, "Y-m-d") }

func durText(_ ms: Int) -> String {
    if ms % DAY == 0 { return "\(ms / DAY)d" }
    if ms % 3_600_000 == 0 { return "\(ms / 3_600_000)h" }
    if ms % 60_000 == 0 { return "\(ms / 60_000)m" }
    if ms % 1000 == 0 { return "\(ms / 1000)s" }
    return "\(ms)ms"
}

func nowT() -> XTime { return XTime(nowMs()) }
func today() -> XDate { return XDate(idiv(toLocal(nowMs()), DAY)) }

func timeProp(_ t: XTime, _ k: String) -> Any? {
    let local = toLocal(t.ms)
    let p = parts(local)
    switch k {
    case "date": return XDate(idiv(local, DAY))
    case "year": return Double(p.y)
    case "month": return Double(p.mo)
    case "day": return Double(p.d)
    case "hour": return Double(p.h)
    case "minute": return Double(p.mi)
    case "second": return Double(p.s)
    case "weekday": return Double(p.wd)
    default: return nil
    }
}

func dateProp(_ d: XDate, _ k: String) -> Any? {
    let p = parts(d.days * DAY)
    switch k {
    case "start": return XTime(toUtc(d.days * DAY))
    case "year": return Double(p.y)
    case "month": return Double(p.mo)
    case "day": return Double(p.d)
    case "weekday": return Double(p.wd)
    case "date": return d
    default: return nil
    }
}

func durProp(_ d: XDur, _ k: String) -> Any? {
    switch k {
    case "ms": return Double(d.ms)
    case "seconds": return Double(idiv(d.ms, 1000))
    case "minutes": return Double(idiv(d.ms, 60_000))
    case "hours": return Double(idiv(d.ms, 3_600_000))
    case "days": return Double(idiv(d.ms, DAY))
    default: return nil
    }
}

func numProp(_ n: Double, _ k: String) -> Any? {
    switch k {
    case "ms": return XDur(ti(n))
    case "seconds": return XDur(ti(n * 1000))
    case "minutes": return XDur(ti(n * 60_000))
    case "hours": return XDur(ti(n * 3_600_000))
    case "days": return XDur(ti(n * Double(DAY)))
    case "abs": return abs(n)
    default: return nil
    }
}

// ------------------------------------------------------------ text

/// Arabic-Indic digits as 0-9.
func latin(_ s: String) -> String {
    var out = ""
    for u in s.unicodeScalars {
        let v = u.value
        if v >= 0x660 && v <= 0x669 {
            out.unicodeScalars.append(Unicode.Scalar(UInt8(0x30 + v - 0x660)))
        } else if v >= 0x6F0 && v <= 0x6F9 {
            out.unicodeScalars.append(Unicode.Scalar(UInt8(0x30 + v - 0x6F0)))
        } else {
            out.unicodeScalars.append(u)
        }
    }
    return out
}

final class XRegex {
    let re: NSRegularExpression
    init(_ re: NSRegularExpression) { self.re = re }
}

var reCache: [String: XRegex] = [:]

func xregex(_ src: String, _ flags: String) throws -> XRegex {
    let key = src + "/" + flags
    if let r = reCache[key] { return r }
    var o: NSRegularExpression.Options = []
    if flags.contains("i") { o.insert(.caseInsensitive) }
    if flags.contains("m") { o.insert(.anchorsMatchLines) }
    if flags.contains("s") { o.insert(.dotMatchesLineSeparators) }
    guard let re = try? NSRegularExpression(pattern: src, options: o) else {
        throw XError("server_error", "bad pattern /" + src + "/", 500)
    }
    let r = XRegex(re)
    reCache[key] = r
    return r
}

private let never = try! NSRegularExpression(pattern: "(?!)")

func toRegex(_ v: Any?) -> NSRegularExpression {
    if let r = v as? XRegex { return r.re }
    return (try? NSRegularExpression(pattern: NSRegularExpression.escapedPattern(for: show(v)))) ?? never
}

func reReplace(_ re: NSRegularExpression, _ s: String, _ with: String) -> String {
    return re.stringByReplacingMatches(in: s, range: fullRange(s), withTemplate: NSRegularExpression.escapedTemplate(for: with))
}

func reSplit(_ re: NSRegularExpression, _ s: String) -> [String] {
    let ns = s as NSString
    var out: [String] = []
    var last = 0
    for m in re.matches(in: s, range: fullRange(s)) {
        if m.range.length == 0 { continue }
        out.append(ns.substring(with: NSRange(location: last, length: m.range.location - last)))
        last = m.range.location + m.range.length
    }
    out.append(ns.substring(from: last))
    return out
}

func firstMatch(_ re: NSRegularExpression, _ s: String) -> String? {
    guard let m = re.firstMatch(in: s, range: fullRange(s)) else { return nil }
    return (s as NSString).substring(with: m.range)
}

/// A text's characters as code points, as the other runtimes count them.
func cps(_ s: String) -> [String] { return s.unicodeScalars.map { String($0) } }

func trimEnd(_ s: String) -> String {
    var t = Substring(s)
    while let l = t.last, l.isWhitespace { t = t.dropLast() }
    return String(t)
}

func isDigit(_ c: Character) -> Bool { return c >= "0" && c <= "9" }

private let intRe = try! NSRegularExpression(pattern: "^[+-]?\\d+")
private let numRe = try! NSRegularExpression(pattern: "^[+-]?(\\d+\\.?\\d*|\\.\\d+)([eE][+-]?\\d+)?")

func textProp(_ s: String, _ k: String) -> Any? {
    switch k {
    case "trim": return s.trimmingCharacters(in: .whitespacesAndNewlines)
    case "lower": return s.lowercased()
    case "upper": return s.uppercased()
    case "len", "length", "count": return Double(s.unicodeScalars.count)
    case "digits": return String(latin(s).filter { isDigit($0) })
    case "as_int":
        let t = latin(s).trimmingCharacters(in: .whitespacesAndNewlines)
        if let m = firstMatch(intRe, t) { return Double(m) }
        return nil
    case "as_num":
        let t = latin(s).trimmingCharacters(in: .whitespacesAndNewlines)
        if let m = firstMatch(numRe, t) { return Double(m) }
        return nil
    case "as_phone":
        let d = String(latin(s).filter { isDigit($0) || $0 == "+" })
        if d.filter({ isDigit($0) }).count >= 7 { return d }
        return nil
    case "empty": return s.isEmpty
    case "first": return cps(s).first
    case "last": return cps(s).last
    default: return nil
    }
}

func textCall(_ s: String, _ m: String, _ a: [Any?]) throws -> Any? {
    switch m {
    case "contains": return s.contains(show(at(a, 0)))
    case "starts": return s.hasPrefix(show(at(a, 0)))
    case "ends": return s.hasSuffix(show(at(a, 0)))
    case "cut":
        let n = at(a, 0) == nil ? 80 : max(0, ti(num(at(a, 0))))
        let cs = cps(s)
        if cs.count <= n { return s }
        return trimEnd(cs.prefix(max(0, n - 1)).joined()) + "…"
    case "split":
        let d = at(a, 0)
        var parts: [String]
        if let r = d as? XRegex {
            parts = reSplit(r.re, s)
        } else if show(d).isEmpty {
            parts = cps(s)
        } else {
            parts = s.components(separatedBy: show(d))
        }
        return XList(parts.map { $0 as Any? })
    case "matches":
        let r = at(a, 0)
        if let x = r as? XRegex { return x.re.firstMatch(in: s, range: fullRange(s)) != nil }
        return s.contains(show(r))
    case "match":
        guard let x = at(a, 0) as? XRegex, let g = groups(x.re, s) else { return nil }
        if g.count > 1 { return XList(g.dropFirst().map { $0 as Any? }) }
        return XList([g[0] as Any?])
    case "replace": return reReplace(toRegex(at(a, 0)), s, show(at(a, 1)))
    case "format": return s
    default: return textProp(s, m)
    }
}

// ------------------------------------------------------------ lists

func arr(_ v: Any?) -> [Any?] {
    guard let v = v else { return [] }
    if let l = v as? XList { return l.a }
    if let p = v as? Paged { return p.items.a }
    if let t = v as? XEnumType { return (Enums.of(t.name)?.all ?? []).map { $0 as Any? } }
    if let s = v as? String { return cps(s).map { $0 as Any? } }
    if let m = v as? XMap {
        if let d = m.get("data") as? XList { return d.a }
        return m.keys.map { k in XList([k, m.get(k)]) as Any? }
    }
    return [v]
}

/// What `for a, b in xs` reads: an item and its index, or a map's key and value.
func pairs(_ v: Any?) -> [(Any?, Any?)] {
    if let m = v as? XMap, !(m.get("data") is XList) {
        return m.keys.map { k -> (Any?, Any?) in (k, m.get(k)) }
    }
    var out: [(Any?, Any?)] = []
    for (i, x) in arr(v).enumerated() { out.append((x, Double(i))) }
    return out
}

func callv(_ f: Any?, _ a: [Any?]) throws -> Any? {
    if let fn = f as? XFn { return try fn.call(a) }
    return nil
}

func valOf(_ fn: XFn?, _ x: Any?, _ i: Int) throws -> Any? {
    if let f = fn { return try f.call([x, Double(i)]) }
    return x
}

func listProp(_ o: XList, _ k: String) -> Any? {
    let a = o.a
    switch k {
    case "count", "len", "length": return Double(a.count)
    case "first": return a.first ?? nil
    case "last": return a.last ?? nil
    case "empty": return a.isEmpty
    case "sum": return a.reduce(0.0) { $0 + num(prim($1)) }
    case "max":
        var m: Any? = nil
        for x in a where m == nil || cmp(x, m) > 0 { m = x }
        return m
    case "min":
        var m: Any? = nil
        for x in a where m == nil || cmp(x, m) < 0 { m = x }
        return m
    case "avg":
        if a.isEmpty { return nil }
        return a.reduce(0.0) { $0 + num(prim($1)) } / Double(a.count)
    case "unique": return uniq(a, a)
    case "shuffle": return XList(a.shuffled())
    case "reverse": return XList(Array(a.reversed()))
    case "flat":
        var out: [Any?] = []
        for x in a {
            if let l = x as? XList { out += l.a } else { out.append(x) }
        }
        return XList(out)
    case "items", "data": return o
    default: return nil
    }
}

func uniq(_ o: [Any?], _ keys: [Any?]) -> XList {
    var seen = Set<String>()
    var out: [Any?] = []
    for (i, x) in o.enumerated() where seen.insert(jtext(toJ(prim(keys[i]), true))).inserted {
        out.append(x)
    }
    return XList(out)
}

func listCall(_ o: XList, _ m: String, _ a: [Any?]) throws -> Any? {
    let f = at(a, 0)
    var fv = f
    if let d = f as? Desc { fv = d.f }
    let fn = fv as? XFn
    let xs = o.a
    switch m {
    case "map":
        var out: [Any?] = []
        for (i, x) in xs.enumerated() { try out.append(valOf(fn, x, i)) }
        return XList(out)
    case "filter", "where":
        var out: [Any?] = []
        for (i, x) in xs.enumerated() {
            let keep = try valOf(fn, x, i)
            if truthy(keep) { out.append(x) }
        }
        return XList(out)
    case "find":
        for x in xs {
            if let g = fn {
                let r = try g.call([x])
                if truthy(r) { return x }
            } else if eq(x, f) {
                return x
            }
        }
        return nil
    case "any":
        guard let g = fn else { return !xs.isEmpty }
        for x in xs {
            let r = try g.call([x])
            if truthy(r) { return true }
        }
        return false
    case "all":
        for x in xs {
            let r = try valOf(fn, x, 0)
            if !truthy(r) { return false }
        }
        return true
    case "none":
        guard let g = fn else { return xs.isEmpty }
        for x in xs {
            let r = try g.call([x])
            if truthy(r) { return false }
        }
        return true
    case "count", "len":
        guard let g = fn else { return Double(xs.count) }
        var n = 0
        for x in xs {
            let r = try g.call([x])
            if truthy(r) { n += 1 }
        }
        return Double(n)
    case "sum", "avg":
        if m == "avg" && xs.isEmpty { return nil }
        var s = 0.0
        for (i, x) in xs.enumerated() {
            let r = try valOf(fn, x, i)
            s += num(prim(r))
        }
        return m == "avg" ? s / Double(xs.count) : s
    case "max", "min":
        if xs.isEmpty { return nil }
        var bestv: Any? = nil
        for (i, x) in xs.enumerated() {
            let v = try valOf(fn, x, i)
            let better = m == "max" ? cmp(v, bestv) > 0 : cmp(v, bestv) < 0
            if bestv == nil || better { bestv = v }
        }
        return bestv
    case "first":
        guard let g = fn else { return xs.first ?? nil }
        for x in xs {
            let r = try g.call([x])
            if truthy(r) { return x }
        }
        return nil
    case "last":
        guard let g = fn else { return xs.last ?? nil }
        for x in xs.reversed() {
            let r = try g.call([x])
            if truthy(r) { return x }
        }
        return nil
    case "sort", "order":
        let dir = f is Desc ? -1 : 1
        var keys: [Any?] = []
        for (i, x) in xs.enumerated() { try keys.append(valOf(fn, x, i)) }
        let order = Array(0..<xs.count).sorted { p, q in
            let c = cmp(keys[p], keys[q]) * dir
            return c != 0 ? c < 0 : p < q
        }
        return XList(order.map { xs[$0] })
    case "unique":
        var keys: [Any?] = []
        for (i, x) in xs.enumerated() { try keys.append(valOf(fn, x, i)) }
        return uniq(xs, keys)
    case "take", "limit":
        return XList(Array(xs.prefix(max(0, ti(num(f))))))
    case "skip":
        return XList(Array(xs.dropFirst(max(0, ti(num(f))))))
    case "group":
        var order: [String] = []
        var gs: [String: XMap] = [:]
        for (i, x) in xs.enumerated() {
            let k = try valOf(fn, x, i)
            let kk = jtext(toJ(prim(k), true))
            if gs[kk] == nil {
                let g = XMap()
                g.set("key", k)
                g.set("items", XList())
                gs[kk] = g
                order.append(kk)
            }
            (gs[kk]?.get("items") as? XList)?.a.append(x)
        }
        return XList(order.map { gs[$0] as Any? })
    case "to_map":
        let r = XMap()
        let vf = at(a, 1) as? XFn
        for (i, x) in xs.enumerated() {
            let k = try valOf(fn, x, i)
            if let g = vf {
                let v = try g.call([x])
                r.set(show(k), v)
            } else {
                r.set(show(k), x)
            }
        }
        return r
    case "join":
        return xs.map { show($0) }.joined(separator: f == nil ? ", " : show(f))
    case "add", "push":
        o.a.append(f)
        Rt.dirty()
        return o
    case "remove":
        var i = o.a.count - 1
        while i >= 0 {
            let x = o.a[i]
            var hit = false
            if let g = fn {
                let r = try g.call([x])
                hit = truthy(r)
            } else {
                hit = eq(x, f)
            }
            if hit { o.a.remove(at: i) }
            i -= 1
        }
        Rt.dirty()
        return o
    case "contains", "has": return xs.contains { eq($0, f) }
    case "index": return Double(xs.firstIndex { eq($0, f) } ?? -1)
    case "reverse": return XList(Array(xs.reversed()))
    case "shuffle": return XList(xs.shuffled())
    case "flat": return listProp(o, "flat")
    default: throw XError("server_error", "lists have no '" + m + "'", 500)
    }
}

// ------------------------------------------------------------ members and calls on values

func member(_ o: Any?, _ k: String) throws -> Any? {
    guard let o = o else { return nil }
    if let l = o as? XList { return listProp(l, k) }
    if let s = o as? String { return textProp(s, k) }
    if let d = o as? Double { return numProp(d, k) }
    if o is Bool || o is XFn { return nil }
    if let e = o as? XEnum {
        if k == "value" { return e.value }
        if k == "label" { return e.label }
        if e.cols.has(k) { return e.cols.get(k) }
        if let f = Enums.of(e.type)?.fns.oobj(k) { return try Interp.callEnumFn(e, f, []) }
        return nil
    }
    if let t = o as? XEnumType {
        if k == "all" { return XList((Enums.of(t.name)?.all ?? []).map { $0 as Any? }) }
        return enumVal(t.name, k)
    }
    if let t = o as? XTime { return timeProp(t, k) }
    if let d = o as? XDate { return dateProp(d, k) }
    if let d = o as? XDur { return durProp(d, k) }
    if let x = o as? XObj { return try x.prop(k) }
    if let e = o as? XError {
        switch k {
        case "message": return e.message
        case "code": return e.code
        case "status": return Double(e.status)
        case "errors": return e.errors
        case "data": return e.data
        case "success": return false
        default: return nil
        }
    }
    if let m = o as? XMap { return m.get(k) }
    return nil
}

/// A bare name inside a list method's argument: the item's field when it has one, else what the name means outside.
func fo(_ it: Any?, _ name: String, _ outer: () throws -> Any?) throws -> Any? {
    if let e = it as? XEnum {
        let isFn = Enums.of(e.type)?.fns.has(name) ?? false
        if name == "value" || name == "label" || e.cols.has(name) || isFn { return try member(e, name) }
    } else if let m = it as? XMap, m.has(name) {
        return m.get(name)
    }
    return try outer()
}

func callMember(_ o: Any?, _ m: String, _ a: [Any?]) throws -> Any? {
    guard let o = o else { return nil }
    if let l = o as? XList { return try listCall(l, m, a) }
    if let s = o as? String { return try textCall(s, m, a) }
    if let t = o as? XTime, m == "format" { return fmtTime(t.ms, show(at(a, 0))) }
    if let d = o as? XDate, m == "format" { return fmtLocal(d.days * DAY, show(at(a, 0))) }
    if let t = o as? XEnumType, m == "parse" { return enumVal(t.name, show(at(a, 0))) }
    if let e = o as? XEnum, let f = Enums.of(e.type)?.fns.oobj(m) { return try Interp.callEnumFn(e, f, a) }
    if let x = o as? XObj { return try x.call(m, a) }
    if let map = o as? XMap {
        if let f = map.get(m) as? XFn { return try f.call(a) }
        if m == "out" { return map }
    }
    throw XError("server_error", "'" + m + "' isn't available in the apps", 500)
}

func idx(_ o0: Any?, _ i: Any?) -> Any? {
    var o = o0
    if let p = o0 as? Paged { o = p.items }
    guard let ov = o else { return nil }
    if let l = ov as? XList {
        let n = ti(num(i))
        return at(l.a, n < 0 ? l.a.count + n : n)
    }
    if let s = ov as? String {
        let cs = cps(s)
        let n = ti(num(i))
        let k = n < 0 ? cs.count + n : n
        if k < 0 || k >= cs.count { return nil }
        return cs[k]
    }
    if let m = ov as? XMap { return m.get(show(i)) }
    return nil
}

@discardableResult
func setMember(_ o: Any?, _ k: String, _ v: Any?) -> Any? {
    if let e = o as? Editor, k == "text" {
        e.text = show(v)
    } else if let m = o as? XMap {
        m.set(k, v)
    }
    Rt.dirty()
    return v
}

@discardableResult
func setIndex(_ o: Any?, _ i: Any?, _ v: Any?) -> Any? {
    if let l = o as? XList {
        let n = ti(num(i))
        if n >= 0 && n < l.a.count {
            l.a[n] = v
        } else if n == l.a.count {
            l.a.append(v)
        }
    } else if let m = o as? XMap {
        m.set(show(i), v)
    }
    Rt.dirty()
    return v
}

// ------------------------------------------------------------ built-in fns

func best(_ items: [Any?], _ sign: Int) -> Any? {
    var b: Any? = nil
    for x in items where x != nil && (b == nil || cmp(x, b) * sign > 0) { b = x }
    return b
}

func builtin(_ n: String, _ a: [Any?]) -> Any? {
    switch n {
    case "max": return best(a.count == 1 ? arr(a[0]) : a, 1)
    case "min": return best(a.count == 1 ? arr(a[0]) : a, -1)
    case "round":
        guard let x = at(a, 0) else { return nil }
        let k = pow(10.0, num(at(a, 1)))
        return (num(x) * k + 0.5).rounded(.down) / k
    case "floor":
        guard let x = at(a, 0) else { return nil }
        return num(x).rounded(.down)
    case "ceil":
        guard let x = at(a, 0) else { return nil }
        return num(x).rounded(.up)
    case "abs":
        guard let x = at(a, 0) else { return nil }
        if let d = x as? XDur { return XDur(abs(d.ms)) }
        return abs(num(x))
    case "clamp":
        let x = at(a, 0)
        if cmp(x, at(a, 1)) < 0 { return at(a, 1) }
        if cmp(x, at(a, 2)) > 0 { return at(a, 2) }
        return x
    case "compact": return compactNum(num(at(a, 0)))
    case "time_ago":
        if let t = at(a, 0) as? XTime { return timeAgo(t) }
        return nil
    case "log":
        print("x:", a.map { show($0) }.joined(separator: " "))
        return nil
    case "list": return XList(a)
    default: return nil
    }
}

func compactNum(_ x: Double) -> String {
    let a = abs(x)
    var v = 0.0
    var s = ""
    if a >= 1e9 {
        v = x / 1e9
        s = "B"
    } else if a >= 1e6 {
        v = x / 1e6
        s = "M"
    } else if a >= 1e3 {
        v = x / 1e3
        s = "K"
    } else {
        return fmtNum(x)
    }
    return fmtNum((v * 10).rounded(.down) / 10) + s
}

func timeAgo(_ t: XTime) -> String {
    let s = (nowMs() - t.ms) / 1000
    if A.locale == "ar" {
        if s < 60 { return "الآن" }
        if s < 3600 { return "قبل \(s / 60) د" }
        if s < 86400 { return "قبل \(s / 3600) س" }
        if s < 86400 * 7 { return "قبل \(s / 86400) ي" }
        if s < 86400 * 365 { return "قبل \(s / (86400 * 7)) أ" }
        return "قبل \(s / (86400 * 365)) سنة"
    }
    if s < 60 { return "now" }
    if s < 3600 { return "\(s / 60)m" }
    if s < 86400 { return "\(s / 3600)h" }
    if s < 86400 * 7 { return "\(s / 86400)d" }
    if s < 86400 * 365 { return "\(s / (86400 * 7))w" }
    return "\(s / (86400 * 365))y"
}

private let msgRe = try! NSRegularExpression(pattern: "\\{(\\w+)\\}")

func msg(_ key: Any?, _ args: Any?) -> String {
    let k = show(key)
    if !A.msgs.has(k) { return human(k) }
    let tpl = (A.msgs.get(k) as? String) ?? ""
    let ns = tpl as NSString
    var out = ""
    var last = 0
    for m in msgRe.matches(in: tpl, range: fullRange(tpl)) {
        out += ns.substring(with: NSRange(location: last, length: m.range.location - last))
        let name = ns.substring(with: m.range(at: 1))
        if let am = args as? XMap, am.has(name) {
            out += show(am.get(name))
        } else {
            out += ns.substring(with: m.range)
        }
        last = m.range.location + m.range.length
    }
    out += ns.substring(from: last)
    return out
}

func trText(_ text: String) -> String { return (A.tr.get(text) as? String) ?? text }

// ------------------------------------------------------------ text boxes and files

/// `state draft = editor()`: a text box's text and cursor.
final class Editor: XObj {
    var text = ""
    var caret = -1
    var moved = 0
    var focus: (() -> Void)? = nil
    var unfocus: (() -> Void)? = nil

    private func caretPos() -> Int {
        let n = (text as NSString).length
        return caret < 0 || caret > n ? n : caret
    }

    func prop(_ k: String) throws -> Any? {
        switch k {
        case "text": return text
        case "before_cursor": return (text as NSString).substring(to: caretPos())
        case "clear", "focus", "unfocus": return try call(k, [])
        default: return nil
        }
    }

    func call(_ m: String, _ a: [Any?]) throws -> Any? {
        switch m {
        case "clear":
            text = ""
            caret = 0
            moved += 1
            Rt.dirty()
            return nil
        case "focus":
            focus?()
            return nil
        case "unfocus":
            unfocus?()
            return nil
        case "replace_before_cursor":
            let pos = caretPos()
            let ns = text as NSString
            let before = reReplace(toRegex(at(a, 0)), ns.substring(to: pos), show(at(a, 1)))
            text = before + ns.substring(from: pos)
            caret = (before as NSString).length
            moved += 1
            Rt.dirty()
            focus?()
            return nil
        default:
            return try textCall(text, m, a)
        }
    }
}

func sizeText(_ n: Int) -> String {
    if n >= 1_048_576 { return fmtNum((Double(n) / 1_048_576 * 10).rounded() / 10) + " MB" }
    if n >= 1024 { return String(Int((Double(n) / 1024).rounded())) + " KB" }
    return String(n) + " B"
}

struct PickedFile {
    let url: URL
    let name: String
    let size: Int
    let type: String
}

/// `state photo = picker("image/png", 5MB)`: a file the person picks; an API call sends it.
final class XPicker: XObj {
    let accept: String
    let limit: Double?
    var url: URL? = nil
    var name: String? = nil
    var size = 0
    var type: String? = nil

    init(_ accept: String, _ limit: Double?) {
        self.accept = accept
        self.limit = limit
    }

    func prop(_ k: String) throws -> Any? {
        switch k {
        case "picked": return url != nil
        case "name": return name
        case "size":
            if url == nil { return nil }
            return Double(size)
        case "type": return type
        case "url": return url?.absoluteString
        case "clear", "pick": return try call(k, [])
        default: return nil
        }
    }

    func call(_ m: String, _ a: [Any?]) throws -> Any? {
        switch m {
        case "clear":
            url = nil
            name = nil
            size = 0
            type = nil
            Rt.dirty()
            return nil
        case "pick":
            guard let f = try Rt.pickFile(accept.isEmpty ? "*/*" : accept) else { return false }
            if let mx = limit, Double(f.size) > mx {
                let t = sizeText(ti(mx))
                Rt.toast(A.locale == "ar" ? "الملف أكبر من " + t + "." : "The file is larger than " + t + ".", true)
                return false
            }
            url = f.url
            name = f.name
            size = f.size
            type = f.type
            Rt.dirty()
            return true
        default:
            return nil
        }
    }

    /// The file as the API reads one: `data:<type>;name=<name>;base64,...`.
    func dataUrl() -> String? {
        guard let u = url, let data = try? Data(contentsOf: u) else { return nil }
        let n = Net.enc(name ?? "file")
        return "data:" + (type ?? "application/octet-stream") + ";name=" + n + ";base64," + data.base64EncodedString()
    }
}
