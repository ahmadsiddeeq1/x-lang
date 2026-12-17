// The X app runtime for iOS: the app description, blocks, and the evaluator for its expressions and
// statements. Names are looked up when the code runs, in the order the web compiler resolves them.
import Foundation

/// The app description: app.json, written by `x build ios`.
enum A {
    static var name = ""
    static var locale = "en"
    static var region = ""
    static var timezone = "UTC"
    static var tzmin = 0
    static var api = ""
    /// `x run ios`: the dev server, which has the newest screens.
    static var dev: String? = nil
    static var rtl = false
    static var home = "/"
    static var login: String? = nil
    static var enums = XMap()
    static var fields = XMap()
    static var msgs = XMap()
    static var tr = XMap()
    static var eps: [Any?] = []
    static var consts = XMap()
    static var fns = XMap()
    static var uis = XMap()
    static var colors = XMap()
    static var natives = Set<String>()
    static var loaded = false

    static func load(_ text: String) {
        guard let j = (try? JParser.parse(text)) as? XMap else { return }
        name = j.ostr("name")
        locale = j.ostr("locale", "en")
        region = j.ostr("region")
        timezone = j.ostr("timezone", "UTC")
        tzmin = ti(j.onum("tzmin") ?? 0)
        if let d = j.get("dev") as? String { dev = d }
        if dev == nil || api.isEmpty {
            var a = j.ostr("api")
            while a.hasSuffix("/") { a.removeLast() }
            api = a
        }
        rtl = j.obool("rtl")
        home = j.ostr("home", "/")
        login = j.get("login") as? String
        enums = j.oobj("enums") ?? XMap()
        fields = j.oobj("fields") ?? XMap()
        msgs = j.oobj("msgs") ?? XMap()
        tr = j.oobj("tr") ?? XMap()
        eps = j.oarr("eps") ?? []
        consts = j.oobj("consts") ?? XMap()
        fns = j.oobj("fns") ?? XMap()
        uis = j.oobj("uis") ?? XMap()
        colors = j.oobj("colors") ?? XMap()
        natives = Set((j.oarr("natives") ?? []).compactMap { $0 as? String })
        loaded = true
    }
}

/// A screen, sheet or component on screen: its props, states and the data it loads. `lex` is the block its
/// definition sits in (a nested component sees that block's states and fns).
final class Inst {
    let id: Int
    let name: String
    let def: XMap
    var props: XMap
    let lex: Inst?
    let s = XMap()
    var loadOrder: [String] = []
    var loads: [String: Loader] = [:]
    var errs: [String: String] = [:]
    var ikeys = Set<String>()
    var dead = false
    private let params: [Any?]
    private let states: [Any?]
    let fns: XMap
    let comps: XMap
    let views: [Any?]
    private let paramNames: Set<String>
    private let stateNames: Set<String>
    private let derivedOrder: [String]
    private let derivedDefs: [String: [Any?]]

    init(_ name: String, _ def: XMap, _ props: XMap, _ lex: Inst?) {
        Rt.iid += 1
        id = Rt.iid
        self.name = name
        self.def = def
        self.props = props
        self.lex = lex
        let ps = def.oarr("p") ?? []
        let ss = def.oarr("s") ?? []
        params = ps
        states = ss
        fns = def.oobj("f") ?? XMap()
        comps = def.oobj("c") ?? XMap()
        views = def.oarr("v") ?? []
        paramNames = Set(ps.map { sAt(($0 as? [Any?]) ?? [], 0) })
        stateNames = Set(ss.map { sAt(($0 as? [Any?]) ?? [], 0) })
        var order: [String] = []
        var defs: [String: [Any?]] = [:]
        for d in def.oarr("d") ?? [] {
            guard let a = d as? [Any?] else { continue }
            let n = sAt(a, 0)
            if defs[n] == nil { order.append(n) }
            defs[n] = a
        }
        derivedOrder = order
        derivedDefs = defs
    }

    func hasParam(_ n: String) -> Bool { return paramNames.contains(n) }
    func hasState(_ n: String) -> Bool { return stateNames.contains(n) }
    func hasDerived(_ n: String) -> Bool { return derivedDefs[n] != nil }

    func isApiDerived(_ n: String) -> Bool {
        guard let d = derivedDefs[n] else { return false }
        return at(d, 2) != nil
    }

    /// States get their first values when the block is made, in order.
    func start() {
        let c = Cx(self, nil)
        for pv in params {
            let p = (pv as? [Any?]) ?? []
            let n = sAt(p, 0)
            if !props.has(n), let d = at(p, 1) {
                do {
                    let v = try Rt.now { try Interp.ev(d, c) }
                    props.set(n, v)
                } catch {
                    print("x: \(name).\(n):", errv(error).message)
                    props.set(n, nil)
                }
            }
        }
        for sv in states {
            let st = (sv as? [Any?]) ?? []
            let v = try? Rt.now { try Interp.ev(at(st, 1), c) }
            s.set(sAt(st, 0), v)
        }
    }

    func derivedValue(_ n: String) throws -> Any? {
        guard let d = derivedDefs[n] else { return nil }
        if at(d, 2) == nil { return try Rt.now { try Interp.ev(at(d, 1), Cx(self, nil)) } }
        let l: Loader
        if let x = loads[n] {
            l = x
        } else {
            let e = at(d, 1)
            let deps = aAt(d, 2)
            if let ea = e as? [Any?], sAt(ea, 0) == "api", bAt(ea, 4) {
                l = Paged(self, ea, deps)
            } else {
                l = Load(self, e, deps)
            }
            loads[n] = l
            loadOrder.append(n)
        }
        return l.get()
    }

    @discardableResult
    func setDerived(_ n: String, _ v: Any?) throws -> Bool {
        if !isApiDerived(n) { return false }
        _ = try derivedValue(n)
        loads[n]?.set(v)
        return true
    }

    /// On each render: the data whose inputs changed loads again.
    func syncLoads() {
        for n in derivedOrder where isApiDerived(n) { _ = try? derivedValue(n) }
        for n in loadOrder { loads[n]?.sync() }
    }
}

/// A scope of names: a fn's params and locals, a lambda's params, a list's item. In a list method's argument
/// (`isIt`) bare names read the item's fields first; in an enum's fn, `self` is the value.
final class Fr {
    var vars: [String: Any?]
    let up: Fr?
    let isIt: Bool
    let selfv: XEnum?

    init(_ up: Fr?, _ vars: [String: Any?] = [:], isIt: Bool = false, selfv: XEnum? = nil) {
        self.vars = vars
        self.up = up
        self.isIt = isIt
        self.selfv = selfv
    }

    func has(_ n: String) -> Bool { return vars.index(forKey: n) != nil }

    func val(_ n: String) -> Any? {
        if let v = vars[n] { return v }
        return nil
    }

    func put(_ n: String, _ v: Any?) { vars.updateValue(v, forKey: n) }
}

/// Where code runs: its block and its scopes.
struct Cx {
    let inst: Inst?
    let fr: Fr?
    init(_ inst: Inst?, _ fr: Fr?) {
        self.inst = inst
        self.fr = fr
    }
}

final class Ret: Error, @unchecked Sendable {
    let v: Any?
    init(_ v: Any?) { self.v = v }
}
struct Brk: Error {}
struct Cont: Error {}
/// A debounced action that a newer one replaced, stopped where it waited.
struct Cancelled: Error {}

private let ITEM_ARGS: Set<String> = ["count", "len", "length", "first", "map", "filter", "where", "find", "any", "all", "none", "sum", "min", "max", "avg", "sort", "order", "unique", "group", "to_map", "remove"]
private let BUILTIN_FNS: Set<String> = ["max", "min", "round", "floor", "ceil", "abs", "clamp", "compact", "time_ago", "log", "list"]
private let SERVER_FNS: Set<String> = ["given", "changed", "login", "logout", "logout_others", "revoke_tokens"]

func errv(_ e: Error?) -> XError {
    guard let e = e else { return XError("server_error", "error", 500) }
    if let x = e as? XError { return x }
    return XError("server_error", String(describing: e), 500)
}

enum Interp {
    private static var constCache: [String: Any?] = [:]

    static func reset() { constCache.removeAll() }

    static func ev(_ e0: Any?, _ c: Cx) throws -> Any? {
        guard let e = e0 else { return nil }
        if e is Bool || e is Double || e is String { return e }
        guard let a = e as? [Any?] else { return e }
        switch sAt(a, 0) {
        case "n":
            return try name(sAt(a, 1), c)
        case "s":
            return sAt(a, 1)
        case "str":
            var out = ""
            for p in aAt(a, 1) {
                if let s = p as? String {
                    out += s
                } else {
                    let v = try ev(p, c)
                    out += show(v)
                }
            }
            return out
        case "dur":
            return XDur(ti(nAt(a, 1)))
        case "re":
            return try xregex(sAt(a, 1), sAt(a, 2))
        case "enum":
            return enumVal(sAt(a, 1), sAt(a, 2))
        case "fn":
            let ps = aAt(a, 1)
            let body = at(a, 2)
            return XFn { args in
                let f = Fr(c.fr)
                for (i, p) in ps.enumerated() { f.put((p as? String) ?? "", at(args, i)) }
                return try Interp.ev(body, Cx(c.inst, f))
            }
        case "api":
            return try api(a, c, nil)
        case "noapi":
            throw XError("server_error", "no endpoint matches " + sAt(a, 1), 500)
        case "match":
            return try match(a, c)
        case "do":
            return try block(aAt(a, 1), c)
        case "list":
            let out = XList()
            for x in aAt(a, 1) {
                if let xa = x as? [Any?], sAt(xa, 0) == "..." {
                    let v = try ev(at(xa, 1), c)
                    out.a += arr(v)
                } else {
                    let v = try ev(x, c)
                    out.a.append(v)
                }
            }
            return out
        case "map":
            let out = XMap()
            for kvv in aAt(a, 1) {
                let kv = (kvv as? [Any?]) ?? []
                let v = try ev(at(kv, 1), c)
                if at(kv, 0) == nil {
                    if let m = v as? XMap {
                        for k in m.keys { out.set(k, m.get(k)) }
                    }
                } else {
                    out.set(sAt(kv, 0), v)
                }
            }
            return out
        case ".":
            let o = try ev(at(a, 1), c)
            return try member(o, sAt(a, 2))
        case "call":
            return try callExpr(a, c)
        case "idx":
            let o = try ev(at(a, 1), c)
            let i = try ev(at(a, 2), c)
            return idx(o, i)
        case "pick":
            guard let o = try ev(at(a, 1), c) else { return nil }
            let cc = Cx(c.inst, Fr(c.fr, ["it": o], isIt: true))
            let out = XMap()
            for x in aAt(a, 2) {
                let kv = (x as? [Any?]) ?? []
                let v = try ev(at(kv, 1), cc)
                out.set(sAt(kv, 0), v)
            }
            return out
        case "bin":
            return try bin(sAt(a, 1), at(a, 2), at(a, 3), c)
        case "not":
            let v = try ev(at(a, 1), c)
            return !truthy(v)
        case "neg":
            let v = try ev(at(a, 1), c)
            return xneg(v)
        case "...":
            let v = try ev(at(a, 1), c)
            return XList(arr(v))
        case "range":
            let lo = try ev(at(a, 1), c)
            let hi = try ev(at(a, 2), c)
            return xrange(lo, hi)
        case "?":
            let cond = try ev(at(a, 1), c)
            if truthy(cond) { return try ev(at(a, 2), c) }
            return try ev(at(a, 3), c)
        case "iff":
            let cond = try ev(at(a, 2), c)
            if truthy(cond) { return try ev(at(a, 1), c) }
            return nil
        case "=e":
            let v = try ev(at(a, 2), c)
            try assign(at(a, 1), v, c)
            return v
        case "desc":
            let v = try ev(at(a, 1), c)
            return Desc(v)
        case "msg":
            let args = try ev(at(a, 2), c)
            return msg(sAt(a, 1), args)
        default:
            throw XError("server_error", "unknown expression '\(sAt(a, 0))'", 500)
        }
    }

    private static func bin(_ op: String, _ x: Any?, _ y: Any?, _ c: Cx) throws -> Any? {
        switch op {
        case "and":
            let a = try ev(x, c)
            if !truthy(a) { return false }
            let b = try ev(y, c)
            return truthy(b)
        case "or":
            let a = try ev(x, c)
            if truthy(a) { return true }
            let b = try ev(y, c)
            return truthy(b)
        case "??":
            let a = try ev(x, c)
            if a != nil { return a }
            return try ev(y, c)
        default:
            break
        }
        let a = try ev(x, c)
        let b = try ev(y, c)
        switch op {
        case "==": return eq(a, b)
        case "!=": return !eq(a, b)
        case "<": return a != nil && b != nil && cmp(a, b) < 0
        case "<=": return a != nil && b != nil && cmp(a, b) <= 0
        case ">": return a != nil && b != nil && cmp(a, b) > 0
        case ">=": return a != nil && b != nil && cmp(a, b) >= 0
        case "in": return inList(a, b)
        case "not in": return !inList(a, b)
        case "+": return xadd(a, b)
        case "-": return xsub(a, b)
        case "*": return xmul(a, b)
        case "/": return try xdiv(a, b)
        case "%": return try xmod(a, b)
        default: return nil
        }
    }

    private static func match(_ a: [Any?], _ c: Cx) throws -> Any? {
        let hasSubj = at(a, 1) != nil
        var s: Any? = nil
        if hasSubj { s = try ev(at(a, 1), c) }
        for armv in aAt(a, 2) {
            let arm = (armv as? [Any?]) ?? []
            let pats = aAt(arm, 0)
            var hit = pats.isEmpty
            for p in pats {
                if hit { break }
                let pv = try ev(p, c)
                hit = hasSubj ? eq(s, pv) : truthy(pv)
            }
            if hit { return try block(aAt(arm, 1), c) }
        }
        return nil
    }

    // ------------------------------------------------------------ names

    private static func frameFind(_ n: String, _ f: Fr?) -> Fr? {
        var fr = f
        while let x = fr {
            if x.has(n) { return x }
            fr = x.up
        }
        return nil
    }

    /// A bare name: a local, then (inside a list method's argument) the item's field, then the blocks' params,
    /// states, derived values and fns, then the globals. A name that is none of these is text.
    static func name(_ n: String, _ c: Cx) throws -> Any? {
        if n == "it", let fr = frameFind("it", c.fr) { return fr.val("it") }
        var its: [Any?] = []
        var fr = c.fr
        var found = false
        var base: Any? = nil
        while let f = fr {
            if f.has(n) {
                base = f.val(n)
                found = true
                break
            }
            if f.isIt { its.append(f.val("it")) }
            fr = f.up
        }
        if !found {
            let r = try outer(n, c)
            if !(r is Missing) {
                base = r
                found = true
            }
        }
        if !found, let e = enumValue(n) {
            base = e
            found = true
        }
        var unresolved = !found
        var out: Any? = found ? base : n
        for it in its.reversed() {
            let prev = out
            if unresolved {
                out = try fo(it, n) { n }
            } else {
                out = try fo(it, n) { prev }
            }
            unresolved = false
        }
        return out
    }

    private static func enumValue(_ n: String) -> XEnum? {
        var hit: XEnum? = nil
        for t in A.enums.keys where !t.contains(".") {
            guard let v = enumVal(t, n) else { continue }
            if hit != nil { return nil }
            hit = v
        }
        return hit
    }

    private static func outer(_ n: String, _ c: Cx) throws -> Any? {
        var i = c.inst
        while let ii = i {
            if ii.hasParam(n) { return ii.props.get(n) }
            if ii.hasState(n) { return ii.s.get(n) }
            if ii.hasDerived(n) { return try ii.derivedValue(n) }
            if let f = ii.fns.oobj(n) {
                if allDefaults(f) { return try callFn(ii, f, [], nil) }
                return XFn { args in try Interp.callFn(ii, f, args, nil) }
            }
            i = ii.lex
        }
        var fr = c.fr
        while let f = fr {
            if let se = f.selfv {
                if n == "self" { return se }
                let ef = Enums.of(se.type)?.fns.oobj(n)
                let bare = ef != nil && (ef?.oarr("p")?.count ?? 0) == 0
                if n == "label" || n == "value" || se.cols.has(n) || bare { return try member(se, n) }
            }
            fr = f.up
        }
        switch n {
        case "me": return Rt.me
        case "now": return nowT()
        case "today": return today()
        case "app":
            let m = XMap()
            m.set("name", A.name)
            m.set("timezone", A.timezone)
            m.set("locale", A.locale)
            return m
        case "signed_in": return Rt.token != nil
        case "config": return XMap()
        default: break
        }
        if A.consts.has(n) {
            if let v = constCache[n] { return v }
            let v = try ev(A.consts.get(n), Cx(nil, nil))
            constCache.updateValue(v, forKey: n)
            return v
        }
        if let f = A.fns.oobj(n) {
            if allDefaults(f) { return try callFn(nil, f, [], nil) }
            return XFn { args in try Interp.callFn(nil, f, args, nil) }
        }
        if !n.contains(".") && A.enums.has(n) { return XEnumType(n) }
        return Missing.v
    }

    private static func allDefaults(_ f: XMap) -> Bool {
        guard let ps = f.oarr("p") else { return true }
        for p in ps where at((p as? [Any?]) ?? [], 1) == nil { return false }
        return true
    }

    // ------------------------------------------------------------ calls

    private static func evalPos(_ args: [Any?], _ c: Cx) throws -> [Any?] {
        var out: [Any?] = []
        for x in args {
            let v = try ev(x, c)
            out.append(v)
        }
        return out
    }

    private static func evalKw(_ kw: [Any?], _ c: Cx) throws -> XMap {
        let m = XMap()
        for x in kw {
            let kv = (x as? [Any?]) ?? []
            let v = try ev(at(kv, 1), c)
            m.set(sAt(kv, 0), v)
        }
        return m
    }

    private static func callExpr(_ a: [Any?], _ c: Cx) throws -> Any? {
        let callee = aAt(a, 1)
        let args = aAt(a, 2)
        let kw = aAt(a, 3)
        switch sAt(callee, 0) {
        case ".":
            let o = try ev(at(callee, 1), c)
            let m = sAt(callee, 2)
            let perItem = ITEM_ARGS.contains(m)
            var list: [Any?] = []
            for x0 in args {
                var x = x0
                var desc = false
                if let xa = x as? [Any?], sAt(xa, 0) == "desc" {
                    desc = true
                    x = at(xa, 1)
                }
                var v: Any?
                if perItem {
                    v = try itemFn(x, c)
                } else {
                    v = try ev(x, c)
                }
                if desc { v = Desc(v) }
                list.append(v)
            }
            if !kw.isEmpty {
                let k = try evalKw(kw, c)
                list.append(k)
            }
            return try callMember(o, m, list)
        case "n":
            return try callName(sAt(callee, 1), args, kw, c)
        default:
            let f = try ev(callee, c)
            let pos = try evalPos(args, c)
            return try callv(f, pos)
        }
    }

    /// A list method's argument, worked out per item: a lambda as it is; otherwise an expression in which bare
    /// names read the item's fields (`it` is the item).
    private static func itemFn(_ x: Any?, _ c: Cx) throws -> Any? {
        if let xa = x as? [Any?] {
            if sAt(xa, 0) == "fn" { return try ev(xa, c) }
            if sAt(xa, 0) == "n" {
                let n = sAt(xa, 1)
                if n != "it", let fr = frameFind(n, c.fr) {
                    let v = fr.val(n)
                    return XFn { args in
                        if let f = v as? XFn { return try f.call(args) }
                        return try fo(at(args, 0), n) { v }
                    }
                }
            }
        }
        return XFn { args in try Interp.ev(x, Cx(c.inst, Fr(c.fr, ["it": at(args, 0)], isIt: true))) }
    }

    private static func callName(_ n: String, _ args: [Any?], _ kw: [Any?], _ c: Cx) throws -> Any? {
        if let fr = frameFind(n, c.fr) {
            let f = fr.val(n)
            let pos = try evalPos(args, c)
            return try callv(f, pos)
        }
        var i = c.inst
        while let ii = i {
            if ii.hasParam(n) || ii.hasState(n) || ii.hasDerived(n) {
                let f = try name(n, c)
                let pos = try evalPos(args, c)
                return try callv(f, pos)
            }
            if let f = ii.fns.oobj(n) {
                let pos = try evalPos(args, c)
                let named = try evalKw(kw, c)
                return try callFn(ii, f, pos, named)
            }
            i = ii.lex
        }
        switch n {
        case "need_login":
            return Rt.needLogin()
        case "editor":
            return Editor()
        case "picker":
            let a = try evalPos(args, c)
            let lim = at(a, 1)
            let limit: Double? = lim == nil ? nil : num(lim)
            return XPicker(show(at(a, 0)), limit)
        case "t":
            let a = try evalPos(args, c)
            return msg(at(a, 0), at(a, 1))
        case "Error":
            let a = try evalPos(args, c)
            let k = try evalKw(kw, c)
            let code = show(at(a, 0))
            let sv = k.get("status") ?? at(a, 1)
            let status = sv == nil ? 400 : ti(num(sv))
            let mv = k.get("msg")
            let m = mv == nil ? msg(code, k.get("args")) : show(mv)
            return XError(code, m, status, nil, k.get("data") ?? at(a, 2))
        default:
            break
        }
        if BUILTIN_FNS.contains(n) {
            let a = try evalPos(args, c)
            return builtin(n, a)
        }
        if SERVER_FNS.contains(n) { return nil }
        if A.natives.contains(n) {
            let a = try evalPos(args, c)
            return try Natives.call(n, a)
        }
        if let f = A.fns.oobj(n) {
            let pos = try evalPos(args, c)
            let named = try evalKw(kw, c)
            return try callFn(nil, f, pos, named)
        }
        let v = try outer(n, c)
        if v is Missing { return nil }
        let pos = try evalPos(args, c)
        return try callv(v, pos)
    }

    /// A fn: params in order, named ones by name, defaults for the rest; its locals start as null. A fn sees its
    /// block, not the caller's locals.
    static func callFn(_ inst: Inst?, _ f: XMap, _ pos: [Any?], _ named: XMap?, _ selfv: XEnum? = nil) throws -> Any? {
        let fr = Fr(nil, selfv: selfv)
        let cx = Cx(inst, fr)
        for (i, pv) in (f.oarr("p") ?? []).enumerated() {
            let p = (pv as? [Any?]) ?? []
            let pn = sAt(p, 0)
            if i < pos.count {
                fr.put(pn, pos[i])
            } else if let nm = named, nm.has(pn) {
                fr.put(pn, nm.get(pn))
            } else if let d = at(p, 1) {
                let v = try ev(d, cx)
                fr.put(pn, v)
            } else {
                fr.put(pn, nil)
            }
        }
        for l in f.oarr("l") ?? [] {
            let n = (l as? String) ?? ""
            if !fr.has(n) { fr.put(n, nil) }
        }
        do {
            return try block(f.oarr("b") ?? [], cx)
        } catch let r as Ret {
            return r.v
        }
    }

    static func callEnumFn(_ selfv: XEnum, _ f: XMap, _ a: [Any?]) throws -> Any? {
        return try callFn(nil, f, a, nil, selfv)
    }

    /// An action: a tap, an event or a menu item. It sees the view's names (a list's item).
    static func runAction(_ f: XMap, _ c: Cx) throws -> Any? {
        let fr = Fr(c.fr)
        for l in f.oarr("l") ?? [] { fr.put((l as? String) ?? "", nil) }
        do {
            return try block(f.oarr("b") ?? [], Cx(c.inst, fr))
        } catch let r as Ret {
            return r.v
        }
    }

    // ------------------------------------------------------------ statements

    static func block(_ ss: [Any?], _ c: Cx) throws -> Any? {
        var last: Any? = nil
        for s in ss { last = try exec((s as? [Any?]) ?? [], c) }
        return last
    }

    private static func exec(_ s: [Any?], _ c: Cx) throws -> Any? {
        switch sAt(s, 0) {
        case "e":
            return try ev(at(s, 1), c)
        case "=":
            let ts = aAt(s, 1)
            let op = sAt(s, 2)
            let v = try ev(at(s, 3), c)
            if ts.count > 1 {
                let l = arr(v)
                for (i, t) in ts.enumerated() { try assign(t, at(l, i), c) }
                return nil
            }
            let t = at(ts, 0)
            if op == "=" {
                try assign(t, v, c)
                return nil
            }
            if let ta = t as? [Any?], sAt(ta, 0) == "." {
                let o = try ev(at(ta, 1), c)
                let k = sAt(ta, 2)
                let cur = try member(o, k)
                _ = setMember(o, k, op == "+" ? xadd(cur, v) : xsub(cur, v))
                return nil
            }
            let cur = try ev(t, c)
            try assign(t, op == "+" ? xadd(cur, v) : xsub(cur, v), c)
            return nil
        case "if":
            for armv in aAt(s, 1) {
                let arm = (armv as? [Any?]) ?? []
                let cond = try ev(at(arm, 0), c)
                if truthy(cond) { return try block(aAt(arm, 1), c) }
            }
            if at(s, 2) == nil { return nil }
            return try block(aAt(s, 2), c)
        case "for":
            let names = aAt(s, 1)
            let body = aAt(s, 3)
            let src = try ev(at(s, 2), c)
            for (x, i) in pairs(src) {
                let fr = Fr(c.fr)
                fr.put(sAt(names, 0), x)
                if names.count > 1 { fr.put(sAt(names, 1), i) }
                do {
                    _ = try block(body, Cx(c.inst, fr))
                } catch is Brk {
                    break
                } catch is Cont {
                    continue
                }
            }
            return nil
        case "ret":
            let v = try ev(at(s, 1), c)
            throw Ret(v)
        case "throw":
            let v = try ev(at(s, 1), c)
            if let e = v as? XError { throw e }
            throw XError("server_error", show(v), 500)
        case "fail":
            let code = sAt(s, 1)
            let status = at(s, 2) == nil ? 400 : ti(nAt(s, 2))
            let data = try ev(at(s, 3), c)
            let m: String
            if at(s, 4) == nil {
                let args = try ev(at(s, 5), c)
                m = msg(code, args)
            } else {
                let x = try ev(at(s, 4), c)
                m = show(x)
            }
            throw XError(code, m, status, nil, data)
        case "invalid":
            let m = msg(sAt(s, 2), nil)
            let errs = XMap()
            errs.set(sAt(s, 1), XList([m]))
            throw XError("validation_failed", m, 422, errs)
        case "try":
            do {
                return try block(aAt(s, 1), c)
            } catch {
                if error is Ret || error is Brk || error is Cont || error is Cancelled { throw error }
                let fr = Fr(c.fr)
                if at(s, 2) != nil { fr.put(sAt(s, 2), errv(error)) }
                return try block(aAt(s, 3), Cx(c.inst, fr))
            }
        case "blk":
            return try block(aAt(s, 1), c)
        case "log":
            let v = try ev(at(s, 1), c)
            print("x:", show(v))
            return nil
        case "cont":
            throw Cont()
        case "brk":
            throw Brk()
        case "go":
            let p = try ev(at(s, 1), c)
            var w: Any? = Missing.v
            if at(s, 2) != nil { w = try ev(at(s, 2), c) }
            Rt.go(show(p), w)
            return nil
        case "back":
            Rt.back()
            return nil
        case "toast":
            let v = try ev(at(s, 1), c)
            Rt.toast(trText(show(v)), false)
            return nil
        case "error":
            let v = try ev(at(s, 1), c)
            Rt.fail(c.inst, v)
            return nil
        case "copy":
            let v = try ev(at(s, 1), c)
            Rt.copy(show(v))
            return nil
        case "haptic":
            Rt.haptic(sAt(s, 1))
            return nil
        case "open":
            let props = XMap()
            for pv in aAt(s, 2) {
                let p = (pv as? [Any?]) ?? []
                let v = try ev(at(p, 1), c)
                props.set(sAt(p, 0), v)
            }
            try Rt.open(c.inst, sAt(s, 1), props)
            return nil
        case "menu":
            var items: [MenuItem] = []
            for iv in aAt(s, 1) {
                let it = (iv as? [Any?]) ?? []
                if at(it, 0) != nil {
                    let ok = try ev(at(it, 0), c)
                    if !truthy(ok) { continue }
                }
                let icon = try ev(at(it, 1), c)
                let label = try ev(at(it, 2), c)
                items.append(MenuItem(show(icon), show(label), bAt(it, 3), oAt(it, 4) ?? XMap(), c))
            }
            Rt.openMenu(items)
            return nil
        case "debounce":
            Rt.debounce(c, sAt(s, 1), ti(nAt(s, 2)), oAt(s, 3) ?? XMap())
            return nil
        default:
            return nil
        }
    }

    /// Setting a name: a local, a state, or the data a screen loaded (shown until it loads again).
    static func assign(_ t0: Any?, _ v: Any?, _ c: Cx) throws {
        guard let t = t0 as? [Any?] else { return }
        switch sAt(t, 0) {
        case "n":
            let n = sAt(t, 1)
            if let fr = frameFind(n, c.fr) {
                fr.put(n, v)
                return
            }
            var i = c.inst
            while let ii = i {
                if ii.hasState(n) {
                    ii.s.set(n, v)
                    Rt.dirty()
                    return
                }
                if ii.hasDerived(n) {
                    try ii.setDerived(n, v)
                    Rt.dirty()
                    return
                }
                i = ii.lex
            }
            c.fr?.put(n, v)
        case ".":
            let o = try ev(at(t, 1), c)
            _ = setMember(o, sAt(t, 2), v)
        case "idx":
            let o = try ev(at(t, 1), c)
            let i = try ev(at(t, 2), c)
            _ = setIndex(o, i, v)
        default:
            break
        }
    }

    // ------------------------------------------------------------ the API

    /// `get doctors/{id}(args)`: the endpoint was matched when the app was built.
    static func api(_ a: [Any?], _ c: Cx, _ extra: [(String, Any?)]?) throws -> Any? {
        guard let ep = at(A.eps, ti(nAt(a, 1))) as? XMap else { throw XError("server_error", "no such endpoint", 500) }
        let vals = try evalPos(aAt(a, 2), c)
        var data: [(String, Any?)] = []
        for d in aAt(a, 3) {
            let kv = (d as? [Any?]) ?? []
            let v = try ev(at(kv, 1), c)
            data.append((sAt(kv, 0), v))
        }
        return try Net.call(ep, vals, data, extra, bAt(a, 6))
    }
}

// ------------------------------------------------------------ the network

enum Net {
    private static let unreserved = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_.*")

    /// As a URL part: everything but letters, digits and `-_.*` escaped (spaces as %20).
    static func enc(_ s: String) -> String {
        return s.addingPercentEncoding(withAllowedCharacters: unreserved) ?? s
    }

    private static var cacheDir: URL {
        let base = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first ?? FileManager.default.temporaryDirectory
        let d = base.appendingPathComponent("x-api", isDirectory: true)
        try? FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        return d
    }

    private static func cacheFile(_ url: String) -> URL {
        var h: UInt64 = 0xcbf29ce484222325
        for b in url.utf8 {
            h ^= UInt64(b)
            h = h &* 0x100000001b3
        }
        return cacheDir.appendingPathComponent(String(h, radix: 16) + ".json")
    }

    static func forgetReplies() {
        let fm = FileManager.default
        for f in (try? fm.contentsOfDirectory(at: cacheDir, includingPropertiesForKeys: nil)) ?? [] {
            try? fm.removeItem(at: f)
        }
    }

    private static func put(_ o: inout [(String, JV)], _ k: String, _ v: JV) {
        if let i = o.firstIndex(where: { $0.0 == k }) {
            o[i] = (k, v)
        } else {
            o.append((k, v))
        }
    }

    static func call(_ ep: XMap, _ vals: [Any?], _ args: [(String, Any?)], _ extra: [(String, Any?)]?, _ auto: Bool) throws -> Any? {
        var url = A.api
        for (j, p) in (ep.oarr("u") ?? []).enumerated() {
            url += (p as? String) ?? ""
            if j < vals.count { url += enc(show(idOf(vals[j]))) }
        }
        if auto && !ep.obool("pub") && Rt.token == nil { return nil }
        var data: [(String, JV)] = []
        for (k, v) in args {
            if let p = v as? XPicker {
                // the file is read and encoded while other code runs
                let h = Gil.release()
                let s = p.dataUrl()
                Gil.reacquire(h)
                put(&data, k, s.map { JV.str($0) } ?? .null)
            } else {
                put(&data, k, toJ(v, false))
            }
        }
        for (k, v) in extra ?? [] where v != nil { put(&data, k, toJ(v, false)) }
        let method = ep.ostr("m", "GET")
        var body: Data? = nil
        if method == "GET" {
            var q: [String] = []
            for (k, v) in data {
                var s = ""
                switch v {
                case .null: continue
                case .obj, .arr: s = jtext(v)
                case .str(let t): s = t
                case .num(let d): s = fmtNum(d)
                case .bool(let b): s = b ? "true" : "false"
                }
                q.append(enc(k) + "=" + enc(s))
            }
            if !q.isEmpty { url += "?" + q.joined(separator: "&") }
        } else {
            body = Data(jtext(.obj(data)).utf8)
        }
        let offlineMsg = A.locale == "ar" ? "تعذّر الاتصال بالخادم." : "Can't reach the server. Check your connection."
        guard let u = URL(string: url) else { throw XError("network_error", offlineMsg, 0) }
        var req = URLRequest(url: u)
        req.httpMethod = method
        req.timeoutInterval = 60
        req.cachePolicy = .reloadIgnoringLocalCacheData
        req.setValue("application/json", forHTTPHeaderField: "Accept")
        req.setValue(A.locale, forHTTPHeaderField: "Accept-Language")
        if let t = Rt.token { req.setValue("Bearer " + t, forHTTPHeaderField: "Authorization") }
        if let b = body {
            req.httpBody = b
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        let reply: Reply = try Wait.forIt { done in
            URLSession.shared.dataTask(with: req) { d, r, e in
                done(Reply(data: d, status: (r as? HTTPURLResponse)?.statusCode, failed: e != nil))
            }.resume()
        }
        var code = 0
        var text = ""
        if let st = reply.status, !reply.failed {
            code = st
            text = String(decoding: reply.data ?? Data(), as: UTF8.self)
            if method == "GET" && (200...299).contains(code) { try? text.write(to: cacheFile(url), atomically: true, encoding: .utf8) }
            Rt.markOffline(false)
        } else if method == "GET", let saved = try? String(contentsOf: cacheFile(url), encoding: .utf8) {
            Rt.markOffline(true)
            code = 200
            text = saved
        } else {
            throw XError("network_error", offlineMsg, 0)
        }
        let j = try? JParser.parse(text)
        let o = j as? XMap
        if !(200...299).contains(code) {
            if code == 401 { Rt.clearAuth() }
            var ecode = o?.ostr("code") ?? ""
            if ecode.isEmpty { ecode = "server_error" }
            var m = o?.ostr("message") ?? ""
            if m.isEmpty { m = human(ecode) }
            throw XError(ecode, m, code, hyd(o?.get("errors")) as? XMap, hyd(o?.get("data")))
        }
        var out: Any? = nil
        if let o = o, o.has("next_cursor") || (o.oobj("meta")?.has("pagination") ?? false) {
            let m = XMap()
            m.set("data", hyd(o.get("data")) ?? XList())
            m.set("meta", hyd(o.get("meta")))
            m.set("next_cursor", o.get("next_cursor"))
            out = m
        } else if ep.obool("plain") {
            out = hyd(j)
        } else {
            out = hyd(o?.get("data"))
        }
        if let m = out as? XMap, let t = m.get("token") as? String, (m.get("token_type") as? String) == "Bearer" {
            Rt.setAuth(t, m.get("user"))
        }
        if ep.obool("out") { Rt.clearAuth() }
        return out
    }
}

struct Reply {
    let data: Data?
    let status: Int?
    let failed: Bool
}

// ------------------------------------------------------------ data that screens load

/// Data a block loads, again when its inputs change.
class Loader {
    weak var inst: Inst?
    let deps: [Any?]
    var loaded = false
    var loading = false
    var error: XError? = nil
    var key: String? = nil
    var epoch = -1
    var seq = 0

    init(_ inst: Inst, _ deps: [Any?]) {
        self.inst = inst
        self.deps = deps
    }

    func get() -> Any? { return nil }
    func set(_ v: Any?) {}
    func sync() {}

    func keyNow() -> String {
        guard let inst = inst else { return String(Double.random(in: 0..<1)) }
        let c = Cx(inst, nil)
        var out: [JV] = []
        do {
            for d in deps {
                let n = (d as? String) ?? ""
                let v = try Rt.now { try Interp.name(n, c) }
                out.append(toJ(prim(v), true))
            }
        } catch {
            return String(Double.random(in: 0..<1))
        }
        return jtext(.arr(out))
    }
}

/// A derived value that calls the API: loads again when its inputs change.
final class Load: Loader {
    let e: Any?
    var value: Any? = nil

    init(_ inst: Inst, _ e: Any?, _ deps: [Any?]) {
        self.e = e
        super.init(inst, deps)
    }

    override func get() -> Any? {
        if !(loaded || loading || error != nil) { sync() }
        return value
    }

    override func set(_ v: Any?) {
        seq += 1
        value = v
        loaded = true
        loading = false
        error = nil
        Rt.dirty()
    }

    override func sync() {
        let k = keyNow()
        if k != key || epoch != Rt.epoch {
            key = k
            epoch = Rt.epoch
            run()
        }
    }

    func run() {
        seq += 1
        let my = seq
        loading = true
        Rt.spawn { [self] in
            if let inst = self.inst {
                do {
                    let v = try Interp.ev(self.e, Cx(inst, nil))
                    if my == self.seq {
                        self.value = v
                        self.loaded = true
                        self.error = nil
                    }
                } catch {
                    if my == self.seq { self.error = errv(error) }
                }
            }
            if my == self.seq {
                self.loading = false
                Rt.dirty()
            }
        }
    }
}

/// `paged get ...`: pages loaded as the list scrolls.
final class Paged: Loader, XObj {
    let e: [Any?]
    var items = XList()
    var meta: Any? = nil
    var done = false
    var page = 0.0
    var cursor: Any? = nil
    var cmode = false
    private var timer = 0

    init(_ inst: Inst, _ e: [Any?], _ deps: [Any?]) {
        self.e = e
        super.init(inst, deps)
    }

    override func get() -> Any? {
        sync()
        return self
    }

    override func set(_ v: Any?) {
        items = XList(arr(v))
        Rt.dirty()
    }

    override func sync() {
        let k = keyNow()
        if k != key || epoch != Rt.epoch {
            let now = key == nil || epoch != Rt.epoch
            key = k
            epoch = Rt.epoch
            timer += 1
            if now {
                load(true)
            } else {
                // a search box: the list loads once the typing stops
                loading = true
                let t = timer
                DispatchQueue.global().asyncAfter(deadline: .now() + 0.25) { [self] in
                    Gil.lock()
                    if t == self.timer { self.load(true) }
                    Gil.unlock()
                }
            }
        }
    }

    func load(_ first: Bool) {
        seq += 1
        let my = seq
        loading = true
        if first { error = nil }
        Rt.dirty()
        Rt.spawn { [self] in
            if let inst = self.inst {
                do {
                    var extra: [(String, Any?)] = []
                    if !first {
                        if self.cmode { extra.append(("cursor", self.cursor)) } else { extra.append(("page", self.page + 1)) }
                    }
                    let r = try Interp.api(self.e, Cx(inst, nil), extra)
                    if my == self.seq && !inst.dead {
                        self.take(r, first)
                        if first, r != nil, let f = at(self.e, 5) {
                            do {
                                let fv = try Interp.ev(f, Cx(inst, nil))
                                _ = try callv(fv, [r])
                            } catch {
                                print("x: on_first:", errv(error).message)
                            }
                        }
                    }
                } catch {
                    if my == self.seq { self.error = errv(error) }
                }
            }
            if my == self.seq {
                self.loading = false
                Rt.dirty()
            }
        }
    }

    private func take(_ r: Any?, _ first: Bool) {
        var rows: [Any?] = []
        var more = false
        if let l = r as? XList {
            rows = l.a
        } else if let m = r as? XMap {
            rows = (m.get("data") as? XList)?.a ?? []
            meta = m.get("meta")
            let pg = (meta as? XMap)?.oobj("pagination")
            if m.has("next_cursor") && pg == nil {
                cmode = true
                cursor = m.get("next_cursor")
                more = cursor != nil
            } else if let pg = pg {
                page = num(pg.get("current_page"))
                more = num(pg.get("current_page")) < num(pg.get("last_page"))
            }
        }
        items = first ? XList(rows) : XList(items.a + rows)
        done = !more
        loaded = true
    }

    func more() {
        if !done && !loading && error == nil { load(false) }
    }

    func prop(_ k: String) throws -> Any? {
        switch k {
        case "items": return items
        case "meta": return meta
        case "loading": return loading
        case "error": return error
        case "refresh":
            load(true)
            return nil
        case "count", "len": return Double(items.a.count)
        case "empty": return items.a.isEmpty
        default: return listProp(items, k)
        }
    }

    func call(_ m: String, _ a: [Any?]) throws -> Any? {
        switch m {
        case "refresh":
            load(true)
            return nil
        case "insert_first":
            items = XList([at(a, 0)] + items.a)
            Rt.dirty()
            return nil
        case "remove":
            let f = at(a, 0)
            var keep: [Any?] = []
            for x in items.a {
                var hit = false
                if let g = f as? XFn {
                    let r = try g.call([x])
                    hit = truthy(r)
                } else {
                    hit = eq(x, f)
                }
                if !hit { keep.append(x) }
            }
            items = XList(keep)
            Rt.dirty()
            return nil
        default:
            return try listCall(items, m, a)
        }
    }
}

final class MenuItem: Identifiable {
    private static var next = 0
    let id: Int
    let icon: String
    let label: String
    let error: Bool
    let act: XMap
    let c: Cx

    init(_ icon: String, _ label: String, _ error: Bool, _ act: XMap, _ c: Cx) {
        MenuItem.next += 1
        id = MenuItem.next
        self.icon = icon
        self.label = label
        self.error = error
        self.act = act
        self.c = c
    }
}
