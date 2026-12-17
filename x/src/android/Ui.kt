// The X app runtime for Android: the screens on Compose. Each element of a view line becomes a Compose
// element; the views run again after every action, like the web runtime's.
package x.app

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.BitmapFactory
import android.net.Uri
import android.provider.OpenableColumns
import android.util.LruCache
import android.view.HapticFeedbackConstants
import android.view.View
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL

class Entry(val id: Int, val path: String, val inst: Inst)
class SheetE(val id: Int, val inst: Inst, val height: String?)
class ToastE(val id: Int, val msg: String, val err: Boolean)

/** The app's services: navigation, sheets, menus, notices, sign-in, files. */
object Rt {
    lateinit var ctx: Context
    var activity: MainActivity? = null
    var view: View? = null
    val scope = MainScope()
    val version = mutableIntStateOf(0)
    var iid = 0
    var epoch = 0
    var token: String? = null
    var me: Any? = null
    val nav = ArrayList<Entry>()
    val sheets = ArrayList<SheetE>()
    var menu: List<MenuItem>? = null
    val toasts = ArrayList<ToastE>()
    var offline = false
    private var nid = 0
    private var pending = false
    private val debs = HashMap<String, Job>()
    private val prefs by lazy { ctx.getSharedPreferences("x", Context.MODE_PRIVATE) }

    fun init(c: Context) {
        ctx = c.applicationContext
        token = prefs.getString("token", null)
        me = prefs.getString("me", null)?.let { try { hyd(JSONObject(it)) } catch (e: Exception) { null } }
        if (nav.isEmpty()) go(A.home, MISSING_WITH)
        A.dev?.let { if (!watching) { watching = true; watch(it) } }
    }

    var problems: List<String> = emptyList()
    private var watching = false

    /** `x run android`: new screens from the dev server, and the problems in the sources being edited. */
    private fun watch(dev: String) {
        scope.launch {
            var build: String? = null
            while (true) {
                try {
                    val j = withContext(Dispatchers.IO) { JSONObject(URL("$dev/_x/dev").readText()) }
                    val b = j.optString("build")
                    if (build != null && b != build) {
                        val text = withContext(Dispatchers.IO) { URL("$dev/_x/android.json").readText() }
                        reload(text)
                    }
                    build = b
                    val ps = j.optJSONArray("problems")
                    val list = if (ps == null) emptyList() else (0 until ps.length()).map { ps.getString(it) }
                    if (list != problems) { problems = list; dirty() }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                }
                delay(1000)
            }
        }
    }

    private fun reload(text: String) {
        A.load(text)
        Enums.clear()
        Interp.reset()
        val paths = nav.map { it.path }
        nav.forEach { it.inst.dead = true }
        sheets.forEach { it.inst.dead = true }
        nav.clear()
        sheets.clear()
        menu = null
        for (p in paths) nav.add(entry(p, MISSING_WITH))
        epoch++
        dirty()
    }

    /** The views run again soon (once for many changes, never while they run). */
    fun dirty() {
        if (pending) return
        pending = true
        scope.launch {
            pending = false
            version.intValue++
        }
    }

    fun <T> now(block: suspend () -> T): T = runNow(block)

    /** An action: errors it doesn't catch show as notices; the views refresh after it. */
    fun run(c: Cx, f: JSONObject) {
        scope.launch {
            try {
                Interp.runAction(f, c)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Throwable) {
                if (e !is XError) android.util.Log.e("x", "action", e)
                error(c.inst, e)
            } finally {
                dirty()
            }
        }
    }

    fun debounce(c: Cx, key: String, ms: Long, f: JSONObject) {
        val k = "${c.inst?.id}:$key"
        debs[k]?.cancel()
        debs[k] = scope.launch {
            delay(ms)
            try {
                Interp.runAction(f, c)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Throwable) {
                error(c.inst, e)
            } finally {
                dirty()
            }
        }
    }

    fun toast(msg: String, err: Boolean) {
        val t = ToastE(++nid, msg, err)
        toasts.add(t)
        while (toasts.size > 3) toasts.removeAt(0)
        dirty()
        scope.launch {
            delay(if (err) 5000 else 3000)
            toasts.remove(t)
            dirty()
        }
    }

    /** Field errors show under their inputs; the notice says what no input on the screen shows. */
    fun error(inst: Inst?, e: Any?) {
        val err = if (e is Throwable) errv(e) else XError("error", show(e), 400)
        var m: String? = err.message
        val errors = err.errors
        if (errors != null && inst != null) {
            inst.errs.clear()
            var other: String? = null
            for ((k, v) in errors) {
                val text = if (v is List<*>) show(v.firstOrNull()) else show(v)
                inst.errs[k] = text
                if (k !in inst.ikeys && other == null) other = text
            }
            m = other
        }
        if (!m.isNullOrEmpty()) toast(m, true)
        dirty()
    }

    fun needLogin(): Boolean {
        if (token != null) return true
        val l = A.login
        if (l != null) go(l, MISSING_WITH) else toast(if (A.locale == "ar") "سجّل الدخول أولاً." else "Sign in first.", true)
        return false
    }

    // ------------------------------------------------------------ navigation

    private fun matchRoute(path: String): Pair<String, MutableMap<String, Any?>>? {
        val segs = path.substringBefore('?').split('/').filter { it.isNotEmpty() }.map { Uri.decode(it) }
        for (name in A.uis.keys()) {
            val d = A.uis.getJSONObject(name)
            if (d.optString("k") != "screen" || d.isNull("route")) continue
            val rs = d.getString("route").split('/').filter { it.isNotEmpty() }
            if (rs.size != segs.size) continue
            val props = LinkedHashMap<String, Any?>()
            var ok = true
            rs.forEachIndexed { i, pat -> if (pat.startsWith(":")) props[pat.substring(1)] = segs[i] else if (pat != segs[i]) ok = false }
            if (!ok) continue
            val ps = d.optJSONArray("p") ?: JSONArray()
            for (i in 0 until ps.length()) {
                val p = ps.getJSONArray(i)
                val n = p.getString(0)
                if (props.containsKey(n) && (p.optString(2) == "int" || p.optString(2) == "num")) props[n] = show(props[n]).toDoubleOrNull()
            }
            return Pair(name, props)
        }
        return null
    }

    private fun entry(path: String, with: Any?): Entry {
        val m = matchRoute(path)
        val inst = if (m != null) {
            val d = A.uis.getJSONObject(m.first)
            if (with !== MISSING_WITH) {
                val ps = d.optJSONArray("p") ?: JSONArray()
                for (i in 0 until ps.length()) {
                    val n = ps.getJSONArray(i).getString(0)
                    if (!m.second.containsKey(n)) { m.second[n] = with; break }
                }
            }
            Inst(m.first, d, m.second, null).also { it.start() }
        } else Inst("#404", JSONObject(), linkedMapOf("path" to path), null)
        return Entry(++nid, path, inst)
    }

    fun go(path: String, with: Any?) {
        sheets.forEach { it.inst.dead = true }
        sheets.clear()
        menu = null
        nav.add(entry(path, with))
        dirty()
    }

    fun canGoBack() = menu != null || sheets.isNotEmpty() || nav.size > 1

    fun back() {
        when {
            menu != null -> menu = null
            sheets.isNotEmpty() -> closeSheet(sheets.last())
            nav.size > 1 -> nav.removeAt(nav.size - 1).inst.dead = true
            else -> { nav.clear(); nav.add(entry(A.home, MISSING_WITH)) }
        }
        dirty()
    }

    fun closeSheet(sh: SheetE) {
        sheets.remove(sh)
        sh.inst.dead = true
        dirty()
    }

    fun open(from: Inst?, name: String, props: MutableMap<String, Any?>) {
        val d = A.uis.optJSONObject(name) ?: throw XError("server_error", "no sheet named $name", 500)
        if (d.optString("k") == "sheet") {
            menu = null
            sheets.add(SheetE(++nid, Inst(name, d, props, null).also { it.start() }, if (d.isNull("height")) null else d.optString("height")))
            dirty()
            return
        }
        val route = d.optString("route", "")
        go(Regex(":(\\w+)").replace(route) { Uri.encode(show(idOf(props[it.groupValues[1]]))) }, MISSING_WITH)
    }

    fun openMenu(items: List<MenuItem>) {
        menu = items
        dirty()
    }

    // ------------------------------------------------------------ the device

    fun copy(text: String) {
        (ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("", text))
    }

    fun haptic(kind: String) {
        view?.performHapticFeedback(if (kind == "select") HapticFeedbackConstants.CLOCK_TICK else HapticFeedbackConstants.VIRTUAL_KEY)
    }

    fun markOffline(on: Boolean) {
        if (on == offline) return
        offline = on
        dirty()
    }

    fun setAuth(t: String, user: Any?) {
        Net.forgetReplies()
        token = t
        me = user
        prefs.edit().putString("token", t).putString("me", if (user == null) null else toJ(user, true).toString()).apply()
        epoch++
        dirty()
    }

    fun clearAuth() {
        if (token == null && me == null) return
        Net.forgetReplies()
        token = null
        me = null
        prefs.edit().remove("token").remove("me").apply()
        epoch++
        dirty()
    }

    suspend fun pickFile(accept: String): Uri? {
        val a = activity ?: return null
        val d = CompletableDeferred<Uri?>()
        a.pick(accept) { d.complete(it) }
        return d.await()
    }

    fun fileInfo(u: Uri): Triple<String?, Long, String?> {
        var name: String? = null
        var size = 0L
        ctx.contentResolver.query(u, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { cur ->
            if (cur.moveToFirst()) {
                name = cur.getString(0)
                size = if (cur.isNull(1)) 0 else cur.getLong(1)
            }
        }
        return Triple(name, size, ctx.contentResolver.getType(u))
    }
}

// ------------------------------------------------------------ colors

object Pal {
    private val light = mapOf(
        "brand" to 0xFF6C3BFF, "accent" to 0xFFFFB300, "error" to 0xFFD93025, "muted" to 0xFF6B7280, "text" to 0xFF111827,
        "bg" to 0xFFF4F4F6, "surface" to 0xFFFFFFFF, "surface_high" to 0xFFF1F2F4, "line" to 0xFFE5E7EB, "gray" to 0xFF6B7280,
        "grey" to 0xFF6B7280, "success" to 0xFF16A34A, "warning" to 0xFFD97706, "danger" to 0xFFDC2626, "info" to 0xFF2563EB,
        "indigo" to 0xFF4F46E5, "blue" to 0xFF2563EB, "green" to 0xFF16A34A, "red" to 0xFFDC2626, "amber" to 0xFFD97706,
        "orange" to 0xFFEA580C, "purple" to 0xFF9333EA, "pink" to 0xFFDB2777, "teal" to 0xFF0D9488, "cyan" to 0xFF0891B2,
        "black" to 0xFF111827, "white" to 0xFFFFFFFF,
    )
    private val dark = mapOf(
        "text" to 0xFFF3F4F6, "muted" to 0xFF9CA3AF, "bg" to 0xFF0B0C0F, "surface" to 0xFF16181D, "surface_high" to 0xFF23262D,
        "line" to 0xFF2C3038, "black" to 0xFFF3F4F6,
    )
    var isDark = false

    fun hex(s: String): Color? {
        val h = s.trim().removePrefix("#")
        val v = when (h.length) {
            3 -> h.map { "$it$it" }.joinToString("")
            6 -> h
            8 -> return h.toLongOrNull(16)?.let { Color(((it and 0xFF) shl 24) or (it ushr 8)) }
            else -> return null
        }
        return v.toLongOrNull(16)?.let { Color(0xFF000000 or it) }
    }

    fun c(name: String?): Color? {
        if (name == null) return null
        if (name.startsWith("#")) return hex(name)
        if (A.colors.has(name)) return hex(A.colors.getString(name))
        if (name == "primary") return c("brand")
        val v = (if (isDark) dark[name] else null) ?: light[name] ?: return null
        return Color(v)
    }

    val text get() = c("text")!!
    val muted get() = c("muted")!!
    val brand get() = c("brand")!!
    val surface get() = c("surface")!!
    val surfaceHigh get() = c("surface_high")!!
    val line get() = c("line")!!
    val bg get() = c("bg")!!
}

// ------------------------------------------------------------ pictures

object Img {
    private val cache = LruCache<String, ImageBitmap>(48)
    fun cached(url: String) = cache.get(url)

    fun resolve(url: String): String = when {
        url.startsWith("http://") || url.startsWith("https://") || url.startsWith("content:") || url.startsWith("file:") -> url
        url.startsWith("/") -> Regex("^(https?://[^/]+)").find(A.api)?.value.orEmpty() + url
        else -> A.api + "/" + url
    }

    suspend fun load(url: String): ImageBitmap? = withContext(Dispatchers.IO) {
        try {
            val u = resolve(url)
            val bytes = if (u.startsWith("content:") || u.startsWith("file:")) {
                Rt.ctx.contentResolver.openInputStream(Uri.parse(u))?.use { it.readBytes() }
            } else {
                val conn = URL(u).openConnection() as HttpURLConnection
                conn.connectTimeout = 15000
                conn.readTimeout = 30000
                conn.inputStream.use { it.readBytes() }.also { conn.disconnect() }
            } ?: return@withContext null
            val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, o)
            var sample = 1
            while (o.outWidth / (sample * 2) >= 1080 || o.outHeight / (sample * 2) >= 1080) sample *= 2
            val bmp = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = sample })?.asImageBitmap()
            if (bmp != null) cache.put(url, bmp)
            bmp
        } catch (e: Exception) {
            null
        }
    }
}

@Composable
fun rememberImage(url: String?): ImageBitmap? {
    val st = produceState(initialValue = url?.let { Img.cached(it) }, url) {
        if (url != null && value == null) value = Img.load(url)
    }
    return st.value
}

// ------------------------------------------------------------ the app

@Composable
fun XApp() {
    val v = Rt.version.intValue
    Pal.isDark = isSystemInDarkTheme()
    Rt.view = LocalView.current
    val scheme = if (Pal.isDark) darkColorScheme(primary = Pal.brand, background = Pal.bg, surface = Pal.surface)
    else lightColorScheme(primary = Pal.brand, background = Pal.bg, surface = Pal.surface)
    MaterialTheme(colorScheme = scheme) {
        CompositionLocalProvider(
            LocalLayoutDirection provides if (A.rtl) LayoutDirection.Rtl else LayoutDirection.Ltr,
            LocalContentColor provides Pal.text,
        ) {
            Box(Modifier.fillMaxSize().background(Pal.surface)) {
                val top = Rt.nav.lastOrNull()
                if (top != null) key(top.id) { ScreenView(top, v) }
                for (sh in Rt.sheets.toList()) key(sh.id) { SheetView(sh, v) }
                Rt.menu?.let { MenuView(it) }
                Notices()
                if (Rt.problems.isNotEmpty()) Problems(Rt.problems)
            }
        }
    }
    BackHandler(enabled = Rt.canGoBack()) { Rt.back() }
}

@Composable
fun ScreenView(e: Entry, v: Int) {
    // clear of the status bar, the navigation bar and the keyboard, like a page in a browser
    // (the insets are consumed here, so a `safe` inside doesn't add them again)
    Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing)) {
        if (e.inst.name == "#404") NotFound() else RenderInst(e.inst, this, v)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SheetView(sh: SheetE, v: Int) {
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet(onDismissRequest = { Rt.closeSheet(sh) }, sheetState = state, containerColor = Pal.surface) {
        val h = sh.height?.trimEnd('%')?.toFloatOrNull()
        val m = if (h != null) Modifier.fillMaxWidth().fillMaxHeight(h / 100f) else Modifier.fillMaxWidth()
        Column(m.navigationBarsPadding().imePadding()) { RenderInst(sh.inst, this, v) }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MenuView(items: List<MenuItem>) {
    ModalBottomSheet(onDismissRequest = { Rt.menu = null; Rt.dirty() }, containerColor = Pal.surface) {
        Column(Modifier.navigationBarsPadding().padding(bottom = 8.dp)) {
            for (it in items) {
                val col = if (it.error) Pal.c("error")!! else Pal.text
                Row(
                    Modifier.fillMaxWidth().clickable { Rt.menu = null; Rt.run(it.c, it.act) }.padding(horizontal = 20.dp, vertical = 14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(16.dp),
                ) {
                    XIcon(it.icon, 22f, col)
                    Text(it.label, color = col, fontSize = 16.sp)
                }
            }
        }
    }
}

@Composable
fun Notices() {
    Box(Modifier.fillMaxSize().navigationBarsPadding().imePadding().padding(16.dp), contentAlignment = Alignment.BottomCenter) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (Rt.offline) {
                Text(
                    if (A.locale == "ar") "لا يوجد اتصال: تُعرض بيانات محفوظة" else "Offline: showing saved data",
                    color = Color.White, fontSize = 13.sp,
                    modifier = Modifier.background(Color(0xE6374151), RoundedCornerShape(999.dp)).padding(horizontal = 14.dp, vertical = 6.dp),
                )
            }
            for (t in Rt.toasts.toList()) key(t.id) {
                Text(
                    t.msg, color = Color.White, fontSize = 15.sp,
                    modifier = Modifier.background(if (t.err) Color(0xF2B42318) else Color(0xF2111827), RoundedCornerShape(12.dp)).padding(horizontal = 16.dp, vertical = 12.dp),
                )
            }
        }
    }
}

/** `x run android`: the sources being edited have problems; the app still runs the last version that passed. */
@Composable
fun Problems(ps: List<String>) {
    Column(
        Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top)).padding(8.dp)
            .background(Color(0xF2B42318), RoundedCornerShape(12.dp)).padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        for (p in ps.take(5)) Text(p, color = Color.White, fontSize = 13.sp)
        if (ps.size > 5) Text("+${ps.size - 5}", color = Color.White, fontSize = 13.sp)
    }
}

@Composable
fun NotFound() {
    Column(Modifier.fillMaxSize().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically)) {
        XIcon("explore_off", 48f, Pal.muted)
        Text(if (A.locale == "ar") "الصفحة غير موجودة" else "Page not found", fontWeight = FontWeight.SemiBold, fontSize = 18.sp)
        XButton(if (A.locale == "ar") "الرئيسية" else "Home", null, null) { Rt.go(A.home, MISSING_WITH) }
    }
}

/** A block's view: a spinner while its data loads, an error with "Try again" if it fails. */
@Composable
fun RenderInst(i: Inst, scope: Any?, v: Int) {
    i.syncLoads()
    val loads = i.loads.values.filterIsInstance<Load>()
    val failed = loads.firstOrNull { !it.loaded && it.error != null }
    when {
        failed != null -> ErrorBox(i, failed.error)
        loads.any { !it.loaded } -> Box(Modifier.fillMaxWidth().padding(32.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = Pal.brand) }
        else -> {
            i.ikeys.clear()
            val c = Cx(i, null)
            if (i.views.length() == 1) Node(i.views.getJSONObject(0), c, scope, v)
            else Column(Modifier.fillMaxWidth()) { for (k in 0 until i.views.length()) Node(i.views.getJSONObject(k), c, this, v) }
        }
    }
}

@Composable
fun ErrorBox(i: Inst, e: XError?) {
    Column(Modifier.fillMaxWidth().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
        XIcon("error", 40f, Pal.c("error")!!)
        Text(e?.message ?: "", textAlign = TextAlign.Center)
        XButton(if (A.locale == "ar") "إعادة المحاولة" else "Try again", null, null) {
            i.loads.values.forEach { if (it.error != null && it is Load) it.run() }
            Rt.dirty()
        }
    }
}

// ------------------------------------------------------------ elements

/** A value in a view: errors show as nothing (and in the log). */
fun vv(e: Any?, c: Cx): Any? {
    if (e == null || e == JSONObject.NULL) return null
    return try { Rt.now { Interp.ev(e, c) } } catch (x: Throwable) { android.util.Log.w("x", "view: ${x.message}"); null }
}

fun vText(e: Any?, c: Cx): String = show(vv(e, c))

private fun nums(n: JSONObject, k: String, c: Cx): List<Float>? {
    val a = n.optJSONArray(k) ?: return null
    return (0 until a.length()).map { num(vv(a.get(it), c)).toFloat() }
}

private fun colorOf(n: JSONObject, c: Cx): Color? = if (n.has("color")) Pal.c(show(vv(n.get("color"), c))) else null

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun mods(n: JSONObject, c: Cx, scope: Any?, el: String, clicks: Boolean = true): Modifier {
    var m: Modifier = Modifier
    if (n.optBoolean("expand")) {
        m = when (scope) {
            is ColumnScope -> with(scope) { m.weight(1f) }
            is RowScope -> with(scope) { m.weight(1f) }
            else -> m.fillMaxSize()
        }
    } else if (el == "text" && scope is RowScope && !LocalRowExpand.current) {
        // a long text wraps instead of pushing the rest of the row out (a sibling that expands does that instead)
        m = with(scope) { m.weight(1f, fill = false) }
    }
    if (n.has("w")) m = m.fillMaxWidth((n.optDouble("w", 100.0) / 100.0).toFloat())
    // a column stretches its children across, as on the web, unless they have a size or line up themselves
    else if ((scope is ColumnScope || scope is BoxScope) && el in STRETCH && !n.has("size") &&
        (el == "col" || el == "row" || el == "list" || el == "stack" || !(n.optBoolean("center") || n.optBoolean("end")))) m = m.fillMaxWidth()
    if (scope is ColumnScope && el != "col" && el != "row" && el != "list") {
        if (n.optBoolean("center")) m = with(scope) { m.align(Alignment.CenterHorizontally) }
        else if (n.optBoolean("end")) m = with(scope) { m.align(Alignment.End) }
    }
    if ((el == "col" || el == "row" || el == "list") && (n.optBoolean("center") || n.optBoolean("end"))) m = m.fillMaxWidth()
    val size = nums(n, "size", c)
    if (size != null && el != "text" && el != "icon" && el != "image") m = m.size(size[0].dp, (size.getOrNull(1) ?: size[0]).dp)
    if (clicks && (n.has("tap") || n.has("long_press"))) {
        val tap = n.optJSONObject("tap")
        val lp = n.optJSONObject("long_press")
        m = m.combinedClickable(onClick = { if (tap != null) Rt.run(c, tap) }, onLongClick = if (lp != null) ({ Rt.run(c, lp) }) else null)
    }
    if (n.has("bg")) Pal.c(show(vv(n.get("bg"), c)))?.let { m = m.background(it) }
    nums(n, "pad", c)?.let { p ->
        m = if (p.size == 1) m.padding(p[0].dp)
        else m.padding(start = p[0].dp, top = p[1].dp, end = (p.getOrNull(2) ?: p[0]).dp, bottom = (p.getOrNull(3) ?: p[1]).dp)
    }
    if (n.optBoolean("scroll")) m = if (el == "row") m.horizontalScroll(rememberScrollState()) else m.verticalScroll(rememberScrollState())
    if (n.optBoolean("safe")) m = m.windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom)).imePadding()
    return m
}

/** Whether the row being drawn has a child that expands. */
val LocalRowExpand = androidx.compose.runtime.compositionLocalOf { false }

private val STRETCH = setOf("col", "row", "list", "stack", "text", "button", "input", "divider", "empty", "chip", "component")

private fun gap(n: JSONObject, c: Cx): Float = if (n.has("gap")) num(vv(n.get("gap"), c)).toFloat() else 0f

@Composable
fun Kids(n: JSONObject, c: Cx, scope: Any?, v: Int) {
    val ks = n.optJSONArray("k") ?: return
    for (i in 0 until ks.length()) Node(ks.getJSONObject(i), c, scope, v)
}

@Composable
fun Node(n: JSONObject, c: Cx, scope: Any?, v: Int) {
    if (n.has("if") && !truthy(vv(n.get("if"), c))) return
    when (val el = n.optString("e")) {
        "col" -> {
            val g = gap(n, c)
            val center = n.optBoolean("center")
            Column(
                mods(n, c, scope, el),
                verticalArrangement = if (center) Arrangement.spacedBy(g.dp, Alignment.CenterVertically) else Arrangement.spacedBy(g.dp),
                horizontalAlignment = if (center) Alignment.CenterHorizontally else if (n.optBoolean("end")) Alignment.End else Alignment.Start,
            ) { Kids(n, c, this, v) }
        }
        "row" -> {
            val g = gap(n, c)
            Row(
                mods(n, c, scope, el),
                horizontalArrangement = when {
                    n.optBoolean("center") -> Arrangement.spacedBy(g.dp, Alignment.CenterHorizontally)
                    n.optBoolean("end") -> Arrangement.spacedBy(g.dp, Alignment.End)
                    else -> Arrangement.spacedBy(g.dp)
                },
                verticalAlignment = Alignment.CenterVertically,
            ) {
                val ks = n.optJSONArray("k")
                val ex = ks != null && (0 until ks.length()).any { ks.getJSONObject(it).let { k -> k.optBoolean("expand") || (k.optString("e") == "space" && !k.has("n")) } }
                CompositionLocalProvider(LocalRowExpand provides ex) { Kids(n, c, this, v) }
            }
        }
        "stack" -> Box(mods(n, c, scope, el)) { Kids(n, c, this, v) }
        "text" -> {
            val fs = textSize(n, c)
            Text(
                vText(n.opt("x"), c),
                mods(n, c, scope, el),
                color = colorOf(n, c) ?: LocalContentColor.current,
                fontSize = fs.sp,
                fontWeight = if (n.optBoolean("bold")) FontWeight.SemiBold else null,
                fontStyle = if (n.optBoolean("italic")) FontStyle.Italic else null,
                maxLines = if (n.optBoolean("ellipsis")) 1 else Int.MAX_VALUE,
                overflow = TextOverflow.Ellipsis,
                textAlign = if (n.optBoolean("center")) TextAlign.Center else null,
            )
        }
        "icon" -> Box(mods(n, c, scope, el)) { XIcon(vText(n.opt("x"), c), textSize(n, c, 24f), colorOf(n, c) ?: LocalContentColor.current) }
        "image" -> ImageNode(n, c, scope, el)
        "avatar" -> Avatar(vv(n.opt("x"), c), nums(n, "size", c)?.firstOrNull() ?: 40f, mods(n, c, scope, el, clicks = true))
        "button" -> XButton(vText(n.opt("x"), c), colorOf(n, c), mods(n, c, scope, el, clicks = false), if (n.has("fs")) n.optDouble("fs").toFloat() else null) {
            n.optJSONObject("tap")?.let { Rt.run(c, it) }
        }
        "icon_button" -> IconButton(onClick = { n.optJSONObject("tap")?.let { Rt.run(c, it) } }, modifier = mods(n, c, scope, el, clicks = false)) {
            XIcon(vText(n.opt("x"), c), textSize(n, c, 24f), colorOf(n, c) ?: LocalContentColor.current)
        }
        "input" -> Input(n, c, scope)
        "segmented" -> Segmented(n, c, scope)
        "chip" -> {
            val col = colorOf(n, c)
            val tap = n.optJSONObject("tap")
            Surface(
                modifier = mods(n, c, scope, el, clicks = false),
                shape = RoundedCornerShape(999.dp),
                color = col?.copy(alpha = 0.12f) ?: Pal.surface,
                border = BorderStroke(1.dp, col?.copy(alpha = 0.45f) ?: Pal.line),
                onClick = { tap?.let { Rt.run(c, it) } },
            ) {
                Row(Modifier.defaultMinSize(minHeight = 34.dp).padding(horizontal = 14.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    if (n.has("avatar")) Avatar(vv(n.get("avatar"), c), 22f, Modifier)
                    Text(vText(n.opt("x"), c), fontSize = 14.sp, color = col ?: Pal.text, maxLines = 1)
                }
            }
        }
        "tag" -> {
            val col = colorOf(n, c)
            Text(
                vText(n.opt("x"), c), mods(n, c, scope, el).background(col?.copy(alpha = 0.14f) ?: Pal.surfaceHigh, RoundedCornerShape(999.dp)).padding(horizontal = 10.dp, vertical = 2.dp),
                fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = col ?: Pal.muted,
            )
        }
        "divider" -> HorizontalDivider(mods(n, c, scope, el), color = Pal.line)
        "space" -> {
            if (n.has("n")) Spacer(Modifier.size(n.optDouble("n").toFloat().dp))
            else Spacer(when (scope) {
                is ColumnScope -> with(scope) { Modifier.weight(1f) }
                is RowScope -> with(scope) { Modifier.weight(1f) }
                else -> Modifier
            })
        }
        "spinner" -> CircularProgressIndicator(mods(n, c, scope, el).size((if (n.has("n")) n.optDouble("n").toFloat() else 24f).dp), color = colorOf(n, c) ?: Pal.brand, strokeWidth = 2.5.dp)
        "for" -> {
            val vars = n.getJSONArray("vars")
            pairs(vv(n.get("src"), c)).forEachIndexed { i, (x, second) ->
                key(keyOf(x, i)) {
                    val fr = Fr(HashMap(), c.fr)
                    fr.vars[vars.getString(0)] = x
                    if (vars.length() > 1) fr.vars[vars.getString(1)] = second
                    Kids(n, Cx(c.inst, fr), scope, v)
                }
            }
        }
        "list" -> ListNode(n, c, scope, v)
        "empty" -> Empty(n, c, scope)
        "#c" -> Comp(n, c, scope, v)
        else -> {}
    }
}

private fun textSize(n: JSONObject, c: Cx, def: Float = 16f): Float {
    if (n.has("fs")) return n.optDouble("fs").toFloat()
    nums(n, "size", c)?.firstOrNull()?.let { return it }
    return def
}

private fun keyOf(x: Any?, i: Int): Any = when {
    x is Map<*, *> && x["id"] != null -> "r" + show(x["id"])
    x is XEnum -> "v" + x.value
    else -> "i$i"
}

@Composable
fun XButton(label: String, color: Color?, m: Modifier?, fs: Float? = null, onClick: () -> Unit) {
    val fm = LocalFocusManager.current
    Button(
        // like a button on the web, a tap takes the focus from the text box (and closes the keyboard);
        // an icon_button leaves it, so a chat's send button keeps the keyboard open
        onClick = { fm.clearFocus(); onClick() },
        modifier = (m ?: Modifier).defaultMinSize(minHeight = 44.dp),
        shape = RoundedCornerShape(12.dp),
        colors = ButtonDefaults.buttonColors(containerColor = color ?: Pal.brand, contentColor = Color.White),
        contentPadding = PaddingValues(horizontal = 18.dp, vertical = 11.dp),
    ) { Text(label, fontWeight = FontWeight.SemiBold, fontSize = (fs ?: 16f).sp) }
}

/** In dev builds, an icon by its name among all of Material's icons (a release build keeps only the icons it names). */
object Reflect {
    private val found = HashMap<String, androidx.compose.ui.graphics.vector.ImageVector?>()

    fun icon(n: String): androidx.compose.ui.graphics.vector.ImageVector? {
        if (found.containsKey(n)) return found[n]
        val v = find(n)
        found[n] = v
        return v
    }

    private fun find(n: String): androidx.compose.ui.graphics.vector.ImageVector? {
        if (n.isEmpty() || !n.all { it in 'a'..'z' || it in '0'..'9' || it == '_' }) return null
        var k = n.split('_').filter { it.isNotEmpty() }.joinToString("") { it.replaceFirstChar { c -> c.uppercaseChar() } }
        if (k.firstOrNull()?.isDigit() == true) k = "_$k"
        val holders = listOf<Pair<String, Any>>(
            "automirrored.outlined" to androidx.compose.material.icons.Icons.AutoMirrored.Outlined,
            "outlined" to androidx.compose.material.icons.Icons.Outlined,
        )
        for ((pkg, holder) in holders) {
            try {
                val c = Class.forName("androidx.compose.material.icons.$pkg.${k}Kt")
                return c.getMethod("get$k", holder.javaClass).invoke(null, holder) as androidx.compose.ui.graphics.vector.ImageVector
            } catch (e: Throwable) {
            }
        }
        return null
    }
}

@Composable
fun XIcon(name: String, size: Float, tint: Color) {
    val icon = Icons2.get(name)
    if (icon != null) Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(size.dp))
    else Box(Modifier.size(size.dp), contentAlignment = Alignment.Center) { Box(Modifier.size((size * 0.4f).dp).background(tint, CircleShape)) }
}

@Composable
fun ImageNode(n: JSONObject, c: Cx, scope: Any?, el: String) {
    val src = vv(n.opt("x"), c)?.let { show(it) }?.takeIf { it.isNotEmpty() }
    val size = nums(n, "size", c)
    val base = mods(n, c, scope, el)
    val shape = RoundedCornerShape(12.dp)
    if (src == null) {
        Box(base.size((size?.get(0) ?: 48f).dp).clip(shape).background(Pal.surfaceHigh), contentAlignment = Alignment.Center) { XIcon("image", 24f, Pal.muted) }
        return
    }
    val bmp = rememberImage(src)
    val m = if (size != null) base.size(size[0].dp, (size.getOrNull(1) ?: size[0]).dp)
    else if (bmp != null) base.fillMaxWidth().aspectRatio(bmp.width.toFloat() / maxOf(1, bmp.height))
    else base.fillMaxWidth().height(160.dp)
    if (bmp != null) Image(bmp, contentDescription = null, modifier = m.clip(shape), contentScale = ContentScale.Crop)
    else Box(m.clip(shape).background(Pal.surfaceHigh))
}

private fun userImage(u: Any?): String? {
    if (u is String) return null
    if (u !is Map<*, *>) return null
    for (k in listOf("avatar_url", "photo_url", "image_url", "avatar", "photo", "image", "picture")) {
        val x = u[k]
        if (x is String && x.isNotEmpty()) return x
        if (x is Map<*, *> && x["url"] is String) return x["url"] as String
    }
    return null
}

private fun initials(u: Any?): String {
    val n = if (u is String) u else show((u as? Map<*, *>)?.let { it["name"] ?: it["title"] } ?: "")
    val w = n.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }
    return ((w.firstOrNull()?.take(1) ?: "?") + (if (w.size > 1) w.last().take(1) else "")).uppercase()
}

@Composable
fun Avatar(u: Any?, size: Float, m: Modifier) {
    val src = userImage(u)
    val bmp = rememberImage(src)
    Box(m.size(size.dp).clip(CircleShape).background(Pal.brand.copy(alpha = 0.14f)), contentAlignment = Alignment.Center) {
        if (bmp != null) Image(bmp, contentDescription = null, modifier = Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        else Text(initials(u), color = Pal.brand, fontWeight = FontWeight.SemiBold, fontSize = (size * 0.38f).sp)
    }
}

@Composable
fun Input(n: JSONObject, c: Cx, scope: Any?) {
    val inst = c.inst ?: return
    val k = n.getString("bind")
    var owner: Inst? = inst
    while (owner != null && !owner.hasState(k)) owner = owner.lex
    val holder = owner ?: inst
    val cur = holder.s[k]
    val ed = cur as? Editor
    val text = if (ed != null) ed.text else show(cur)
    inst.ikeys.add(k)
    val lines = nums(n, "lines", c)
    val multi = lines != null && (lines.getOrNull(1) ?: lines[0]) > 1
    val kind = n.optString("kind", "text")
    val max = if (n.has("max")) num(vv(n.get("max"), c)).toInt() else null
    val readonly = n.has("readonly") && truthy(vv(n.get("readonly"), c))
    val hint = if (n.has("hint")) vText(n.get("hint"), c) else null
    var tf by remember { mutableStateOf(TextFieldValue(text, TextRange(text.length))) }
    var moved by remember { mutableIntStateOf(ed?.moved ?: 0) }
    if (tf.text != text || (ed != null && ed.moved != moved)) {
        val at = if (ed != null && ed.caret >= 0) minOf(ed.caret, text.length) else text.length
        tf = TextFieldValue(text, TextRange(at))
        moved = ed?.moved ?: 0
    }
    val focus = remember { FocusRequester() }
    val fm = LocalFocusManager.current
    if (ed != null) {
        ed.focus = { try { focus.requestFocus() } catch (e: Exception) {} }
        ed.unfocus = { fm.clearFocus() }
    }
    val err = inst.errs[k]
    val change = n.optJSONObject("change")
    Column(mods(n, c, scope, "input", clicks = false), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        OutlinedTextField(
            value = tf,
            onValueChange = { nv ->
                val t = if (max != null && nv.text.length > max) nv.text.take(max) else nv.text
                tf = nv.copy(text = t)
                if (ed != null) { ed.text = t; ed.caret = nv.selection.start } else {
                    holder.s[k] = if (kind == "number") (if (t.isBlank()) null else latin(t).toDoubleOrNull() ?: t) else t
                }
                inst.errs.remove(k)
                change?.let { Rt.run(c, it) }
                Rt.dirty()
            },
            modifier = Modifier.fillMaxWidth().focusRequester(focus),
            placeholder = hint?.let { { Text(it, color = Pal.muted) } },
            readOnly = readonly,
            singleLine = !multi,
            minLines = if (multi) lines!![0].toInt().coerceAtLeast(1) else 1,
            maxLines = if (multi) (lines!!.getOrNull(1) ?: lines[0]).toInt().coerceAtLeast(1) else 1,
            isError = err != null,
            shape = RoundedCornerShape(12.dp),
            visualTransformation = if (kind == "password") PasswordVisualTransformation() else VisualTransformation.None,
            keyboardOptions = KeyboardOptions(keyboardType = when (kind) {
                "password" -> KeyboardType.Password
                "email" -> KeyboardType.Email
                "tel" -> KeyboardType.Phone
                "number" -> KeyboardType.Decimal
                "url" -> KeyboardType.Uri
                else -> KeyboardType.Text
            }),
            colors = OutlinedTextFieldDefaults.colors(unfocusedBorderColor = Pal.line, focusedBorderColor = Pal.brand, unfocusedContainerColor = Pal.surface, focusedContainerColor = Pal.surface),
        )
        if (err != null) Text(err, color = Pal.c("error")!!, fontSize = 13.sp)
    }
}

@Composable
fun Segmented(n: JSONObject, c: Cx, scope: Any?) {
    val inst = c.inst ?: return
    val k = n.getString("bind")
    var owner: Inst? = inst
    while (owner != null && !owner.hasState(k)) owner = owner.lex
    val holder = owner ?: inst
    val opts = n.optJSONArray("opts") ?: JSONArray()
    val change = n.optJSONObject("change")
    Row(mods(n, c, scope, "segmented", clicks = false).background(Pal.surfaceHigh, RoundedCornerShape(12.dp)).padding(3.dp), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        for (i in 0 until opts.length()) {
            val o = opts.getJSONArray(i)
            val value = vv(o.get(0), c)
            val on = eq(holder.s[k], value)
            Text(
                o.getString(1),
                Modifier.clip(RoundedCornerShape(9.dp)).background(if (on) Pal.surface else Color.Transparent)
                    .clickable { holder.s[k] = value; change?.let { Rt.run(c, it) }; Rt.dirty() }
                    .padding(horizontal = 14.dp, vertical = 7.dp),
                fontSize = 14.sp, color = if (on) Pal.text else Pal.muted, fontWeight = if (on) FontWeight.SemiBold else null,
            )
        }
    }
}

@Composable
fun Empty(n: JSONObject, c: Cx, scope: Any?) {
    Column(mods(n, c, scope, "empty").fillMaxWidth().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        XIcon(n.optString("icon"), 48f, Pal.muted)
        Text(vText(n.opt("title"), c), fontWeight = FontWeight.SemiBold, fontSize = 16.sp, textAlign = TextAlign.Center)
        if (n.has("msg")) Text(vText(n.get("msg"), c), color = Pal.muted, fontSize = 14.sp, textAlign = TextAlign.Center)
    }
}

/** `list source as x`: a paged source loads more near its end, and pulls down to refresh. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ListNode(n: JSONObject, c: Cx, scope: Any?, v: Int) {
    val src = vv(n.get("src"), c)
    val paged = src as? Paged
    val items = arr(src)
    val name = n.getString("as")
    val g = gap(n, c)
    val m = mods(n, c, scope, "list")
    val empty = n.optJSONObject("empty")
    val itemCx = { x: Any? -> Cx(c.inst, Fr(hashMapOf(name to x), c.fr)) }
    if (items.isEmpty() && empty != null && paged?.loading != true) {
        Box(m) { Node(empty, c, null, v) }
        return
    }
    if (n.optBoolean("expand")) {
        val list = @Composable {
            LazyColumn(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(g.dp)) {
                itemsIndexed(items, key = { i, x -> keyOf(x, i) }) { i, x ->
                    Column(Modifier.fillMaxWidth()) { Kids(n, itemCx(x), this, v) }
                    if (paged != null && i >= items.size - 3) LaunchedEffect(items.size) { paged.more() }
                }
                if (paged != null && paged.loading && items.isNotEmpty()) {
                    item { Box(Modifier.fillMaxWidth().padding(16.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(Modifier.size(24.dp), color = Pal.brand, strokeWidth = 2.5.dp) } }
                }
            }
        }
        if (paged != null) {
            PullToRefreshBox(isRefreshing = paged.loading && paged.loaded, onRefresh = { paged.load(true) }, modifier = m) {
                if (items.isEmpty() && paged.loading) Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = Pal.brand) }
                else list()
            }
        } else Box(m) { list() }
        return
    }
    Column(m, verticalArrangement = Arrangement.spacedBy(g.dp)) {
        items.forEachIndexed { i, x -> key(keyOf(x, i)) { Column(Modifier.fillMaxWidth()) { Kids(n, itemCx(x), this, v) } } }
        if (paged != null && paged.loading) Box(Modifier.fillMaxWidth().padding(16.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(Modifier.size(24.dp), color = Pal.brand) }
        else if (paged != null && !paged.done && items.isNotEmpty()) LaunchedEffect(items.size) { paged.more() }
    }
}

/** `Tile(c)`: a component, found among the nested ones first; it keeps its states while it stays on screen. */
@Composable
fun Comp(n: JSONObject, c: Cx, scope: Any?, v: Int) {
    val name = n.getString("c")
    var owner: Inst? = c.inst
    var def: JSONObject? = null
    while (owner != null) {
        def = owner.comps.optJSONObject(name)
        if (def != null) break
        owner = owner.lex
    }
    if (def == null) def = A.uis.optJSONObject(name) ?: return
    val props = LinkedHashMap<String, Any?>()
    val a = n.optJSONArray("a") ?: JSONArray()
    for (i in 0 until a.length()) a.getJSONArray(i).let { props[it.getString(0)] = vv(it.get(1), c) }
    val d = def
    val inst = remember(name) { Inst(name, d, props, owner).also { it.start() } }
    inst.props = props
    DisposableEffect(inst) { onDispose { inst.dead = true } }
    Box(mods(n, c, scope, "component")) { RenderInst(inst, null, v) }
}
