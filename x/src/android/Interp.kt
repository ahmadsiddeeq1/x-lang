// The X app runtime for Android: the app description, blocks, and the evaluator for its expressions and
// statements. Names are looked up when the code runs, in the order the web compiler resolves them.
package x.app

import android.content.Context
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import kotlin.coroutines.Continuation
import kotlin.coroutines.startCoroutine

/** The app description: `assets/app.json`, written by `x build android`. */
object A {
    lateinit var j: JSONObject
    var name = ""
    var locale = "en"
    var region = ""
    var timezone = "UTC"
    var tzmin = 0
    var api = ""
    /** `x run android`: the dev server, which has the newest screens. */
    var dev: String? = null
    var rtl = false
    var home = "/"
    var login: String? = null
    var enums = JSONObject()
    var fields = JSONObject()
    var msgs = JSONObject()
    var tr = JSONObject()
    var eps = JSONArray()
    var consts = JSONObject()
    var fns = JSONObject()
    var uis = JSONObject()
    var colors = JSONObject()
    val natives = HashSet<String>()
    val loaded get() = ::j.isInitialized

    fun load(text: String) {
        j = JSONObject(text)
        name = j.optString("name")
        locale = j.optString("locale", "en")
        region = j.optString("region", "")
        timezone = j.optString("timezone", "UTC")
        tzmin = j.optInt("tzmin", 0)
        if (!j.isNull("dev") && j.has("dev")) dev = j.getString("dev")
        if (dev == null || api.isEmpty()) api = j.optString("api", "").trimEnd('/')
        rtl = j.optBoolean("rtl", false)
        home = j.optString("home", "/")
        login = if (j.isNull("login")) null else j.optString("login")
        enums = j.optJSONObject("enums") ?: JSONObject()
        fields = j.optJSONObject("fields") ?: JSONObject()
        msgs = j.optJSONObject("msgs") ?: JSONObject()
        tr = j.optJSONObject("tr") ?: JSONObject()
        eps = j.optJSONArray("eps") ?: JSONArray()
        consts = j.optJSONObject("consts") ?: JSONObject()
        fns = j.optJSONObject("fns") ?: JSONObject()
        uis = j.optJSONObject("uis") ?: JSONObject()
        colors = j.optJSONObject("colors") ?: JSONObject()
        natives.clear()
        j.optJSONArray("natives")?.let { for (i in 0 until it.length()) natives.add(it.getString(i)) }
    }
}

fun jv(x: Any?): Any? = if (x == JSONObject.NULL) null else x

/** A screen, sheet or component on screen: its props, states and the data it loads. `lex` is the block its
 * definition sits in (a nested component sees that block's states and fns). */
class Inst(val name: String, val def: JSONObject, var props: MutableMap<String, Any?>, val lex: Inst?) {
    val id = ++Rt.iid
    val s = HashMap<String, Any?>()
    val loads = LinkedHashMap<String, Loader>()
    val errs = HashMap<String, String>()
    val ikeys = HashSet<String>()
    var dead = false
    private val params = def.optJSONArray("p") ?: JSONArray()
    private val states = def.optJSONArray("s") ?: JSONArray()
    private val derived = def.optJSONArray("d") ?: JSONArray()
    val fns: JSONObject = def.optJSONObject("f") ?: JSONObject()
    val comps: JSONObject = def.optJSONObject("c") ?: JSONObject()
    val views: JSONArray = def.optJSONArray("v") ?: JSONArray()
    private val paramNames = (0 until params.length()).map { params.getJSONArray(it).getString(0) }.toSet()
    private val stateNames = (0 until states.length()).map { states.getJSONArray(it).getString(0) }.toSet()
    private val derivedDefs = (0 until derived.length()).associate { derived.getJSONArray(it).let { d -> d.getString(0) to d } }

    fun hasParam(n: String) = n in paramNames
    fun hasState(n: String) = n in stateNames
    fun hasDerived(n: String) = derivedDefs.containsKey(n)
    fun isApiDerived(n: String) = derivedDefs[n]?.let { !it.isNull(2) } == true

    /** States get their first values when the block is made, in order. */
    fun start() {
        for (i in 0 until params.length()) {
            val p = params.getJSONArray(i)
            val n = p.getString(0)
            if (!props.containsKey(n) && !p.isNull(1)) props[n] = Rt.now { Interp.ev(p.get(1), Cx(this, null)) }
        }
        for (i in 0 until states.length()) {
            val st = states.getJSONArray(i)
            s[st.getString(0)] = try { Rt.now { Interp.ev(st.get(1), Cx(this, null)) } } catch (e: Exception) { null }
        }
    }

    fun derivedValue(n: String): Any? {
        val d = derivedDefs[n] ?: return null
        if (d.isNull(2)) return Rt.now { Interp.ev(d.get(1), Cx(this, null)) }
        val l = loads.getOrPut(n) {
            val e = d.get(1)
            if (e is JSONArray && e.getString(0) == "api" && e.optBoolean(4)) Paged(this, e, d.getJSONArray(2)) else Load(this, e, d.getJSONArray(2))
        }
        return l.get()
    }

    fun setDerived(n: String, v: Any?): Boolean {
        if (!isApiDerived(n)) return false
        derivedValue(n)
        loads[n]?.set(v)
        return true
    }

    /** On each render: the data whose inputs changed loads again. */
    fun syncLoads() {
        for ((n, _) in derivedDefs) if (isApiDerived(n)) derivedValue(n)
        for (l in loads.values) l.sync()
    }
}

/** A scope of names: a fn's params and locals, a lambda's params, a list's item. In a list method's argument
 * (`isIt`) bare names read the item's fields first; in an enum's fn, `self` is the value. */
class Fr(val vars: HashMap<String, Any?>, val up: Fr?, val isIt: Boolean = false, val self: XEnum? = null)

/** Where code runs: its block and its scopes. */
class Cx(val inst: Inst?, val fr: Fr?)

class Ret(val v: Any?) : RuntimeException(null, null, false, false)
class Brk : RuntimeException(null, null, false, false)
class Cont : RuntimeException(null, null, false, false)

private val MISSING = Any()
private val ITEM_ARGS = setOf("count", "len", "length", "first", "map", "filter", "where", "find", "any", "all", "none", "sum", "min", "max", "avg", "sort", "order", "unique", "group", "to_map", "remove")
private val BUILTIN_FNS = setOf("max", "min", "round", "floor", "ceil", "abs", "clamp", "compact", "time_ago", "log", "list")
private val SERVER_FNS = setOf("given", "changed", "login", "logout", "logout_others", "revoke_tokens")

fun errv(e: Throwable?): XError = when (e) {
    is XError -> e
    null -> XError("server_error", "error", 500)
    else -> XError("server_error", e.message ?: e.toString(), 500)
}

object Interp {
    private val constCache = HashMap<String, Any?>()
    fun reset() = constCache.clear()

    suspend fun ev(e: Any?, c: Cx): Any? {
        when (e) {
            null, JSONObject.NULL -> return null
            is Boolean -> return e
            is Number -> return e.toDouble()
            is String -> return e
            !is JSONArray -> return e
        }
        val a = e
        when (a.getString(0)) {
            "n" -> return name(a.getString(1), c)
            "s" -> return a.getString(1)
            "str" -> {
                val sb = StringBuilder()
                val ps = a.getJSONArray(1)
                for (i in 0 until ps.length()) {
                    val p = ps.get(i)
                    if (p is String) sb.append(p) else sb.append(show(ev(p, c)))
                }
                return sb.toString()
            }
            "dur" -> return XDur(a.getLong(1))
            "re" -> return regex(a.getString(1), a.getString(2))
            "enum" -> return enumVal(a.getString(1), a.getString(2))
            "fn" -> {
                val ps = a.getJSONArray(1)
                val body = a.get(2)
                return XFn { args ->
                    val f = Fr(HashMap(), c.fr)
                    for (i in 0 until ps.length()) f.vars[ps.getString(i)] = args.getOrNull(i)
                    ev(body, Cx(c.inst, f))
                }
            }
            "api" -> return api(a, c, null)
            "noapi" -> throw XError("server_error", "no endpoint matches " + a.getString(1), 500)
            "match" -> return match(a, c)
            "do" -> return block(a.getJSONArray(1), c)
            "list" -> {
                val out = ArrayList<Any?>()
                val xs = a.getJSONArray(1)
                for (i in 0 until xs.length()) {
                    val x = xs.get(i)
                    if (x is JSONArray && x.optString(0) == "...") out.addAll(arr(ev(x.get(1), c))) else out.add(ev(x, c))
                }
                return out
            }
            "map" -> {
                val out = LinkedHashMap<String, Any?>()
                val xs = a.getJSONArray(1)
                for (i in 0 until xs.length()) {
                    val kv = xs.getJSONArray(i)
                    val v = ev(kv.get(1), c)
                    if (kv.isNull(0)) (v as? Map<*, *>)?.forEach { (k, x) -> out[k.toString()] = x } else out[kv.getString(0)] = v
                }
                return out
            }
            "." -> return get(ev(a.get(1), c), a.getString(2))
            "call" -> return callExpr(a, c)
            "idx" -> return idx(ev(a.get(1), c), ev(a.get(2), c))
            "pick" -> {
                val o = ev(a.get(1), c) ?: return null
                val cc = Cx(c.inst, Fr(hashMapOf("it" to o), c.fr, isIt = true))
                val out = LinkedHashMap<String, Any?>()
                val xs = a.getJSONArray(2)
                for (i in 0 until xs.length()) xs.getJSONArray(i).let { out[it.getString(0)] = ev(it.get(1), cc) }
                return out
            }
            "bin" -> return bin(a.getString(1), a.get(2), a.get(3), c)
            "not" -> return !truthy(ev(a.get(1), c))
            "neg" -> return neg(ev(a.get(1), c))
            "..." -> return ArrayList(arr(ev(a.get(1), c)))
            "range" -> return range(ev(a.opt(1), c), ev(a.opt(2), c))
            "?" -> return if (truthy(ev(a.get(1), c))) ev(a.get(2), c) else ev(a.get(3), c)
            "iff" -> return if (truthy(ev(a.get(2), c))) ev(a.get(1), c) else null
            "=e" -> {
                val v = ev(a.get(2), c)
                assign(a.get(1), v, c)
                return v
            }
            "desc" -> return Desc(ev(a.get(1), c))
            "msg" -> return msg(a.getString(1), ev(a.opt(2), c))
        }
        throw XError("server_error", "unknown expression '${a.getString(0)}'", 500)
    }

    private suspend fun bin(op: String, x: Any?, y: Any?, c: Cx): Any? = when (op) {
        "and" -> truthy(ev(x, c)) && truthy(ev(y, c))
        "or" -> truthy(ev(x, c)) || truthy(ev(y, c))
        "??" -> ev(x, c) ?: ev(y, c)
        else -> {
            val a = ev(x, c)
            val b = ev(y, c)
            when (op) {
                "==" -> eq(a, b)
                "!=" -> !eq(a, b)
                "<" -> a != null && b != null && cmp(a, b) < 0
                "<=" -> a != null && b != null && cmp(a, b) <= 0
                ">" -> a != null && b != null && cmp(a, b) > 0
                ">=" -> a != null && b != null && cmp(a, b) >= 0
                "in" -> inList(a, b)
                "not in" -> !inList(a, b)
                "+" -> add(a, b)
                "-" -> sub(a, b)
                "*" -> mul(a, b)
                "/" -> div(a, b)
                "%" -> mod(a, b)
                else -> null
            }
        }
    }

    private suspend fun match(a: JSONArray, c: Cx): Any? {
        val hasSubj = !a.isNull(1)
        val s = if (hasSubj) ev(a.get(1), c) else null
        val arms = a.getJSONArray(2)
        for (i in 0 until arms.length()) {
            val arm = arms.getJSONArray(i)
            val pats = arm.getJSONArray(0)
            var hit = pats.length() == 0
            for (j in 0 until pats.length()) {
                if (hit) break
                hit = if (hasSubj) eq(s, ev(pats.get(j), c)) else truthy(ev(pats.get(j), c))
            }
            if (hit) return block(arm.getJSONArray(1), c)
        }
        return null
    }

    // ------------------------------------------------------------ names

    private fun frameFind(n: String, f: Fr?): Fr? {
        var fr = f
        while (fr != null) {
            if (fr.vars.containsKey(n)) return fr
            fr = fr.up
        }
        return null
    }

    /** A bare name: a local, then (inside a list method's argument) the item's field, then the blocks' params,
     * states, derived values and fns, then the globals. A name that is none of these is text. */
    suspend fun name(n: String, c: Cx): Any? {
        if (n == "it") {
            frameFind("it", c.fr)?.let { return it.vars["it"] }
        }
        val its = ArrayList<Any?>()
        var fr = c.fr
        var found = false
        var base: Any? = null
        while (fr != null) {
            if (fr.vars.containsKey(n)) { base = fr.vars[n]; found = true; break }
            if (fr.isIt) its.add(fr.vars["it"])
            fr = fr.up
        }
        if (!found) {
            val r = outer(n, c)
            if (r !== MISSING) { base = r; found = true }
        }
        if (!found) {
            val ev = enumValue(n)
            if (ev != null) { base = ev; found = true }
        }
        var unresolved = !found
        var out: Any? = if (found) base else n
        for (it in its.reversed()) {
            val prev = out
            out = if (unresolved) fo(it, n) { n } else fo(it, n) { prev }
            unresolved = false
        }
        return out
    }

    private fun enumValue(n: String): XEnum? {
        var hit: XEnum? = null
        for (t in A.enums.keys()) {
            if (t.contains('.')) continue
            val v = enumVal(t, n) ?: continue
            if (hit != null) return null
            hit = v
        }
        return hit
    }

    private suspend fun outer(n: String, c: Cx): Any? {
        var i = c.inst
        while (i != null) {
            if (i.hasParam(n)) return i.props[n]
            if (i.hasState(n)) return i.s[n]
            if (i.hasDerived(n)) return i.derivedValue(n)
            val f = i.fns.optJSONObject(n)
            if (f != null) {
                val owner = i
                return if (allDefaults(f)) callFn(owner, f, emptyList(), emptyMap()) else XFn { args -> callFn(owner, f, args, emptyMap()) }
            }
            i = i.lex
        }
        var fr = c.fr
        while (fr != null) {
            val self = fr.self
            if (self != null) {
                if (n == "self") return self
                val fns = Enums.of(self.type)?.fns
                val ef = fns?.optJSONObject(n)
                if (n == "label" || n == "value" || self.cols.containsKey(n) || (ef != null && (ef.optJSONArray("p")?.length() ?: 0) == 0)) return get(self, n)
            }
            fr = fr.up
        }
        when (n) {
            "me" -> return Rt.me
            "now" -> return nowT()
            "today" -> return today()
            "app" -> return linkedMapOf<String, Any?>("name" to A.name, "timezone" to A.timezone, "locale" to A.locale)
            "signed_in" -> return Rt.token != null
            "config" -> return LinkedHashMap<String, Any?>()
        }
        if (A.consts.has(n)) {
            if (!constCache.containsKey(n)) constCache[n] = ev(A.consts.get(n), Cx(null, null))
            return constCache[n]
        }
        A.fns.optJSONObject(n)?.let { f ->
            return if (allDefaults(f)) callFn(null, f, emptyList(), emptyMap()) else XFn { args -> callFn(null, f, args, emptyMap()) }
        }
        if (!n.contains('.') && A.enums.has(n)) return XEnumType(n)
        return MISSING
    }

    private fun allDefaults(f: JSONObject): Boolean {
        val ps = f.optJSONArray("p") ?: return true
        for (i in 0 until ps.length()) if (ps.getJSONArray(i).isNull(1)) return false
        return true
    }

    // ------------------------------------------------------------ calls

    private suspend fun evalPos(args: JSONArray, c: Cx): List<Any?> = (0 until args.length()).map { ev(args.get(it), c) }

    private suspend fun evalKw(kw: JSONArray, c: Cx): Map<String, Any?> {
        val m = LinkedHashMap<String, Any?>()
        for (i in 0 until kw.length()) kw.getJSONArray(i).let { m[it.getString(0)] = ev(it.get(1), c) }
        return m
    }

    private suspend fun callExpr(a: JSONArray, c: Cx): Any? {
        val callee = a.getJSONArray(1)
        val args = a.getJSONArray(2)
        val kw = a.getJSONArray(3)
        return when (callee.getString(0)) {
            "." -> {
                val o = ev(callee.get(1), c)
                val m = callee.getString(2)
                val perItem = m in ITEM_ARGS
                val list = ArrayList<Any?>()
                for (i in 0 until args.length()) {
                    var x = args.get(i)
                    var desc = false
                    if (x is JSONArray && x.getString(0) == "desc") { desc = true; x = x.get(1) }
                    var v = if (perItem) itemFn(x, c) else ev(x, c)
                    if (desc) v = Desc(v)
                    list.add(v)
                }
                if (kw.length() > 0) list.add(LinkedHashMap(evalKw(kw, c)))
                call(o, m, list)
            }
            "n" -> callName(callee.getString(1), args, kw, c)
            else -> callv(ev(callee, c), evalPos(args, c))
        }
    }

    /** A list method's argument, worked out per item: a lambda as it is; otherwise an expression in which bare
     * names read the item's fields (`it` is the item). */
    private suspend fun itemFn(x: Any?, c: Cx): Any? {
        if (x is JSONArray && x.getString(0) == "fn") return ev(x, c)
        if (x is JSONArray && x.getString(0) == "n") {
            val n = x.getString(1)
            val fr = frameFind(n, c.fr)
            if (fr != null && n != "it") {
                val v = fr.vars[n]
                return XFn { args -> if (v is XFn) v.call(args) else fo(args.getOrNull(0), n) { v } }
            }
        }
        return XFn { args -> ev(x, Cx(c.inst, Fr(hashMapOf("it" to args.getOrNull(0)), c.fr, isIt = true))) }
    }

    private suspend fun callName(n: String, args: JSONArray, kw: JSONArray, c: Cx): Any? {
        frameFind(n, c.fr)?.let { return callv(it.vars[n], evalPos(args, c)) }
        var i = c.inst
        while (i != null) {
            if (i.hasParam(n) || i.hasState(n) || i.hasDerived(n)) return callv(name(n, c), evalPos(args, c))
            val f = i.fns.optJSONObject(n)
            if (f != null) return callFn(i, f, evalPos(args, c), evalKw(kw, c))
            i = i.lex
        }
        when (n) {
            "need_login" -> return Rt.needLogin()
            "editor" -> return Editor()
            "picker" -> {
                val a = evalPos(args, c)
                return Picker(show(a.getOrNull(0)), a.getOrNull(1)?.let { num(it) })
            }
            "t" -> {
                val a = evalPos(args, c)
                return msg(a.getOrNull(0), a.getOrNull(1))
            }
            "Error" -> {
                val a = evalPos(args, c)
                val k = evalKw(kw, c)
                val code = show(a.getOrNull(0))
                val status = (k["status"] ?: a.getOrNull(1))?.let { num(it).toInt() } ?: 400
                val m = k["msg"]?.let { show(it) } ?: msg(code, k["args"])
                return XError(code, m, status, null, k["data"] ?: a.getOrNull(2))
            }
        }
        if (n in BUILTIN_FNS) return builtin(n, evalPos(args, c))
        if (n in SERVER_FNS) return null
        if (n in A.natives) return Natives.call(n, evalPos(args, c))
        A.fns.optJSONObject(n)?.let { return callFn(null, it, evalPos(args, c), evalKw(kw, c)) }
        val v = outer(n, c)
        return if (v === MISSING) null else callv(v, evalPos(args, c))
    }

    /** A fn: params in order, named ones by name, defaults for the rest; its locals start as null. A fn sees its
     * block, not the caller's locals. */
    suspend fun callFn(inst: Inst?, f: JSONObject, pos: List<Any?>, named: Map<String, Any?>, self: XEnum? = null): Any? {
        val fr = Fr(HashMap(), null, self = self)
        val cx = Cx(inst, fr)
        val ps = f.optJSONArray("p") ?: JSONArray()
        for (i in 0 until ps.length()) {
            val p = ps.getJSONArray(i)
            val pn = p.getString(0)
            fr.vars[pn] = when {
                i < pos.size -> pos[i]
                named.containsKey(pn) -> named[pn]
                !p.isNull(1) -> ev(p.get(1), cx)
                else -> null
            }
        }
        f.optJSONArray("l")?.let { for (i in 0 until it.length()) if (!fr.vars.containsKey(it.getString(i))) fr.vars[it.getString(i)] = null }
        return try { block(f.optJSONArray("b") ?: JSONArray(), cx) } catch (r: Ret) { r.v }
    }

    suspend fun callEnumFn(self: XEnum, f: JSONObject, a: List<Any?>): Any? = callFn(null, f, a, emptyMap(), self)

    /** An action: a tap, an event or a menu item. It sees the view's names (a list's item). */
    suspend fun runAction(f: JSONObject, c: Cx): Any? {
        val fr = Fr(HashMap(), c.fr)
        f.optJSONArray("l")?.let { for (i in 0 until it.length()) fr.vars[it.getString(i)] = null }
        return try { block(f.optJSONArray("b") ?: JSONArray(), Cx(c.inst, fr)) } catch (r: Ret) { r.v }
    }

    // ------------------------------------------------------------ statements

    suspend fun block(ss: JSONArray, c: Cx): Any? {
        var last: Any? = null
        for (i in 0 until ss.length()) last = exec(ss.getJSONArray(i), c)
        return last
    }

    private suspend fun exec(s: JSONArray, c: Cx): Any? {
        when (s.getString(0)) {
            "e" -> return ev(s.get(1), c)
            "=" -> {
                val ts = s.getJSONArray(1)
                val op = s.getString(2)
                val v = ev(s.get(3), c)
                if (ts.length() > 1) {
                    val l = arr(v)
                    for (i in 0 until ts.length()) assign(ts.get(i), l.getOrNull(i), c)
                    return null
                }
                val t = ts.get(0)
                if (op == "=") { assign(t, v, c); return null }
                if (t is JSONArray && t.getString(0) == ".") {
                    val o = ev(t.get(1), c)
                    val k = t.getString(2)
                    setMember(o, k, if (op == "+") add(get(o, k), v) else sub(get(o, k), v))
                    return null
                }
                val cur = ev(t, c)
                assign(t, if (op == "+") add(cur, v) else sub(cur, v), c)
                return null
            }
            "if" -> {
                val arms = s.getJSONArray(1)
                for (i in 0 until arms.length()) {
                    val arm = arms.getJSONArray(i)
                    if (truthy(ev(arm.get(0), c))) return block(arm.getJSONArray(1), c)
                }
                return if (s.isNull(2)) null else block(s.getJSONArray(2), c)
            }
            "for" -> {
                val names = s.getJSONArray(1)
                val body = s.getJSONArray(3)
                for ((x, i) in pairs(ev(s.get(2), c))) {
                    val fr = Fr(HashMap(), c.fr)
                    fr.vars[names.getString(0)] = x
                    if (names.length() > 1) fr.vars[names.getString(1)] = i
                    try { block(body, Cx(c.inst, fr)) } catch (b: Brk) { break } catch (k: Cont) { continue }
                }
                return null
            }
            "ret" -> throw Ret(ev(s.opt(1), c))
            "throw" -> throw errv(ev(s.get(1), c) as? Throwable ?: XError("server_error", show(ev(s.get(1), c)), 500))
            "fail" -> {
                val code = s.getString(1)
                val status = if (s.isNull(2)) 400 else s.getInt(2)
                val data = ev(s.opt(3), c)
                val m = if (s.isNull(4)) msg(code, ev(s.opt(5), c)) else show(ev(s.get(4), c))
                throw XError(code, m, status, null, data)
            }
            "invalid" -> {
                val m = msg(s.getString(2), null)
                throw XError("validation_failed", m, 422, mapOf(s.getString(1) to listOf(m)))
            }
            "try" -> {
                return try {
                    block(s.getJSONArray(1), c)
                } catch (e: Throwable) {
                    if (e is Ret || e is Brk || e is Cont || e is CancellationException) throw e
                    val fr = Fr(HashMap(), c.fr)
                    if (!s.isNull(2)) fr.vars[s.getString(2)] = errv(e)
                    block(s.getJSONArray(3), Cx(c.inst, fr))
                }
            }
            "blk" -> return block(s.getJSONArray(1), c)
            "log" -> { android.util.Log.e("x", show(ev(s.get(1), c))); return null }
            "cont" -> throw Cont()
            "brk" -> throw Brk()
            "go" -> { Rt.go(show(ev(s.get(1), c)), if (s.isNull(2)) MISSING_WITH else ev(s.get(2), c)); return null }
            "back" -> { Rt.back(); return null }
            "toast" -> { Rt.toast(tr(show(ev(s.get(1), c))), false); return null }
            "error" -> { Rt.error(c.inst, ev(s.get(1), c)); return null }
            "copy" -> { Rt.copy(show(ev(s.get(1), c))); return null }
            "haptic" -> { Rt.haptic(s.getString(1)); return null }
            "open" -> {
                val props = LinkedHashMap<String, Any?>()
                val ps = s.getJSONArray(2)
                for (i in 0 until ps.length()) ps.getJSONArray(i).let { props[it.getString(0)] = ev(it.get(1), c) }
                Rt.open(c.inst, s.getString(1), props)
                return null
            }
            "menu" -> {
                val items = ArrayList<MenuItem>()
                val xs = s.getJSONArray(1)
                for (i in 0 until xs.length()) {
                    val it = xs.getJSONArray(i)
                    if (!it.isNull(0) && !truthy(ev(it.get(0), c))) continue
                    items.add(MenuItem(show(ev(it.get(1), c)), show(ev(it.get(2), c)), it.optBoolean(3), it.getJSONObject(4), c))
                }
                Rt.openMenu(items)
                return null
            }
            "debounce" -> { Rt.debounce(c, s.getString(1), s.getLong(2), s.getJSONObject(3)); return null }
        }
        return null
    }

    /** Setting a name: a local, a state, or the data a screen loaded (shown until it loads again). */
    suspend fun assign(t: Any?, v: Any?, c: Cx) {
        if (t !is JSONArray) return
        when (t.getString(0)) {
            "n" -> {
                val n = t.getString(1)
                frameFind(n, c.fr)?.let { it.vars[n] = v; return }
                var i = c.inst
                while (i != null) {
                    if (i.hasState(n)) { i.s[n] = v; Rt.dirty(); return }
                    if (i.hasDerived(n)) { i.setDerived(n, v); Rt.dirty(); return }
                    i = i.lex
                }
                c.fr?.vars?.put(n, v)
            }
            "." -> setMember(ev(t.get(1), c), t.getString(2), v)
            "idx" -> setIndex(ev(t.get(1), c), ev(t.get(2), c), v)
        }
    }

    // ------------------------------------------------------------ the API

    /** `get doctors/{id}(args)`: the endpoint was matched when the app was built. */
    suspend fun api(a: JSONArray, c: Cx, extra: Map<String, Any?>?): Any? {
        val ep = A.eps.getJSONObject(a.getInt(1))
        val vals = evalPos(a.getJSONArray(2), c)
        val data = LinkedHashMap<String, Any?>()
        val ds = a.getJSONArray(3)
        for (i in 0 until ds.length()) ds.getJSONArray(i).let { data[it.getString(0)] = ev(it.get(1), c) }
        return Net.call(ep, vals, data, extra, a.optBoolean(6))
    }
}

val MISSING_WITH = Any()

// ------------------------------------------------------------ the network

object Net {
    private fun enc(s: String) = URLEncoder.encode(s, "UTF-8").replace("+", "%20")

    private fun cacheFile(url: String): File = File(File(Rt.ctx.cacheDir, "x-api").apply { mkdirs() }, Integer.toHexString(url.hashCode()) + ".json")

    fun forgetReplies() {
        File(Rt.ctx.cacheDir, "x-api").listFiles()?.forEach { it.delete() }
    }

    suspend fun call(ep: JSONObject, vals: List<Any?>, args: Map<String, Any?>, extra: Map<String, Any?>?, auto: Boolean): Any? {
        val parts = ep.getJSONArray("u")
        val sb = StringBuilder(A.api)
        for (j in 0 until parts.length()) {
            sb.append(parts.getString(j))
            if (j < vals.size) sb.append(enc(show(idOf(vals[j]))))
        }
        var url = sb.toString()
        if (auto && !ep.optBoolean("pub") && Rt.token == null) return null
        val data = LinkedHashMap<String, Any>()
        for ((k, v) in args) {
            if (v is Picker) data[k] = withContext(Dispatchers.IO) { v.dataUrl() } ?: JSONObject.NULL
            else data[k] = toJ(v, false)
        }
        extra?.forEach { (k, v) -> if (v != null) data[k] = toJ(v, false) }
        val method = ep.getString("m")
        var body: String? = null
        if (method == "GET") {
            val q = data.filter { it.value != JSONObject.NULL }.map { (k, v) -> enc(k) + "=" + enc(if (v is JSONObject || v is JSONArray) v.toString() else show(if (v is Long) v.toDouble() else v)) }
            if (q.isNotEmpty()) url += "?" + q.joinToString("&")
        } else {
            body = JSONObject(data as Map<*, *>).toString()
        }
        val token = Rt.token
        val res: Pair<Int, String> = try {
            val r = withContext(Dispatchers.IO) {
                val conn = URL(url).openConnection() as HttpURLConnection
                conn.requestMethod = method
                conn.connectTimeout = 15000
                conn.readTimeout = 60000
                conn.setRequestProperty("Accept", "application/json")
                conn.setRequestProperty("Accept-Language", A.locale)
                if (token != null) conn.setRequestProperty("Authorization", "Bearer $token")
                if (body != null) {
                    conn.doOutput = true
                    conn.setRequestProperty("Content-Type", "application/json")
                    conn.outputStream.use { it.write(body.toByteArray()) }
                }
                val code = conn.responseCode
                val text = (if (code >= 400) conn.errorStream else conn.inputStream)?.bufferedReader()?.use { it.readText() } ?: ""
                conn.disconnect()
                if (method == "GET" && code in 200..299) try { cacheFile(url).writeText(text) } catch (e: Exception) {}
                Pair(code, text)
            }
            Rt.markOffline(false)
            r
        } catch (e: IOException) {
            val f = cacheFile(url)
            if (method == "GET" && f.exists()) {
                Rt.markOffline(true)
                Pair(200, f.readText())
            } else throw XError("network_error", if (A.locale == "ar") "تعذّر الاتصال بالخادم." else "Can't reach the server. Check your connection.", 0)
        }
        val (code, text) = res
        val j: Any? = try { org.json.JSONTokener(text).nextValue() } catch (e: Exception) { null }
        if (code !in 200..299) {
            if (code == 401) Rt.clearAuth()
            val o = j as? JSONObject
            val ecode = o?.optString("code")?.takeIf { it.isNotEmpty() } ?: "server_error"
            @Suppress("UNCHECKED_CAST")
            throw XError(ecode, o?.optString("message")?.takeIf { it.isNotEmpty() } ?: human(ecode), code, hyd(o?.opt("errors")) as? Map<String, Any?>, hyd(o?.opt("data")))
        }
        val o = j as? JSONObject
        val out: Any? = if (o != null && (o.has("next_cursor") || o.optJSONObject("meta")?.has("pagination") == true)) {
            linkedMapOf("data" to (hyd(o.opt("data")) ?: ArrayList<Any?>()), "meta" to hyd(o.opt("meta")), "next_cursor" to jv(o.opt("next_cursor")))
        } else if (ep.optBoolean("plain")) hyd(j) else hyd(o?.opt("data"))
        if (out is Map<*, *> && out["token"] is String && out["token_type"] == "Bearer") Rt.setAuth(out["token"] as String, out["user"])
        if (ep.optBoolean("out")) Rt.clearAuth()
        return out
    }
}

// ------------------------------------------------------------ data that screens load

abstract class Loader(val inst: Inst, val deps: JSONArray) {
    var loaded = false
    var loading = false
    var error: XError? = null
    var key: String? = null
    var epoch = -1
    var seq = 0
    abstract fun get(): Any?
    abstract fun set(v: Any?)
    abstract fun sync()
    fun keyNow(): String = try {
        val c = Cx(inst, null)
        JSONArray((0 until deps.length()).map { toJ(prim(Rt.now { Interp.name(deps.getString(it), c) }), true) }).toString()
    } catch (e: Exception) { Math.random().toString() }
}

/** A derived value that calls the API: loads again when its inputs change. */
class Load(inst: Inst, val e: Any?, deps: JSONArray) : Loader(inst, deps) {
    var value: Any? = null
    override fun get(): Any? { if (!(loaded || loading || error != null)) sync(); return value }
    override fun set(v: Any?) { seq++; value = v; loaded = true; loading = false; error = null; Rt.dirty() }
    override fun sync() {
        val k = keyNow()
        if (k != key || epoch != Rt.epoch) { key = k; epoch = Rt.epoch; run() }
    }
    fun run() {
        val my = ++seq
        loading = true
        Rt.scope.launch {
            try {
                val v = Interp.ev(e, Cx(inst, null))
                if (my == seq) { value = v; loaded = true; error = null }
            } catch (x: CancellationException) {
                throw x
            } catch (x: Throwable) {
                if (my == seq) error = errv(x)
            } finally {
                if (my == seq) { loading = false; Rt.dirty() }
            }
        }
    }
}

/** `paged get ...`: pages loaded as the list scrolls. */
class Paged(inst: Inst, val e: JSONArray, deps: JSONArray) : Loader(inst, deps), XObj {
    var items: MutableList<Any?> = ArrayList()
    var meta: Any? = null
    var done = false
    var page = 0.0
    var cursor: Any? = null
    var cmode = false
    private var timer: Job? = null
    override fun get(): Any? { sync(); return this }
    override fun set(v: Any?) { items = ArrayList(arr(v)); Rt.dirty() }
    override fun sync() {
        val k = keyNow()
        if (k != key || epoch != Rt.epoch) {
            val now = key == null || epoch != Rt.epoch
            key = k
            epoch = Rt.epoch
            timer?.cancel()
            if (now) load(true) else {
                loading = true
                timer = Rt.scope.launch { kotlinx.coroutines.delay(250); load(true) }
            }
        }
    }
    fun load(first: Boolean) {
        val my = ++seq
        loading = true
        if (first) error = null
        Rt.dirty()
        Rt.scope.launch {
            try {
                val extra = HashMap<String, Any?>()
                if (!first) { if (cmode) extra["cursor"] = cursor else extra["page"] = page + 1 }
                val r = Interp.api(e, Cx(inst, null), extra)
                if (my != seq || inst.dead) return@launch
                var rows: List<Any?> = emptyList()
                var more = false
                when (r) {
                    null -> {}
                    is List<*> -> rows = r
                    is Map<*, *> -> {
                        rows = r["data"] as? List<*> ?: emptyList<Any?>()
                        meta = r["meta"]
                        val pg = (meta as? Map<*, *>)?.get("pagination") as? Map<*, *>
                        if (r.containsKey("next_cursor") && pg == null) {
                            cmode = true
                            cursor = r["next_cursor"]
                            more = cursor != null
                        } else if (pg != null) {
                            page = num(pg["current_page"])
                            more = num(pg["current_page"]) < num(pg["last_page"])
                        }
                    }
                }
                items = if (first) ArrayList(rows) else ArrayList(items).also { it.addAll(rows) }
                done = !more
                loaded = true
                if (first && r != null && !e.isNull(5)) {
                    try { callv(Interp.ev(e.get(5), Cx(inst, null)), listOf(r)) } catch (x: Exception) { android.util.Log.e("x", "on_first", x) }
                }
            } catch (x: CancellationException) {
                throw x
            } catch (x: Throwable) {
                if (my == seq) error = errv(x)
            } finally {
                if (my == seq) { loading = false; Rt.dirty() }
            }
        }
    }
    fun more() { if (!done && !loading && error == null) load(false) }
    override suspend fun prop(k: String): Any? = when (k) {
        "items" -> items
        "meta" -> meta
        "loading" -> loading
        "error" -> error
        "refresh" -> { load(true); null }
        "count", "len" -> items.size.toDouble()
        "empty" -> items.isEmpty()
        else -> listProp(items, k)
    }
    override suspend fun call(m: String, a: List<Any?>): Any? {
        when (m) {
            "refresh" -> { load(true); return null }
            "insert_first" -> { items = ArrayList<Any?>().also { it.add(a.getOrNull(0)); it.addAll(items) }; Rt.dirty(); return null }
            "remove" -> {
                val f = a.getOrNull(0)
                items = items.filterNot { if (f is XFn) truthy(f.call(listOf(it))) else eq(it, f) }.toMutableList()
                Rt.dirty()
                return null
            }
        }
        return listCall(items, m, a)
    }
}

class MenuItem(val icon: String, val label: String, val error: Boolean, val act: JSONObject, val c: Cx)

/** Runs code that doesn't wait (a view's values, a state's first value) right away. */
fun <T> runNow(block: suspend () -> T): T {
    var result: Result<T>? = null
    val job = Job()
    // no dispatcher: the code runs here and now, also inside another runNow (a dispatcher would queue it)
    block.startCoroutine(Continuation(job) { result = it })
    if (result == null) {
        job.cancel()
        throw XError("server_error", "this waits for something, so it can't give a value here: call it in an action", 500)
    }
    return result!!.getOrThrow()
}

@Suppress("unused")
private fun ctxOf(c: Context) = c
