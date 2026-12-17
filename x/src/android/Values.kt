// The X app runtime for Android: values. Every X app uses this same file; the app itself is `assets/app.json`.
// It follows the web runtime (x.js): numbers are doubles, rows are maps, and arithmetic with null gives null.
package x.app

import org.json.JSONArray
import org.json.JSONObject
import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.Month
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.time.format.TextStyle
import java.util.Locale
import kotlin.math.abs
import kotlin.math.floor

const val DAY = 86_400_000L

class XTime(val ms: Long)
class XDate(val days: Long)
class XDur(val ms: Long)
class XEnumType(val name: String)
class XEnum(val type: String, val value: String, val label: String, val cols: Map<String, Any?>) {
    override fun toString() = value
}
class XError(val code: String, msg: String?, val status: Int = 400, val errors: Map<String, Any?>? = null, val data: Any? = null) :
    Exception(msg ?: human(code))
/** A fn used as a value: a lambda, a fn given by name, a list method's argument worked out per item. */
class XFn(val call: suspend (List<Any?>) -> Any?)
/** `sort(price desc)`: the argument, sorted the other way. */
class Desc(val f: Any?)
/** Values with members of their own: paged sources, text boxes, file pickers. */
interface XObj {
    suspend fun prop(k: String): Any?
    suspend fun call(m: String, a: List<Any?>): Any?
}

fun human(code: Any?): String {
    val s = (code?.toString() ?: "").replace('_', ' ')
    return if (s.isEmpty()) s else s.substring(0, 1).uppercase() + s.substring(1)
}

// ------------------------------------------------------------ enums

class EnumInfo(val all: List<XEnum>, val map: Map<String, XEnum>, val fns: JSONObject)

object Enums {
    private val cache = HashMap<String, EnumInfo?>()
    fun clear() = cache.clear()
    fun of(type: String): EnumInfo? = cache.getOrPut(type) {
        val d = A.enums.optJSONObject(type) ?: return@getOrPut null
        val cols = d.optJSONArray("c") ?: JSONArray()
        val vals = d.optJSONArray("v") ?: JSONArray()
        val all = ArrayList<XEnum>()
        for (i in 0 until vals.length()) {
            val row = vals.getJSONArray(i)
            val c = LinkedHashMap<String, Any?>()
            val cv = row.optJSONArray(2)
            for (j in 0 until cols.length()) c[cols.getString(j)] = hyd(cv?.opt(j))
            val name = row.getString(0)
            val label = if (row.isNull(1)) human(name) else row.getString(1)
            all.add(XEnum(type, name, label, c))
        }
        EnumInfo(all, all.associateBy { it.value }, d.optJSONObject("f") ?: JSONObject())
    }
}

fun enumVal(type: String, v: Any?): XEnum? {
    val e = Enums.of(type) ?: return null
    val k = if (v is XEnum) v.value else v?.toString() ?: return null
    return e.map[k]
}

// ------------------------------------------------------------ JSON in and out

private val ISO = Regex("^\\d{4}-\\d{2}-\\d{2}T\\d{2}:\\d{2}(:\\d{2}(\\.\\d+)?)?(Z|[+-]\\d{2}:?\\d{2})$")
private val DATE = Regex("^(\\d{4})-(\\d{2})-(\\d{2})$")

fun parseTime(s: String): Long? = try {
    OffsetDateTime.parse(s.replace(Regex("([+-]\\d{2})(\\d{2})$"), "$1:$2")).toInstant().toEpochMilli()
} catch (e: Exception) {
    try { Instant.parse(s).toEpochMilli() } catch (e2: Exception) { null }
}

fun parseDate(s: String): XDate? {
    val m = DATE.matchEntire(s) ?: return null
    return try {
        XDate(java.time.LocalDate.of(m.groupValues[1].toInt(), m.groupValues[2].toInt(), m.groupValues[3].toInt()).toEpochDay())
    } catch (e: Exception) { null }
}

/** A reply's JSON as values: times, dates and enum values by the field's name. */
fun hyd(v: Any?, k: String? = null): Any? = when (v) {
    null, JSONObject.NULL -> null
    is JSONArray -> MutableList(v.length()) { hyd(v.opt(it), k) }
    is JSONObject -> {
        val o = LinkedHashMap<String, Any?>()
        for (kk in v.keys()) o[kk] = hyd(v.opt(kk), kk)
        o
    }
    is String -> {
        var out: Any? = v
        val tags = if (k != null) A.fields.optJSONArray(k) else null
        if (tags != null) {
            for (i in 0 until tags.length()) {
                val t = tags.getString(i)
                val r: Any? = when (t) {
                    "@t" -> parseTime(v)?.let { XTime(it) }
                    "@d" -> parseDate(v)
                    else -> enumVal(t, v)
                }
                if (r != null) { out = r; break }
            }
        }
        if (out === v && ISO.matches(v)) parseTime(v)?.let { out = XTime(it) }
        out
    }
    is Number -> v.toDouble()
    else -> v
}

fun jnum(d: Double): Any = if (d == floor(d) && abs(d) < 9e15) d.toLong() else d

/** The plain JSON a value is sent as: rows go as their id. */
fun toJ(v: Any?, top: Boolean = true): Any = when (v) {
    null -> JSONObject.NULL
    is XEnum -> v.value
    is XTime -> Instant.ofEpochMilli(v.ms).toString()
    is XDate -> dateText(v.days)
    is XDur -> Math.round(v.ms / 1000.0)
    is Editor -> v.text
    is Picker -> v.name ?: JSONObject.NULL
    is Double -> jnum(v)
    is Number -> jnum(v.toDouble())
    is List<*> -> JSONArray().also { a -> v.forEach { a.put(toJ(it, false)) } }
    is Map<*, *> -> if (!top && v["id"] != null) toJ(v["id"], false) else JSONObject().also { o -> v.forEach { (kk, vv) -> o.put(kk.toString(), toJ(vv, false)) } }
    is String, is Boolean -> v
    else -> show(v)
}

fun idOf(v: Any?): Any? = if (v is Map<*, *> && v["id"] != null) v["id"] else v

// ------------------------------------------------------------ truth, text, equality

fun truthy(v: Any?): Boolean = !(v == null || v == false || v == 0.0 || v == "" || (v is List<*> && v.isEmpty()))

fun fmtNum(n: Double): String = when {
    n.isNaN() -> "NaN"
    n.isInfinite() -> if (n > 0) "Infinity" else "-Infinity"
    n == floor(n) && abs(n) < 1e15 -> n.toLong().toString()
    else -> n.toString()
}

fun show(v: Any?): String = when (v) {
    null -> ""
    is String -> v
    is Double -> fmtNum(v)
    is Number -> fmtNum(v.toDouble())
    is Boolean -> if (v) "true" else "false"
    is XEnum -> v.value
    is XTime -> fmtTime(v.ms, "Y-m-d H:i")
    is XDate -> dateText(v.days)
    is XDur -> durText(v.ms)
    is XError -> v.message ?: ""
    is XEnumType -> v.name
    is Editor -> v.text
    is Picker -> v.name ?: ""
    is List<*> -> v.joinToString(", ") { show(it) }
    is XFn -> ""
    is Map<*, *> -> toJ(v, true).toString()
    else -> v.toString()
}

fun prim(v: Any?): Any? = when (v) {
    null -> null
    is XEnum -> v.value
    is XTime -> v.ms.toDouble()
    is XDur -> v.ms.toDouble()
    is XDate -> v.days.toDouble()
    is Editor -> v.text
    is Picker -> v.uri?.let { "#file$it" }
    is Number -> v.toDouble()
    is Map<*, *> -> if (v["id"] != null) "#row" + show(v["id"]) else v
    else -> v
}

fun eq(a: Any?, b: Any?): Boolean {
    val x = prim(a)
    val y = prim(b)
    if (x == y) return true
    if (x is List<*> && y is List<*>) return x.size == y.size && x.indices.all { eq(x[it], y[it]) }
    if (x is Map<*, *> && y is Map<*, *>) return toJ(x, true).toString() == toJ(y, true).toString()
    return false
}

fun cmp(a: Any?, b: Any?): Int {
    val x = prim(a)
    val y = prim(b)
    if (x == null && y == null) return 0
    if (x == null) return -1
    if (y == null) return 1
    if (x is Double && y is Double) return x.compareTo(y)
    if (x is String && y is String) return x.compareTo(y)
    if (x is Boolean && y is Boolean) return x.compareTo(y)
    return show(x).compareTo(show(y))
}

fun inList(a: Any?, b: Any?): Boolean = when (b) {
    null -> false
    is String -> b.contains(show(a))
    is Paged -> b.items.any { eq(it, a) }
    is List<*> -> b.any { eq(it, a) }
    is Map<*, *> -> b.containsKey(show(a))
    else -> false
}

fun num(v: Any?): Double = when (v) {
    null -> 0.0
    is Double -> v
    is Number -> v.toDouble()
    is Boolean -> if (v) 1.0 else 0.0
    is String -> v.trim().toDoubleOrNull() ?: 0.0
    else -> prim(v).let { if (it is Double) it else 0.0 }
}

fun add(a: Any?, b: Any?): Any? {
    if (a is String || (b is String && a != null)) return show(a) + show(b)
    if (a == null || b == null) return null
    if (a is XTime && b is XDur) return XTime(a.ms + b.ms)
    if (a is XDur && b is XTime) return XTime(a.ms + b.ms)
    if (a is XDate && b is XDur) return XDate(a.days + Math.floorDiv(b.ms, DAY))
    if (a is XDur && b is XDur) return XDur(a.ms + b.ms)
    if (a is List<*>) return ArrayList<Any?>(a).also { if (b is List<*>) it.addAll(b) else it.add(b) }
    if (a is Map<*, *> && b is Map<*, *>) return LinkedHashMap<String, Any?>().also { o ->
        a.forEach { (k, v) -> o[k.toString()] = v }
        b.forEach { (k, v) -> o[k.toString()] = v }
    }
    return num(a) + num(b)
}

fun sub(a: Any?, b: Any?): Any? {
    if (a == null || b == null) return null
    if (a is XTime && b is XTime) return XDur(a.ms - b.ms)
    if (a is XTime && b is XDur) return XTime(a.ms - b.ms)
    if (a is XDate && b is XDate) return XDur((a.days - b.days) * DAY)
    if (a is XDate && b is XDur) return XDate(a.days - Math.floorDiv(b.ms, DAY))
    if (a is XDur && b is XDur) return XDur(a.ms - b.ms)
    return num(a) - num(b)
}

fun mul(a: Any?, b: Any?): Any? = when {
    a == null || b == null -> null
    a is XDur -> XDur((a.ms * num(b)).toLong())
    b is XDur -> XDur((b.ms * num(a)).toLong())
    else -> num(a) * num(b)
}

fun div(a: Any?, b: Any?): Any? {
    if (a == null || b == null) return null
    if (a is XDur && b is XDur) return if (b.ms == 0L) null else a.ms.toDouble() / b.ms
    if (num(b) == 0.0) throw XError("server_error", "division by zero", 500)
    return if (a is XDur) XDur((a.ms / num(b)).toLong()) else num(a) / num(b)
}

fun mod(a: Any?, b: Any?): Any? {
    if (a == null || b == null) return null
    val m = abs(num(b))
    if (m == 0.0) throw XError("server_error", "division by zero", 500)
    return ((num(a) % m) + m) % m
}

fun neg(a: Any?): Any? = when (a) {
    null -> null
    is XDur -> XDur(-a.ms)
    else -> -num(a)
}

fun range(a: Any?, b: Any?): MutableList<Any?> {
    val out = ArrayList<Any?>()
    var i = num(a)
    val hi = num(b)
    while (i <= hi) { out.add(i); i += 1.0 }
    return out
}

// ------------------------------------------------------------ time, in the app's zone

val zone: ZoneId by lazy {
    try { ZoneId.of(A.timezone) } catch (e: Exception) { ZoneOffset.ofTotalSeconds(A.tzmin * 60) }
}

fun toLocal(ms: Long): Long = ms + zone.rules.getOffset(Instant.ofEpochMilli(ms)).totalSeconds * 1000L

fun toUtc(local: Long): Long =
    LocalDateTime.ofEpochSecond(Math.floorDiv(local, 1000L), (Math.floorMod(local, 1000L) * 1_000_000).toInt(), ZoneOffset.UTC)
        .atZone(zone).toInstant().toEpochMilli()

class Parts(val y: Int, val mo: Int, val d: Int, val h: Int, val mi: Int, val s: Int, val wd: Int)

fun parts(localMs: Long): Parts {
    val t = LocalDateTime.ofEpochSecond(Math.floorDiv(localMs, 1000L), 0, ZoneOffset.UTC)
    return Parts(t.year, t.monthValue, t.dayOfMonth, t.hour, t.minute, t.second, t.dayOfWeek.value)
}

class Names(val dl: List<String>, val ds: List<String>, val ml: List<String>, val ms: List<String>, val am: String, val pm: String)

val names: Names by lazy {
    val loc = if (A.region.isNotEmpty()) Locale(A.locale, A.region) else Locale(A.locale)
    val days = DayOfWeek.values().toList()
    val months = Month.values().toList()
    val en = A.locale == "en"
    val l = if (en) Locale.ENGLISH else loc
    Names(
        days.map { it.getDisplayName(TextStyle.FULL, l) },
        days.map { it.getDisplayName(TextStyle.SHORT, l) },
        months.map { it.getDisplayName(TextStyle.FULL_STANDALONE, l) },
        months.map { it.getDisplayName(TextStyle.SHORT_STANDALONE, l) },
        if (en) "AM" else DateTimeFormatter.ofPattern("a", l).format(LocalTime.of(9, 0)),
        if (en) "PM" else DateTimeFormatter.ofPattern("a", l).format(LocalTime.of(21, 0)),
    )
}

private fun p2(n: Int) = (if (n < 10) "0" else "") + n

fun fmtLocal(localMs: Long, pattern: String): String {
    val p = parts(localMs)
    val n = names
    val out = StringBuilder()
    var esc = false
    for (c in pattern) {
        if (esc) { out.append(c); esc = false; continue }
        when (c) {
            '\\' -> esc = true
            'd' -> out.append(p2(p.d))
            'j' -> out.append(p.d)
            'D' -> out.append(n.ds[p.wd - 1])
            'l' -> out.append(n.dl[p.wd - 1])
            'N' -> out.append(p.wd)
            'm' -> out.append(p2(p.mo))
            'n' -> out.append(p.mo)
            'M' -> out.append(n.ms[p.mo - 1])
            'F' -> out.append(n.ml[p.mo - 1])
            'Y' -> out.append(p.y)
            'y' -> out.append(p2(p.y % 100))
            'H' -> out.append(p2(p.h))
            'G' -> out.append(p.h)
            'h' -> out.append(p2(if (p.h % 12 == 0) 12 else p.h % 12))
            'g' -> out.append(if (p.h % 12 == 0) 12 else p.h % 12)
            'i' -> out.append(p2(p.mi))
            's' -> out.append(p2(p.s))
            'A' -> out.append(if (p.h < 12) n.am else n.pm)
            'a' -> out.append((if (p.h < 12) n.am else n.pm).lowercase())
            else -> out.append(c)
        }
    }
    return out.toString()
}

fun fmtTime(ms: Long, pattern: String) = fmtLocal(toLocal(ms), pattern)
fun dateText(days: Long) = fmtLocal(days * DAY, "Y-m-d")

fun durText(ms: Long): String = when {
    ms % DAY == 0L -> "${ms / DAY}d"
    ms % 3_600_000L == 0L -> "${ms / 3_600_000L}h"
    ms % 60_000L == 0L -> "${ms / 60_000L}m"
    ms % 1000L == 0L -> "${ms / 1000L}s"
    else -> "${ms}ms"
}

fun nowT() = XTime(System.currentTimeMillis())
fun today() = XDate(Math.floorDiv(toLocal(System.currentTimeMillis()), DAY))

fun timeProp(t: XTime, k: String): Any? {
    val local = toLocal(t.ms)
    val p = parts(local)
    return when (k) {
        "date" -> XDate(Math.floorDiv(local, DAY))
        "year" -> p.y.toDouble()
        "month" -> p.mo.toDouble()
        "day" -> p.d.toDouble()
        "hour" -> p.h.toDouble()
        "minute" -> p.mi.toDouble()
        "second" -> p.s.toDouble()
        "weekday" -> p.wd.toDouble()
        else -> null
    }
}

fun dateProp(d: XDate, k: String): Any? {
    val p = parts(d.days * DAY)
    return when (k) {
        "start" -> XTime(toUtc(d.days * DAY))
        "year" -> p.y.toDouble()
        "month" -> p.mo.toDouble()
        "day" -> p.d.toDouble()
        "weekday" -> p.wd.toDouble()
        "date" -> d
        else -> null
    }
}

fun durProp(d: XDur, k: String): Any? = when (k) {
    "ms" -> d.ms.toDouble()
    "seconds" -> Math.floorDiv(d.ms, 1000L).toDouble()
    "minutes" -> Math.floorDiv(d.ms, 60_000L).toDouble()
    "hours" -> Math.floorDiv(d.ms, 3_600_000L).toDouble()
    "days" -> Math.floorDiv(d.ms, DAY).toDouble()
    else -> null
}

fun numProp(n: Double, k: String): Any? = when (k) {
    "ms" -> XDur(n.toLong())
    "seconds" -> XDur((n * 1000).toLong())
    "minutes" -> XDur((n * 60_000).toLong())
    "hours" -> XDur((n * 3_600_000).toLong())
    "days" -> XDur((n * DAY).toLong())
    "abs" -> abs(n)
    else -> null
}

// ------------------------------------------------------------ text

fun latin(s: String): String = buildString {
    for (c in s) append(if (c in '٠'..'٩') ('0' + (c - '٠')) else if (c in '۰'..'۹') ('0' + (c - '۰')) else c)
}

class XRegex(val re: Regex)

private val reCache = HashMap<String, XRegex>()
fun regex(src: String, flags: String): XRegex = reCache.getOrPut("$src/$flags") {
    val opts = HashSet<RegexOption>()
    if ('i' in flags) opts.add(RegexOption.IGNORE_CASE)
    if ('m' in flags) opts.add(RegexOption.MULTILINE)
    if ('s' in flags) opts.add(RegexOption.DOT_MATCHES_ALL)
    XRegex(Regex(src, opts))
}

fun toRegex(v: Any?): Regex = if (v is XRegex) v.re else Regex(Regex.escape(show(v)))

fun cps(s: String): List<String> {
    val out = ArrayList<String>()
    var i = 0
    while (i < s.length) {
        val n = Character.charCount(s.codePointAt(i))
        out.add(s.substring(i, i + n))
        i += n
    }
    return out
}

fun textProp(s: String, k: String): Any? = when (k) {
    "trim" -> s.trim()
    "lower" -> s.lowercase()
    "upper" -> s.uppercase()
    "len", "length", "count" -> s.codePointCount(0, s.length).toDouble()
    "digits" -> latin(s).filter { it.isDigit() }
    "as_int" -> latin(s).trim().let { t -> Regex("^[+-]?\\d+").find(t)?.value?.toDoubleOrNull() }
    "as_num" -> latin(s).trim().let { t -> Regex("^[+-]?(\\d+\\.?\\d*|\\.\\d+)([eE][+-]?\\d+)?").find(t)?.value?.toDoubleOrNull() }
    "as_phone" -> latin(s).filter { it.isDigit() || it == '+' }.let { d -> if (d.count { it.isDigit() } >= 7) d else null }
    "empty" -> s.isEmpty()
    "first" -> cps(s).firstOrNull()
    "last" -> cps(s).lastOrNull()
    else -> null
}

fun textCall(s: String, m: String, a: List<Any?>): Any? = when (m) {
    "contains" -> s.contains(show(a.getOrNull(0)))
    "starts" -> s.startsWith(show(a.getOrNull(0)))
    "ends" -> s.endsWith(show(a.getOrNull(0)))
    "cut" -> {
        val n = if (a.getOrNull(0) == null) 80 else maxOf(0, num(a[0]).toInt())
        val cs = cps(s)
        if (cs.size <= n) s else cs.take(maxOf(0, n - 1)).joinToString("").trimEnd() + "…"
    }
    "split" -> (a.getOrNull(0)).let { d -> (if (d is XRegex) s.split(d.re) else s.split(show(d))).toMutableList<Any?>() }
    "matches" -> a.getOrNull(0).let { r -> if (r is XRegex) r.re.containsMatchIn(s) else s.contains(show(r)) }
    "match" -> {
        val r = a.getOrNull(0)
        val mt = if (r is XRegex) r.re.find(s) else null
        if (mt == null) null
        else if (mt.groups.size > 1) MutableList<Any?>(mt.groups.size - 1) { mt.groups[it + 1]?.value }
        else mutableListOf<Any?>(mt.value)
    }
    "replace" -> toRegex(a.getOrNull(0)).replace(s, Regex.escapeReplacement(show(a.getOrNull(1))))
    "format" -> s
    else -> textProp(s, m)
}

// ------------------------------------------------------------ lists

fun arr(v: Any?): List<Any?> = when (v) {
    null -> emptyList()
    is List<*> -> v
    is Paged -> v.items
    is XEnumType -> Enums.of(v.name)?.all ?: emptyList()
    is String -> cps(v)
    is Map<*, *> -> (v["data"] as? List<*>) ?: v.entries.map { mutableListOf<Any?>(it.key, it.value) }
    else -> listOf(v)
}

/** What `for a, b in xs` reads: an item and its index, or a map's key and value. */
fun pairs(v: Any?): List<Pair<Any?, Any?>> {
    if (v is Map<*, *> && v["data"] !is List<*>) return v.entries.map { Pair(it.key, it.value) }
    return arr(v).mapIndexed { i, x -> Pair(x, i.toDouble()) }
}

suspend fun callv(f: Any?, a: List<Any?>): Any? = if (f is XFn) f.call(a) else null

private suspend fun valOf(fn: XFn?, x: Any?, i: Int): Any? = if (fn != null) fn.call(listOf(x, i.toDouble())) else x

fun listProp(o: List<Any?>, k: String): Any? = when (k) {
    "count", "len", "length" -> o.size.toDouble()
    "first" -> o.firstOrNull()
    "last" -> o.lastOrNull()
    "empty" -> o.isEmpty()
    "sum" -> o.sumOf { num(prim(it)) }
    "max" -> o.fold(null as Any?) { m, x -> if (m == null || cmp(x, m) > 0) x else m }
    "min" -> o.fold(null as Any?) { m, x -> if (m == null || cmp(x, m) < 0) x else m }
    "avg" -> if (o.isEmpty()) null else o.sumOf { num(prim(it)) } / o.size
    "unique" -> uniq(o, o)
    "shuffle" -> o.shuffled().toMutableList()
    "reverse" -> o.reversed().toMutableList()
    "flat" -> o.flatMap { if (it is List<*>) it else listOf(it) }.toMutableList()
    "items", "data" -> o
    else -> null
}

private fun uniq(o: List<Any?>, keys: List<Any?>): MutableList<Any?> {
    val seen = HashSet<String>()
    val out = ArrayList<Any?>()
    o.forEachIndexed { i, x -> if (seen.add(toJ(prim(keys[i]), true).toString())) out.add(x) }
    return out
}

suspend fun listCall(o: List<Any?>, m: String, a: List<Any?>): Any? {
    val f = a.getOrNull(0)
    val fn = (if (f is Desc) f.f else f) as? XFn
    when (m) {
        "map" -> return o.mapIndexed { i, x -> valOf(fn, x, i) }.toMutableList()
        "filter", "where" -> return o.filterIndexed { i, x -> truthy(valOf(fn, x, i)) }.toMutableList()
        "find" -> return if (fn != null) o.firstOrNull { truthy(fn.call(listOf(it))) } else o.firstOrNull { eq(it, f) }
        "any" -> return if (fn != null) o.any { truthy(fn.call(listOf(it))) } else o.isNotEmpty()
        "all" -> return o.all { truthy(valOf(fn, it, 0)) }
        "none" -> return if (fn != null) !o.any { truthy(fn.call(listOf(it))) } else o.isEmpty()
        "count", "len" -> return (if (fn != null) o.count { truthy(fn.call(listOf(it))) } else o.size).toDouble()
        "sum" -> { var s = 0.0; o.forEachIndexed { i, x -> s += num(prim(valOf(fn, x, i))) }; return s }
        "avg" -> { if (o.isEmpty()) return null; var s = 0.0; o.forEachIndexed { i, x -> s += num(prim(valOf(fn, x, i))) }; return s / o.size }
        "max", "min" -> {
            if (o.isEmpty()) return null
            var best: Any? = null
            o.forEachIndexed { i, x ->
                val v = valOf(fn, x, i)
                if (best == null || (if (m == "max") cmp(v, best) > 0 else cmp(v, best) < 0)) best = v
            }
            return best
        }
        "first" -> return if (fn != null) o.firstOrNull { truthy(fn.call(listOf(it))) } else o.firstOrNull()
        "last" -> { if (fn == null) return o.lastOrNull(); for (i in o.indices.reversed()) if (truthy(fn.call(listOf(o[i])))) return o[i]; return null }
        "sort", "order" -> {
            val desc = f is Desc
            val keys = o.mapIndexed { i, x -> valOf(fn, x, i) }
            val idx = o.indices.sortedWith { x, y -> (if (desc) -1 else 1) * cmp(keys[x], keys[y]) }
            return idx.map { o[it] }.toMutableList()
        }
        "unique" -> return uniq(o, o.mapIndexed { i, x -> valOf(fn, x, i) })
        "take", "limit" -> return o.take(maxOf(0, num(f).toInt())).toMutableList()
        "skip" -> return o.drop(maxOf(0, num(f).toInt())).toMutableList()
        "group" -> {
            val g = LinkedHashMap<String, MutableMap<String, Any?>>()
            o.forEachIndexed { i, x ->
                val k = valOf(fn, x, i)
                val kk = toJ(prim(k), true).toString()
                val e = g.getOrPut(kk) { linkedMapOf("key" to k, "items" to ArrayList<Any?>()) }
                @Suppress("UNCHECKED_CAST")
                (e["items"] as MutableList<Any?>).add(x)
            }
            return g.values.toMutableList<Any?>()
        }
        "to_map" -> {
            val r = LinkedHashMap<String, Any?>()
            val vf = a.getOrNull(1) as? XFn
            o.forEachIndexed { i, x -> r[show(valOf(fn, x, i))] = if (vf != null) vf.call(listOf(x)) else x }
            return r
        }
        "join" -> return o.joinToString(if (f == null) ", " else show(f)) { show(it) }
        "add", "push" -> { (o as? MutableList<Any?>)?.add(f); Rt.dirty(); return o }
        "remove" -> {
            val ml = o as? MutableList<Any?> ?: return o
            for (i in ml.indices.reversed()) if (if (fn != null) truthy(fn.call(listOf(ml[i]))) else eq(ml[i], f)) ml.removeAt(i)
            Rt.dirty()
            return o
        }
        "contains", "has" -> return o.any { eq(it, f) }
        "index" -> return o.indexOfFirst { eq(it, f) }.toDouble()
        "reverse" -> return o.reversed().toMutableList()
        "shuffle" -> return o.shuffled().toMutableList()
        "flat" -> return listProp(o, "flat")
    }
    throw XError("server_error", "lists have no '$m'", 500)
}

// ------------------------------------------------------------ members and calls on values

suspend fun get(o: Any?, k: String): Any? = when (o) {
    null -> null
    is List<*> -> listProp(o, k)
    is String -> textProp(o, k)
    is Double -> numProp(o, k)
    is Number -> numProp(o.toDouble(), k)
    is Boolean, is XFn -> null
    is XEnum -> when {
        k == "value" -> o.value
        k == "label" -> o.label
        o.cols.containsKey(k) -> o.cols[k]
        else -> Enums.of(o.type)?.fns?.optJSONObject(k)?.let { Interp.callEnumFn(o, it, emptyList()) }
    }
    is XEnumType -> if (k == "all") ArrayList(Enums.of(o.name)?.all ?: emptyList()) else enumVal(o.name, k)
    is XTime -> timeProp(o, k)
    is XDate -> dateProp(o, k)
    is XDur -> durProp(o, k)
    is XObj -> o.prop(k)
    is XError -> when (k) {
        "message" -> o.message
        "code" -> o.code
        "status" -> o.status.toDouble()
        "errors" -> o.errors
        "data" -> o.data
        "success" -> false
        else -> null
    }
    is Map<*, *> -> o[k]
    else -> null
}

/** A bare name inside a list method's argument: the item's field when it has one, else what the name means outside. */
suspend fun fo(it: Any?, name: String, outer: suspend () -> Any?): Any? {
    if (it is XEnum) {
        if (name == "value" || name == "label" || it.cols.containsKey(name) || Enums.of(it.type)?.fns?.has(name) == true) return get(it, name)
    } else if (it is Map<*, *> && it.containsKey(name)) {
        return it[name]
    }
    return outer()
}

suspend fun call(o: Any?, m: String, a: List<Any?>): Any? {
    if (o == null) return null
    if (o is List<*>) return listCall(o, m, a)
    if (o is String) return textCall(o, m, a)
    if (o is XTime && m == "format") return fmtTime(o.ms, show(a.getOrNull(0)))
    if (o is XDate && m == "format") return fmtLocal(o.days * DAY, show(a.getOrNull(0)))
    if (o is XEnumType && m == "parse") return enumVal(o.name, show(a.getOrNull(0)))
    if (o is XEnum) Enums.of(o.type)?.fns?.optJSONObject(m)?.let { return Interp.callEnumFn(o, it, a) }
    if (o is XObj) return o.call(m, a)
    if (o is Map<*, *>) {
        val f = o[m]
        if (f is XFn) return f.call(a)
        if (m == "out") return o
    }
    throw XError("server_error", "'$m' isn't available in the apps", 500)
}

fun idx(o0: Any?, i: Any?): Any? {
    val o = if (o0 is Paged) o0.items else o0
    return when (o) {
        null -> null
        is List<*> -> { val n = num(i).toInt(); o.getOrNull(if (n < 0) o.size + n else n) }
        is String -> { val cs = cps(o); val n = num(i).toInt(); cs.getOrNull(if (n < 0) cs.size + n else n) }
        is Map<*, *> -> o[show(i)]
        else -> null
    }
}

fun setMember(o: Any?, k: String, v: Any?): Any? {
    if (o is Editor && k == "text") o.text = show(v)
    else if (o is MutableMap<*, *>) @Suppress("UNCHECKED_CAST") (o as MutableMap<String, Any?>).put(k, v)
    Rt.dirty()
    return v
}

fun setIndex(o: Any?, i: Any?, v: Any?): Any? {
    @Suppress("UNCHECKED_CAST")
    when (o) {
        is MutableList<*> -> { val n = num(i).toInt(); val l = o as MutableList<Any?>; if (n in l.indices) l[n] = v else if (n == l.size) l.add(v) }
        is MutableMap<*, *> -> (o as MutableMap<String, Any?>)[show(i)] = v
    }
    Rt.dirty()
    return v
}

// ------------------------------------------------------------ built-in fns

private fun best(items: List<Any?>, sign: Int): Any? {
    var b: Any? = null
    for (x in items) if (x != null && (b == null || cmp(x, b) * sign > 0)) b = x
    return b
}

fun builtin(n: String, a: List<Any?>): Any? = when (n) {
    "max" -> best(if (a.size == 1) arr(a[0]) else a, 1)
    "min" -> best(if (a.size == 1) arr(a[0]) else a, -1)
    "round" -> a.getOrNull(0)?.let { val k = Math.pow(10.0, num(a.getOrNull(1))); Math.round(num(it) * k) / k }
    "floor" -> a.getOrNull(0)?.let { floor(num(it)) }
    "ceil" -> a.getOrNull(0)?.let { Math.ceil(num(it)) }
    "abs" -> a.getOrNull(0)?.let { if (it is XDur) XDur(abs(it.ms)) else abs(num(it)) }
    "clamp" -> { val x = a.getOrNull(0); if (cmp(x, a.getOrNull(1)) < 0) a.getOrNull(1) else if (cmp(x, a.getOrNull(2)) > 0) a.getOrNull(2) else x }
    "compact" -> compact(num(a.getOrNull(0)))
    "time_ago" -> (a.getOrNull(0) as? XTime)?.let { timeAgo(it) }
    "log" -> { android.util.Log.i("x", a.joinToString(" ") { show(it) }); null }
    "list" -> a.toMutableList()
    else -> null
}

fun compact(x: Double): String {
    val a = abs(x)
    val (v, s) = when {
        a >= 1e9 -> Pair(x / 1e9, "B")
        a >= 1e6 -> Pair(x / 1e6, "M")
        a >= 1e3 -> Pair(x / 1e3, "K")
        else -> return fmtNum(x)
    }
    return fmtNum(floor(v * 10) / 10) + s
}

fun timeAgo(t: XTime): String {
    val s = (System.currentTimeMillis() - t.ms) / 1000
    if (A.locale == "ar") {
        return when {
            s < 60 -> "الآن"
            s < 3600 -> "قبل ${s / 60} د"
            s < 86400 -> "قبل ${s / 3600} س"
            s < 86400 * 7 -> "قبل ${s / 86400} ي"
            s < 86400 * 365 -> "قبل ${s / (86400 * 7)} أ"
            else -> "قبل ${s / (86400 * 365)} سنة"
        }
    }
    return when {
        s < 60 -> "now"
        s < 3600 -> "${s / 60}m"
        s < 86400 -> "${s / 3600}h"
        s < 86400 * 7 -> "${s / 86400}d"
        s < 86400 * 365 -> "${s / (86400 * 7)}w"
        else -> "${s / (86400 * 365)}y"
    }
}

fun msg(key: Any?, args: Any?): String {
    val k = show(key)
    val tpl = A.msgs.optString(k, "")
    if (!A.msgs.has(k)) return human(k)
    return Regex("\\{(\\w+)\\}").replace(tpl) { m ->
        val n = m.groupValues[1]
        if (args is Map<*, *> && args.containsKey(n)) show(args[n]) else m.value
    }
}

fun tr(text: String): String = A.tr.optString(text, text)

// ------------------------------------------------------------ text boxes and files

/** `state draft = editor()`: a text box's text and cursor. */
class Editor : XObj {
    var text = ""
    var caret = -1
    var focus: (() -> Unit)? = null
    var unfocus: (() -> Unit)? = null
    var moved = 0
    private fun at() = if (caret < 0 || caret > text.length) text.length else caret
    override suspend fun prop(k: String): Any? = when (k) {
        "text" -> text
        "before_cursor" -> text.substring(0, at())
        "clear", "focus", "unfocus" -> call(k, emptyList())
        else -> null
    }
    override suspend fun call(m: String, a: List<Any?>): Any? {
        when (m) {
            "clear" -> { text = ""; caret = 0; moved++; Rt.dirty(); return null }
            "focus" -> { focus?.invoke(); return null }
            "unfocus" -> { unfocus?.invoke(); return null }
            "replace_before_cursor" -> {
                val pos = at()
                val before = toRegex(a.getOrNull(0)).replace(text.substring(0, pos), Regex.escapeReplacement(show(a.getOrNull(1))))
                text = before + text.substring(pos)
                caret = before.length
                moved++
                Rt.dirty()
                focus?.invoke()
                return null
            }
        }
        return textCall(text, m, a)
    }
}

fun sizeText(n: Long): String = when {
    n >= 1048576 -> fmtNum(Math.round(n / 1048576.0 * 10) / 10.0) + " MB"
    n >= 1024 -> "${Math.round(n / 1024.0)} KB"
    else -> "$n B"
}

/** `state photo = picker("image/png", 5MB)`: a file the person picks; an API call sends it. */
class Picker(val accept: String, val max: Double?) : XObj {
    var uri: android.net.Uri? = null
    var name: String? = null
    var size: Long = 0
    var type: String? = null
    override suspend fun prop(k: String): Any? = when (k) {
        "picked" -> uri != null
        "name" -> name
        "size" -> if (uri == null) null else size.toDouble()
        "type" -> type
        "url" -> uri?.toString()
        "clear" -> call("clear", emptyList())
        "pick" -> call("pick", emptyList())
        else -> null
    }
    override suspend fun call(m: String, a: List<Any?>): Any? {
        when (m) {
            "clear" -> { uri = null; name = null; size = 0; type = null; Rt.dirty(); return null }
            "pick" -> {
                val u = Rt.pickFile(accept.ifEmpty { "*/*" }) ?: return false
                val info = Rt.fileInfo(u)
                if (max != null && info.second > max) {
                    Rt.toast(if (A.locale == "ar") "الملف أكبر من ${sizeText(max.toLong())}." else "The file is larger than ${sizeText(max.toLong())}.", true)
                    return false
                }
                uri = u
                name = info.first
                size = info.second
                type = info.third
                Rt.dirty()
                return true
            }
        }
        return null
    }
    /** The file as the API reads one: `data:<type>;name=<name>;base64,...`. */
    fun dataUrl(): String? {
        val u = uri ?: return null
        val bytes = Rt.ctx.contentResolver.openInputStream(u)?.use { it.readBytes() } ?: return null
        val n = java.net.URLEncoder.encode(name ?: "file", "UTF-8").replace("+", "%20")
        return "data:${type ?: "application/octet-stream"};name=$n;base64," + android.util.Base64.encodeToString(bytes, android.util.Base64.NO_WRAP)
    }
}
