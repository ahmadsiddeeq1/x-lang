// The X web runtime: values, API calls, screens, a small virtual DOM and navigation.
// An app's compiled code (app.js) registers its screens with X.screen and X.sheet, then calls X.start.
(function () {
  "use strict";
  const X = (window.X = {});
  let A = null; // the app: name, locale, timezone, enums, fields, endpoints, messages
  const SCREENS = [];
  const SHEETS = {};
  let token = null;
  let me = null;
  let epoch = 0; // bumped when someone signs in or out; loads made before it run again

  // ------------------------------------------------------------ storage

  function skey(k) {
    return "x:" + A.name + ":" + k;
  }
  function sget(k) {
    try {
      return localStorage.getItem(skey(k));
    } catch (e) {
      return null;
    }
  }
  function sset(k, v) {
    try {
      if (v == null) localStorage.removeItem(skey(k));
      else localStorage.setItem(skey(k), v);
    } catch (e) {}
  }

  // ------------------------------------------------------------ values

  const DAY = 86400000;
  class XTime {
    constructor(ms) {
      this.ms = ms;
    }
    toJSON() {
      return new Date(this.ms).toISOString();
    }
  }
  class XDate {
    constructor(days) {
      this.days = days;
    }
    toJSON() {
      return dateText(this.days);
    }
  }
  class XDur {
    constructor(ms) {
      this.ms = ms;
    }
    toJSON() {
      return Math.round(this.ms / 1000);
    }
  }
  class XEnumType {
    constructor(name) {
      this.name = name;
    }
  }
  class XEnum {
    constructor(type, value, label, cols) {
      this.type = type;
      this.value = value;
      this.label = label;
      this.cols = cols;
    }
    toString() {
      return this.value;
    }
    toJSON() {
      return this.value;
    }
  }
  class XError extends Error {
    constructor(code, message, status, errors, data) {
      super(message || human(code));
      this.code = code;
      this.status = status || 400;
      this.errors = errors || null;
      this.data = data == null ? null : data;
      this.success = false;
    }
  }
  X.Error = XError;

  function human(code) {
    const s = String(code == null ? "" : code).replace(/_/g, " ");
    return s.charAt(0).toUpperCase() + s.slice(1);
  }

  const enumCache = {};
  function enumOf(type) {
    if (enumCache[type]) return enumCache[type];
    const d = A.enums[type];
    if (!d) return null;
    const cols = d.c || [];
    const all = d.v.map((row) => {
      const c = {};
      cols.forEach((name, i) => (c[name] = row[2] ? (row[2][i] == null ? null : row[2][i]) : null));
      return new XEnum(type, row[0], row[1] == null ? human(row[0]) : row[1], c);
    });
    return (enumCache[type] = { all, map: new Map(all.map((e) => [e.value, e])), fns: d.f || {} });
  }
  function enumVal(type, v) {
    const E = enumOf(type);
    if (!E) return null;
    if (v instanceof XEnum) v = v.value;
    return E.map.get(v) || null;
  }
  X.enumType = (name) => new XEnumType(name);

  // turns a reply's JSON into values: times, dates and enum values by the field's name
  const ISO = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(:\d{2}(\.\d+)?)?(Z|[+-]\d{2}:?\d{2})$/;
  function hyd(v, k) {
    if (v == null) return null;
    if (Array.isArray(v)) return v.map((x) => hyd(x, k));
    if (typeof v === "object") {
      const o = {};
      for (const kk in v) o[kk] = hyd(v[kk], kk);
      return o;
    }
    if (typeof v === "string") {
      const f = k != null && A.fields ? A.fields[k] : null;
      if (f) {
        for (const t of f) {
          if (t === "@t") {
            const ms = Date.parse(v);
            if (!isNaN(ms)) return new XTime(ms);
          } else if (t === "@d") {
            const d = parseDate(v);
            if (d) return d;
          } else {
            const e = enumVal(t, v);
            if (e) return e;
          }
        }
      }
      if (ISO.test(v)) {
        const ms = Date.parse(v);
        if (!isNaN(ms)) return new XTime(ms);
      }
    }
    return v;
  }
  X.hyd = hyd;

  // the plain JSON a value is sent as: rows go as their id
  function toJ(v, top) {
    if (v == null) return null;
    if (v instanceof XEnum || v instanceof XTime || v instanceof XDate || v instanceof XDur) return v.toJSON();
    if (v instanceof Editor) return v.text;
    if (v instanceof Picker) return v.file ? v.file.name : null;
    if (Array.isArray(v)) return v.map((x) => toJ(x, false));
    if (typeof v === "object") {
      if (v.id != null && !top) return v.id;
      const o = {};
      for (const k in v) o[k] = toJ(v[k], false);
      return o;
    }
    return v;
  }
  function idOf(v) {
    return v != null && typeof v === "object" && !Array.isArray(v) && v.id != null ? v.id : v;
  }

  X.t = function truthy(v) {
    return !(v == null || v === false || v === 0 || v === "" || (Array.isArray(v) && v.length === 0));
  };

  function fmtNum(n) {
    if (Number.isInteger(n)) return String(n);
    if (!isFinite(n)) return String(n);
    return String(n);
  }
  X.show = function show(v) {
    if (v == null) return "";
    if (typeof v === "string") return v;
    if (typeof v === "number") return fmtNum(v);
    if (typeof v === "boolean") return v ? "true" : "false";
    if (v instanceof XEnum) return v.value;
    if (v instanceof XTime) return fmtTime(v.ms, "Y-m-d H:i");
    if (v instanceof XDate) return dateText(v.days);
    if (v instanceof XDur) return durText(v.ms);
    if (v instanceof XError) return v.message;
    if (v instanceof XEnumType) return v.name;
    if (v instanceof Editor) return v.text;
    if (v instanceof Picker) return v.file ? v.file.name : "";
    if (Array.isArray(v)) return v.map(show).join(", ");
    if (typeof v === "function") return "";
    try {
      return JSON.stringify(toJ(v, true));
    } catch (e) {
      return String(v);
    }
  };

  function prim(v) {
    if (v == null) return null;
    if (v instanceof XEnum) return v.value;
    if (v instanceof XTime || v instanceof XDur) return v.ms;
    if (v instanceof XDate) return v.days;
    if (v instanceof Editor) return v.text;
    if (v instanceof Picker) return v.file ? "#file" + v.file.name + v.file.size + v.file.lastModified : null;
    if (typeof v === "object" && !Array.isArray(v) && v.id != null && !(v instanceof XError)) return "#row" + v.id;
    return v;
  }
  X.eq = function eq(a, b) {
    const x = prim(a);
    const y = prim(b);
    if (x === y) return true;
    if (Array.isArray(x) && Array.isArray(y)) return x.length === y.length && x.every((v, i) => eq(v, y[i]));
    if (x && y && typeof x === "object" && typeof y === "object") return JSON.stringify(toJ(x, true)) === JSON.stringify(toJ(y, true));
    return false;
  };
  X.ne = (a, b) => !X.eq(a, b);
  function cmp(a, b) {
    const x = prim(a);
    const y = prim(b);
    if (x == null && y == null) return 0;
    if (x == null) return -1;
    if (y == null) return 1;
    if (typeof x === "string" && typeof y === "string") return x < y ? -1 : x > y ? 1 : 0;
    return x < y ? -1 : x > y ? 1 : 0;
  }
  X.lt = (a, b) => a != null && b != null && cmp(a, b) < 0;
  X.le = (a, b) => a != null && b != null && cmp(a, b) <= 0;
  X.gt = (a, b) => a != null && b != null && cmp(a, b) > 0;
  X.ge = (a, b) => a != null && b != null && cmp(a, b) >= 0;
  X.in_ = function (a, b) {
    if (b == null) return false;
    if (typeof b === "string") return b.includes(X.show(a));
    if (b instanceof Paged) b = b.items;
    if (Array.isArray(b)) return b.some((x) => X.eq(x, a));
    if (typeof b === "object") return X.show(a) in b;
    return false;
  };
  X.and = (a, b) => X.t(a) && X.t(b());
  X.or = (a, b) => X.t(a) || X.t(b());

  function num(v) {
    if (v == null) return 0;
    if (typeof v === "number") return v;
    const n = Number(v);
    return isNaN(n) ? 0 : n;
  }
  X.add = function (a, b) {
    if (typeof a === "string" || (typeof b === "string" && a != null)) return X.show(a) + X.show(b);
    if (a == null || b == null) return null;
    if (a instanceof XTime && b instanceof XDur) return new XTime(a.ms + b.ms);
    if (a instanceof XDur && b instanceof XTime) return new XTime(a.ms + b.ms);
    if (a instanceof XDate && b instanceof XDur) return new XDate(a.days + Math.floor(b.ms / DAY));
    if (a instanceof XDur && b instanceof XDur) return new XDur(a.ms + b.ms);
    if (Array.isArray(a)) return a.concat(Array.isArray(b) ? b : [b]);
    if (typeof a === "object" && typeof b === "object" && !(a instanceof XDur) && !(b instanceof XDur)) return Object.assign({}, a, b);
    return num(a) + num(b);
  };
  X.sub = function (a, b) {
    if (a == null || b == null) return null;
    if (a instanceof XTime && b instanceof XTime) return new XDur(a.ms - b.ms);
    if (a instanceof XTime && b instanceof XDur) return new XTime(a.ms - b.ms);
    if (a instanceof XDate && b instanceof XDate) return new XDur((a.days - b.days) * DAY);
    if (a instanceof XDate && b instanceof XDur) return new XDate(a.days - Math.floor(b.ms / DAY));
    if (a instanceof XDur && b instanceof XDur) return new XDur(a.ms - b.ms);
    return num(a) - num(b);
  };
  X.mul = (a, b) =>
    a == null || b == null ? null : a instanceof XDur ? new XDur(a.ms * num(b)) : b instanceof XDur ? new XDur(b.ms * num(a)) : num(a) * num(b);
  X.div = function (a, b) {
    if (a == null || b == null) return null;
    if (a instanceof XDur && b instanceof XDur) return b.ms === 0 ? null : a.ms / b.ms;
    if (num(b) === 0) throw new XError("server_error", "division by zero", 500);
    return a instanceof XDur ? new XDur(Math.trunc(a.ms / num(b))) : num(a) / num(b);
  };
  X.mod = function (a, b) {
    if (a == null || b == null) return null;
    const m = Math.abs(num(b));
    if (m === 0) throw new XError("server_error", "division by zero", 500);
    return ((num(a) % m) + m) % m;
  };
  X.neg = (a) => (a == null ? null : a instanceof XDur ? new XDur(-a.ms) : -num(a));
  X.dur = (ms) => new XDur(ms);
  X.range = function (a, b) {
    const out = [];
    for (let i = num(a); i <= num(b); i++) out.push(i);
    return out;
  };

  // ------------------------------------------------------------ time

  // the app's zone through the browser's own zone data (it knows daylight saving); the fixed
  // standard offset when the browser can't
  let ZF = undefined;
  function zoneFmt() {
    if (ZF !== undefined) return ZF;
    ZF = null;
    if (A.timezone && A.timezone !== "UTC" && typeof Intl !== "undefined") {
      try {
        ZF = new Intl.DateTimeFormat("en-US", {
          timeZone: A.timezone, hourCycle: "h23",
          year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", second: "2-digit",
        });
      } catch (e) {
        ZF = null;
      }
    }
    return ZF;
  }
  // the offset at a UTC time, in ms
  function offAt(ms) {
    const f = zoneFmt();
    if (!f) return (A.tz || 0) * 60000;
    const p = {};
    for (const x of f.formatToParts(new Date(ms))) p[x.type] = x.value;
    const local = Date.UTC(+p.year, +p.month - 1, +p.day, +p.hour % 24, +p.minute, +p.second);
    return Math.round((local - Math.floor(ms / 1000) * 1000) / 60000) * 60000;
  }
  function toLocal(ms) {
    return ms + offAt(ms);
  }
  // a wall-clock time to UTC: a time that happens twice is the first; one that doesn't moves forward
  function toUtc(local) {
    const before = offAt(local - DAY);
    const after = offAt(local + DAY);
    let best = null;
    for (const o of [before, after]) {
      const t = local - o;
      if (offAt(t) === o && (best === null || t < best)) best = t;
    }
    return best === null ? local - before : best;
  }
  function parts(localMs) {
    const d = new Date(localMs);
    return {
      y: d.getUTCFullYear(),
      mo: d.getUTCMonth() + 1,
      d: d.getUTCDate(),
      h: d.getUTCHours(),
      mi: d.getUTCMinutes(),
      s: d.getUTCSeconds(),
      wd: ((d.getUTCDay() + 6) % 7) + 1,
    };
  }
  const DAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
  const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
  const p2 = (n) => (n < 10 ? "0" : "") + n;
  // day and month names in the app's language (and region: ar-IQ has its own month names)
  let NAMES = null;
  function names() {
    if (NAMES) return NAMES;
    const lang = (A && A.locale) || "en";
    const en = { dl: DAYS, ds: DAYS.map((d) => d.slice(0, 3)), ml: MONTHS, ms: MONTHS.map((m) => m.slice(0, 3)), am: "AM", pm: "PM" };
    if (lang === "en" || typeof Intl === "undefined") return (NAMES = en);
    try {
      const loc = A.region ? lang + "-" + A.region : lang;
      const f = (o) => new Intl.DateTimeFormat(loc, Object.assign({ timeZone: "UTC" }, o));
      const n = { dl: [], ds: [], ml: [], ms: [], am: "AM", pm: "PM" };
      for (let i = 0; i < 7; i++) {
        const d = new Date(Date.UTC(2024, 0, 1 + i)); // 1 January 2024 was a Monday
        n.dl.push(f({ weekday: "long" }).format(d));
        n.ds.push(f({ weekday: "short" }).format(d));
      }
      for (let i = 0; i < 12; i++) {
        const d = new Date(Date.UTC(2024, i, 15));
        n.ml.push(f({ month: "long" }).format(d));
        n.ms.push(f({ month: "short" }).format(d));
      }
      const day = f({ hour: "numeric", hour12: true }).formatToParts(new Date(Date.UTC(2024, 0, 1, 9)));
      const eve = f({ hour: "numeric", hour12: true }).formatToParts(new Date(Date.UTC(2024, 0, 1, 21)));
      const ap = (ps) => (ps.find((x) => x.type === "dayPeriod") || {}).value;
      n.am = ap(day) || "AM";
      n.pm = ap(eve) || "PM";
      return (NAMES = n);
    } catch (e) {
      return (NAMES = en);
    }
  }
  function fmtLocal(localMs, pattern) {
    const p = parts(localMs);
    let out = "";
    let esc = false;
    for (const c of String(pattern)) {
      if (esc) {
        out += c;
        esc = false;
        continue;
      }
      switch (c) {
        case "\\": esc = true; break;
        case "d": out += p2(p.d); break;
        case "j": out += p.d; break;
        case "D": out += names().ds[p.wd - 1]; break;
        case "l": out += names().dl[p.wd - 1]; break;
        case "N": out += p.wd; break;
        case "m": out += p2(p.mo); break;
        case "n": out += p.mo; break;
        case "M": out += names().ms[p.mo - 1]; break;
        case "F": out += names().ml[p.mo - 1]; break;
        case "Y": out += p.y; break;
        case "y": out += p2(p.y % 100); break;
        case "H": out += p2(p.h); break;
        case "G": out += p.h; break;
        case "h": out += p2(p.h % 12 === 0 ? 12 : p.h % 12); break;
        case "g": out += p.h % 12 === 0 ? 12 : p.h % 12; break;
        case "i": out += p2(p.mi); break;
        case "s": out += p2(p.s); break;
        case "A": out += p.h < 12 ? names().am : names().pm; break;
        case "a": out += (p.h < 12 ? names().am : names().pm).toLowerCase(); break;
        default: out += c;
      }
    }
    return out;
  }
  function fmtTime(ms, pattern) {
    return fmtLocal(toLocal(ms), pattern);
  }
  function dateText(days) {
    return fmtLocal(days * DAY, "Y-m-d");
  }
  function parseDate(s) {
    const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(s);
    if (!m) return null;
    return new XDate(Math.floor(Date.UTC(+m[1], +m[2] - 1, +m[3]) / DAY));
  }
  function durText(ms) {
    if (ms % DAY === 0) return ms / DAY + "d";
    if (ms % 3600000 === 0) return ms / 3600000 + "h";
    if (ms % 60000 === 0) return ms / 60000 + "m";
    if (ms % 1000 === 0) return ms / 1000 + "s";
    return ms + "ms";
  }
  X.now = () => new XTime(Date.now());
  X.today = () => new XDate(Math.floor(toLocal(Date.now()) / DAY));

  function timeProp(t, k) {
    const local = toLocal(t.ms);
    const p = parts(local);
    switch (k) {
      case "date": return new XDate(Math.floor(local / DAY));
      case "year": return p.y;
      case "month": return p.mo;
      case "day": return p.d;
      case "hour": return p.h;
      case "minute": return p.mi;
      case "second": return p.s;
      case "weekday": return p.wd;
    }
    return null;
  }
  function dateProp(d, k) {
    const p = parts(d.days * DAY);
    switch (k) {
      case "start": return new XTime(toUtc(d.days * DAY));
      case "year": return p.y;
      case "month": return p.mo;
      case "day": return p.d;
      case "weekday": return p.wd;
      case "date": return d;
    }
    return null;
  }
  function durProp(d, k) {
    switch (k) {
      case "ms": return d.ms;
      case "seconds": return Math.floor(d.ms / 1000);
      case "minutes": return Math.floor(d.ms / 60000);
      case "hours": return Math.floor(d.ms / 3600000);
      case "days": return Math.floor(d.ms / DAY);
    }
    return null;
  }
  function numProp(n, k) {
    switch (k) {
      case "ms": return new XDur(n);
      case "seconds": return new XDur(n * 1000);
      case "minutes": return new XDur(n * 60000);
      case "hours": return new XDur(n * 3600000);
      case "days": return new XDur(n * DAY);
      case "abs": return Math.abs(n);
    }
    return null;
  }

  // ------------------------------------------------------------ text and lists

  const AR_DIGITS = /[٠-٩۰-۹]/g;
  function latin(s) {
    return s.replace(AR_DIGITS, (c) => String((c.charCodeAt(0) & 0xf) % 10));
  }
  const reCache = new Map();
  X.re = function (src, flags) {
    const k = src + "/" + flags;
    if (!reCache.has(k)) reCache.set(k, new RegExp(src, flags.replace(/[^imsu]/g, "")));
    return reCache.get(k);
  };
  function globalRe(re) {
    return re instanceof RegExp ? new RegExp(re.source, re.flags.includes("g") ? re.flags : re.flags + "g") : new RegExp(String(re).replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "g");
  }

  function textProp(s, k) {
    switch (k) {
      case "trim": return s.trim();
      case "lower": return s.toLowerCase();
      case "upper": return s.toUpperCase();
      case "len": case "length": case "count": return [...s].length;
      case "digits": return latin(s).replace(/\D/g, "");
      case "as_int": { const n = parseInt(latin(s).trim(), 10); return isNaN(n) ? null : n; }
      case "as_num": { const n = parseFloat(latin(s).trim()); return isNaN(n) ? null : n; }
      case "as_phone": { const d = latin(s).replace(/[^\d+]/g, ""); return d.replace(/\D/g, "").length >= 7 ? d : null; }
      case "empty": return s.length === 0;
      case "first": return s.length ? [...s][0] : null;
      case "last": return s.length ? [...s].slice(-1)[0] : null;
    }
    return null;
  }
  function textCall(s, m, a) {
    switch (m) {
      case "contains": return s.includes(X.show(a[0]));
      case "starts": return s.startsWith(X.show(a[0]));
      case "ends": return s.endsWith(X.show(a[0]));
      case "cut": {
        const n = a[0] == null ? 80 : Math.max(0, num(a[0]));
        const cs = [...s];
        if (cs.length <= n) return s;
        return cs.slice(0, Math.max(0, n - 1)).join("").trimEnd() + "…";
      }
      case "split": return s.split(a[0] instanceof RegExp ? a[0] : X.show(a[0]));
      case "matches": return a[0] instanceof RegExp ? a[0].test(s) : s.includes(X.show(a[0]));
      case "match": {
        const r = a[0] instanceof RegExp ? a[0].exec(s) : null;
        if (!r) return null;
        return r.length > 1 ? r.slice(1).map((x) => (x == null ? null : x)) : [r[0]];
      }
      case "replace": return s.replace(globalRe(a[0]), X.show(a[1]));
      case "format": return s;
    }
    return textProp(s, m);
  }

  function arr(v) {
    if (v == null) return [];
    if (Array.isArray(v)) return v;
    if (v instanceof Paged) return v.items;
    if (v instanceof XEnumType) return enumOf(v.name).all;
    if (typeof v === "string") return [...v];
    if (typeof v === "object" && Array.isArray(v.data)) return v.data;
    if (typeof v === "object" && !(v instanceof XEnum || v instanceof XTime || v instanceof XDate || v instanceof XDur)) return Object.entries(v);
    return [v];
  }
  // what `for a, b in xs` reads: an item and its index, or a map's key and value
  function pairs(v) {
    if (v != null && typeof v === "object" && !Array.isArray(v) && !(v instanceof Paged || v instanceof XEnumType) && !Array.isArray(v.data)) {
      if (!(v instanceof XEnum || v instanceof XTime || v instanceof XDate || v instanceof XDur)) return Object.entries(v);
    }
    return arr(v).map((x, i) => [x, i]);
  }
  X.iter = pairs;
  X.list = (v) => arr(v);
  X.obj = (v) => (v != null && typeof v === "object" && !Array.isArray(v) ? v : {});

  function listProp(o, k) {
    switch (k) {
      case "count": case "len": case "length": return o.length;
      case "first": return o.length ? o[0] : null;
      case "last": return o.length ? o[o.length - 1] : null;
      case "empty": return o.length === 0;
      case "sum": return o.reduce((s, x) => s + num(prim(x)), 0);
      case "max": return o.length ? o.reduce((m, x) => (cmp(x, m) > 0 ? x : m)) : null;
      case "min": return o.length ? o.reduce((m, x) => (cmp(x, m) < 0 ? x : m)) : null;
      case "avg": return o.length ? o.reduce((s, x) => s + num(prim(x)), 0) / o.length : null;
      case "unique": return listCall(o, "unique", []);
      case "shuffle": return o.slice().sort(() => Math.random() - 0.5);
      case "reverse": return o.slice().reverse();
      case "flat": return o.flat();
      case "items": case "data": return o;
    }
    return null;
  }
  function listCall(o, m, a) {
    const f = a[0];
    const fn = typeof f === "function" ? f : null;
    const val = (x, i) => (fn ? fn(x, i) : x);
    switch (m) {
      case "map": return o.map((x, i) => val(x, i));
      case "filter": case "where": return o.filter((x, i) => X.t(val(x, i)));
      case "find": return fn ? o.find((x) => X.t(fn(x))) ?? null : o.find((x) => X.eq(x, f)) ?? null;
      case "any": return fn ? o.some((x) => X.t(fn(x))) : o.length > 0;
      case "all": return o.every((x) => X.t(val(x)));
      case "none": return fn ? !o.some((x) => X.t(fn(x))) : o.length === 0;
      case "count": case "len": return fn ? o.filter((x) => X.t(fn(x))).length : o.length;
      case "sum": return o.reduce((s, x) => s + num(prim(val(x))), 0);
      case "avg": return o.length ? o.reduce((s, x) => s + num(prim(val(x))), 0) / o.length : null;
      case "max": case "min": {
        if (!o.length) return null;
        const vals = o.map((x) => val(x));
        return vals.reduce((best, x) => (m === "max" ? (cmp(x, best) > 0 ? x : best) : cmp(x, best) < 0 ? x : best));
      }
      case "first": return fn ? o.find((x) => X.t(fn(x))) ?? null : o.length ? o[0] : null;
      case "last": { if (!fn) return o.length ? o[o.length - 1] : null; for (let i = o.length - 1; i >= 0; i--) if (X.t(fn(o[i]))) return o[i]; return null; }
      case "sort": case "order": {
        const desc = !!(f && f.desc);
        const key = fn || ((x) => x);
        return o.slice().sort((x, y) => (desc ? -1 : 1) * cmp(key(x), key(y)));
      }
      case "unique": {
        const seen = new Set();
        return o.filter((x) => {
          const k = JSON.stringify(toJ(prim(val(x)), true));
          if (seen.has(k)) return false;
          seen.add(k);
          return true;
        });
      }
      case "take": case "limit": return o.slice(0, num(f));
      case "skip": return o.slice(num(f));
      case "group": {
        const g = new Map();
        for (const x of o) {
          const k = val(x);
          const kk = JSON.stringify(toJ(prim(k), true));
          if (!g.has(kk)) g.set(kk, { key: k, items: [] });
          g.get(kk).items.push(x);
        }
        return [...g.values()];
      }
      case "to_map": {
        const r = {};
        for (const x of o) r[X.show(val(x))] = typeof a[1] === "function" ? a[1](x) : x;
        return r;
      }
      case "join": return o.map(X.show).join(f == null ? ", " : X.show(f));
      case "add": case "push": o.push(f); dirty(); return o;
      case "remove": {
        for (let i = o.length - 1; i >= 0; i--) if (fn ? X.t(fn(o[i])) : X.eq(o[i], f)) o.splice(i, 1);
        dirty();
        return o;
      }
      case "contains": case "has": return o.some((x) => X.eq(x, f));
      case "index": return o.findIndex((x) => X.eq(x, f));
      case "reverse": return o.slice().reverse();
      case "shuffle": return o.slice().sort(() => Math.random() - 0.5);
      case "flat": return o.flat();
    }
    throw new XError("server_error", "lists have no '" + m + "'", 500);
  }

  // a member: fields of rows and maps, and the properties of every kind of value
  X.get = function get(o, k) {
    if (o == null) return null;
    if (Array.isArray(o)) return listProp(o, k);
    switch (typeof o) {
      case "string": return textProp(o, k);
      case "number": return numProp(o, k);
      case "boolean": return null;
      case "function": return null;
    }
    if (o instanceof XEnum) {
      if (k === "value") return o.value;
      if (k === "label") return o.label;
      if (k in o.cols) return o.cols[k];
      const f = enumOf(o.type).fns[k];
      return f ? f(o) : null;
    }
    if (o instanceof XEnumType) return k === "all" ? enumOf(o.name).all.slice() : enumVal(o.name, k);
    if (o instanceof XTime) return timeProp(o, k);
    if (o instanceof XDate) return dateProp(o, k);
    if (o instanceof XDur) return durProp(o, k);
    if (o instanceof Paged || o instanceof Editor || o instanceof Picker) return o.prop(k);
    if (o instanceof XError) return k === "message" ? o.message : o[k] === undefined ? null : o[k];
    const v = o[k];
    return v === undefined ? null : v;
  };
  // a bare name inside a list method's argument: the item's field when it has one, else what the name means
  // outside (an unknown name is text: an enum value or a code)
  X.fo = function (it, name, outer) {
    if (it != null && typeof it === "object" && !Array.isArray(it)) {
      if (it instanceof XEnum) {
        if (name === "value" || name === "label" || name in it.cols || enumOf(it.type).fns[name]) return X.get(it, name);
      } else if (!(it instanceof XTime || it instanceof XDate || it instanceof XDur || it instanceof XError || it instanceof Paged) && name in it) {
        return it[name] === undefined ? null : it[name];
      }
    }
    return outer();
  };
  X.f = (it, name) => X.fo(it, name, () => name);
  // a local used as a list method's argument: a function is called per item, anything else is read as above
  X.fa = (v, name) => (it, i) => (typeof v === "function" ? v(it, i) : X.fo(it, name, () => v));
  X.call = function call(o, m, a) {
    a = a || [];
    if (o == null) return null;
    if (Array.isArray(o)) return listCall(o, m, a);
    if (typeof o === "string") return textCall(o, m, a);
    if (o instanceof XTime && m === "format") return fmtTime(o.ms, a[0]);
    if (o instanceof XDate && m === "format") return fmtLocal(o.days * DAY, a[0]);
    if (o instanceof XEnumType && m === "parse") return enumVal(o.name, X.show(a[0]));
    if (o instanceof XEnum) {
      const ef = enumOf(o.type).fns[m];
      if (ef) return ef(o, ...a);
    }
    if (o instanceof Paged || o instanceof Editor || o instanceof Picker) return o.call(m, a);
    const f = o[m];
    if (typeof f === "function") return f.apply(null, a);
    if (m === "out") return o;
    throw new XError("server_error", "'" + m + "' isn't available in the apps", 500);
  };
  X.callv = function (f, a) {
    if (typeof f === "function") return f.apply(null, a || []);
    return null;
  };
  X.idx = function (o, i) {
    if (o == null) return null;
    if (o instanceof Paged) o = o.items;
    if (Array.isArray(o) || typeof o === "string") {
      const n = num(i);
      const v = o[n < 0 ? o.length + n : n];
      return v === undefined ? null : v;
    }
    const v = o[X.show(i)];
    return v === undefined ? null : v;
  };
  X.set = function (o, k, v) {
    if (o instanceof Editor && k === "text") o.text = X.show(v);
    else if (o != null && typeof o === "object") o[k] = v;
    dirty();
    return v;
  };
  X.seti = function (o, i, v) {
    if (o != null && typeof o === "object") o[Array.isArray(o) ? num(i) : X.show(i)] = v;
    dirty();
    return v;
  };
  X.pick = function (o, keys) {
    if (o == null) return null;
    const out = {};
    for (const k of keys) out[k] = X.get(o, k);
    return out;
  };
  X.desc = function (f) {
    const g = typeof f === "function" ? (x) => f(x) : (x) => x;
    g.desc = true;
    return g;
  };
  X.each = function (xs, fn) {
    const out = [];
    pairs(xs).forEach(([x, i]) => {
      let r = fn(x, i);
      r = Array.isArray(r) ? r : [r];
      const id = x != null && typeof x === "object" && x.id != null ? "r" + x.id : x instanceof XEnum ? "v" + x.value : "i" + i;
      r.forEach((v, j) => {
        if (v == null || v === false) return;
        if (typeof v === "object" && v.key == null) v.key = id + "." + j;
        out.push(v);
      });
    });
    return out;
  };
  X.fail = (code, status, data, msg, args) =>
    new XError(X.show(code), msg == null ? X.msg(code, args) : X.show(msg), status == null ? 400 : num(status), null, data == null ? null : data);
  X.invalid = (field, code) => new XError("validation_failed", X.msg(code), 422, { [field]: [X.msg(code)] });
  X.errv = (e) => (e instanceof XError ? e : new XError("server_error", e && e.message ? e.message : X.show(e), 500));
  X.cfg = {};
  X.nomodel = (name) => {
    throw new XError("server_error", name + " is a model: the apps read data through the API", 500);
  };
  X.noapi = (what) => {
    throw new XError("server_error", "no endpoint matches " + what, 500);
  };

  // ------------------------------------------------------------ built-in functions

  function best(items, sign) {
    let b = null;
    for (const x of items) if (x != null && (b == null || cmp(x, b) * sign > 0)) b = x;
    return b;
  }
  X.b = {
    max: (...a) => best(a.length === 1 ? arr(a[0]) : a, 1),
    min: (...a) => best(a.length === 1 ? arr(a[0]) : a, -1),
    round: (x, n) => {
      if (x == null) return null;
      const k = Math.pow(10, num(n));
      return Math.round(num(x) * k) / k;
    },
    floor: (x) => (x == null ? null : Math.floor(num(x))),
    ceil: (x) => (x == null ? null : Math.ceil(num(x))),
    abs: (x) => (x == null ? null : x instanceof XDur ? new XDur(Math.abs(x.ms)) : Math.abs(num(x))),
    clamp: (x, lo, hi) => (cmp(x, lo) < 0 ? lo : cmp(x, hi) > 0 ? hi : x),
    compact: (x) => {
      x = num(x);
      const a = Math.abs(x);
      let v, s;
      if (a >= 1e9) (v = x / 1e9), (s = "B");
      else if (a >= 1e6) (v = x / 1e6), (s = "M");
      else if (a >= 1e3) (v = x / 1e3), (s = "K");
      else return fmtNum(x);
      return fmtNum(Math.floor(v * 10) / 10) + s;
    },
    time_ago: (t) => {
      if (!(t instanceof XTime)) return null;
      const s = Math.floor((Date.now() - t.ms) / 1000);
      const lang = (A && A.locale) || "en";
      if (lang !== "en" && typeof Intl !== "undefined" && Intl.RelativeTimeFormat) {
        try {
          const rf = new Intl.RelativeTimeFormat(lang, { style: "narrow", numeric: "auto", numberingSystem: "latn" });
          if (s < 60) return rf.format(0, "second");
          const [n, u] = s < 3600 ? [s / 60, "minute"] : s < 86400 ? [s / 3600, "hour"] : s < 86400 * 7 ? [s / 86400, "day"] : s < 86400 * 365 ? [s / (86400 * 7), "week"] : [s / (86400 * 365), "year"];
          return rf.format(-Math.floor(n), u);
        } catch (e) {}
      }
      if (s < 60) return "now";
      if (s < 3600) return Math.floor(s / 60) + "m";
      if (s < 86400) return Math.floor(s / 3600) + "h";
      if (s < 86400 * 7) return Math.floor(s / 86400) + "d";
      if (s < 86400 * 365) return Math.floor(s / (86400 * 7)) + "w";
      return Math.floor(s / (86400 * 365)) + "y";
    },
    log: (...a) => console.log(...a.map(X.show)),
    list: (...a) => a,
    editor: () => new Editor(),
    picker: (accept, max) => new Picker(accept, max),
  };
  X.msg = function (key, args) {
    const k = X.show(key);
    const tpl = A && A.msgs && A.msgs[k];
    if (tpl == null) return human(k);
    return tpl.replace(/\{(\w+)\}/g, (all, n) => (args && n in args ? X.show(args[n]) : all));
  };
  // UI text that a messages entry translates
  X.tr = (text) => (A && A.tr && A.tr[text] != null ? A.tr[text] : text);
  X.me = () => me;
  X.signedIn = () => token != null;
  X.appInfo = () => ({ name: A.name, timezone: A.timezone, locale: A.locale });

  // a text box with a cursor: `state draft = editor()`
  class Editor {
    constructor() {
      this.text = "";
      this.el = null;
    }
    caret() {
      const el = this.el;
      return el && document.activeElement === el && el.selectionStart != null ? el.selectionStart : this.text.length;
    }
    prop(k) {
      switch (k) {
        case "text": return this.text;
        case "before_cursor": return this.text.slice(0, this.caret());
        case "clear": case "focus": case "unfocus": return this.call(k, []);
      }
      return null;
    }
    call(m, a) {
      const el = this.el;
      switch (m) {
        case "clear":
          this.text = "";
          dirty();
          return null;
        case "focus":
          if (el) setTimeout(() => el.focus());
          return null;
        case "unfocus":
          if (el) el.blur();
          return null;
        case "replace_before_cursor": {
          const pos = this.caret();
          const before = this.text.slice(0, pos).replace(a[0] instanceof RegExp ? a[0] : globalRe(a[0]), X.show(a[1]));
          this.text = before + this.text.slice(pos);
          dirty();
          setTimeout(() => {
            if (el) {
              el.value = this.text;
              el.focus();
              el.setSelectionRange(before.length, before.length);
            }
          });
          return null;
        }
      }
      return textCall(this.text, m, a);
    }
  }

  // a file the person picks: `state photo = picker("image/*", 5MB)`; an API call sends it as the file
  function sizeText(n) {
    return n >= 1048576 ? +(n / 1048576).toFixed(1) + " MB" : n >= 1024 ? Math.round(n / 1024) + " KB" : n + " B";
  }
  class Picker {
    constructor(accept, max) {
      this.accept = accept == null ? "" : String(accept);
      this.max = typeof max === "number" ? max : null;
      this.file = null;
      this.url = null;
    }
    prop(k) {
      const f = this.file;
      switch (k) {
        case "picked": return f != null;
        case "name": return f ? f.name : null;
        case "size": return f ? f.size : null;
        case "type": return f ? f.type || null : null;
        case "url": return this.url;
        case "pick": case "clear": return this.call(k, []);
      }
      return null;
    }
    call(m) {
      if (m === "pick") return this.pick();
      if (m === "clear") {
        this.set(null);
        dirty();
      }
      return null;
    }
    set(f) {
      if (this.url) URL.revokeObjectURL(this.url);
      this.file = f;
      this.url = f ? URL.createObjectURL(f) : null;
    }
    // opens the system's file picker: true when a file was chosen (call it first in a tap's action)
    pick() {
      return new Promise((resolve) => {
        const inp = document.createElement("input");
        inp.type = "file";
        if (this.accept) inp.accept = this.accept;
        inp.style.display = "none";
        document.body.appendChild(inp);
        let done = false;
        const finish = (ok) => {
          if (done) return;
          done = true;
          inp.remove();
          dirty();
          resolve(ok);
        };
        inp.addEventListener("change", () => {
          const f = inp.files && inp.files[0];
          if (!f) return finish(false);
          if (this.max != null && f.size > this.max) {
            toast((A.locale === "ar" ? "حجم الملف أكبر من " : "The file is larger than ") + sizeText(this.max) + ".", true);
            return finish(false);
          }
          this.set(f);
          finish(true);
        });
        inp.addEventListener("cancel", () => finish(false));
        inp.click();
      });
    }
    // the file as the API reads it in JSON: data:<type>;name=<name>;base64,...
    dataUrl() {
      const f = this.file;
      return new Promise((resolve, reject) => {
        const r = new FileReader();
        r.onload = () => {
          const s = String(r.result);
          resolve("data:" + (f.type || "application/octet-stream") + ";name=" + encodeURIComponent(f.name) + ";base64," + s.slice(s.indexOf(",") + 1));
        };
        r.onerror = () => reject(r.error);
        r.readAsDataURL(f);
      });
    }
  }

  // ------------------------------------------------------------ API calls

  X.api = async function ($, i, vals, args, extra) {
    const e = A.eps[i];
    let url = A.api || "";
    e.u.forEach((part, j) => {
      url += part;
      if (j < vals.length) url += encodeURIComponent(X.show(idOf(vals[j])));
    });
    const auto = !!(extra && extra.$auto);
    if (auto && !e.pub && token == null) return null; // a screen's data that needs sign-in, while signed out
    const data = {};
    for (const k in args || {}) {
      const v = args[k];
      if (v instanceof Picker) data[k] = v.file ? await v.dataUrl() : null;
      else if (v !== undefined) data[k] = toJ(v, false);
    }
    if (extra) for (const k in extra) if (k !== "$auto" && extra[k] != null) data[k] = extra[k];
    const h = { Accept: "application/json", "Accept-Language": A.locale || "en" };
    if (token) h.Authorization = "Bearer " + token;
    let body;
    if (e.m === "GET") {
      const q = Object.keys(data)
        .filter((k) => data[k] != null)
        .map((k) => encodeURIComponent(k) + "=" + encodeURIComponent(typeof data[k] === "object" ? JSON.stringify(data[k]) : String(data[k])))
        .join("&");
      if (q) url += "?" + q;
    } else {
      h["Content-Type"] = "application/json";
      body = JSON.stringify(data);
    }
    let res;
    // replies read before are kept, and shown when the network is down
    const keep = e.m === "GET" && typeof caches !== "undefined";
    try {
      res = await fetch(url, { method: e.m, headers: h, body });
      if (keep && res.ok) {
        const copy = res.clone();
        caches.open(API_CACHE).then((c) => c.put(url, copy)).catch(() => {});
      }
      setOffline(false);
    } catch (err) {
      if (keep) {
        try {
          res = await (await caches.open(API_CACHE)).match(url);
        } catch (e2) {}
      }
      if (!res) throw new XError("network_error", A.locale === "ar" ? "تعذّر الاتصال بالخادم." : "Can't reach the server. Check your connection.", 0);
      setOffline(true);
    }
    let j = null;
    try {
      j = await res.json();
    } catch (err) {}
    if (!res.ok) {
      if (res.status === 401) clearAuth();
      const o = j && typeof j === "object" ? j : {};
      throw new XError(o.code || "server_error", o.message || res.statusText || human(o.code || "server_error"), res.status, o.errors || null, o.data == null ? null : hyd(o.data));
    }
    const o = j && typeof j === "object" && !Array.isArray(j) ? j : null;
    let out;
    const isPage = o && ("next_cursor" in o || (o.meta && o.meta.pagination));
    if (isPage) out = { data: hyd(o.data) || [], meta: o.meta || null, next_cursor: o.next_cursor == null ? null : o.next_cursor };
    else if (e.plain) out = hyd(j);
    else out = hyd(o ? o.data : null);
    if (out && typeof out === "object" && typeof out.token === "string" && out.token_type === "Bearer") setAuth(out.token, out.user == null ? null : out.user);
    if (e.out) clearAuth();
    return out;
  };

  // offline: the API replies kept for reading without a network, and the notice shown while they are
  const API_CACHE = "x-api";
  let offline = false;
  let offEl = null;
  function setOffline(on) {
    if (on === offline) return;
    offline = on;
    if (!offEl) {
      offEl = document.createElement("div");
      offEl.className = "x-offline";
      offEl.setAttribute("role", "status");
      document.body.appendChild(offEl);
    }
    offEl.textContent = A.locale === "ar" ? "لا يوجد اتصال: تُعرض بيانات محفوظة" : "Offline: showing saved data";
    offEl.classList.toggle("x-on", on);
  }
  function forgetReplies() {
    if (typeof caches !== "undefined") caches.delete(API_CACHE).catch(() => {});
  }

  function setAuth(t, user) {
    forgetReplies();
    token = t;
    me = user;
    sset("token", t);
    sset("me", user == null ? null : JSON.stringify(toJ(user, true)));
    epoch++;
  }
  function clearAuth() {
    if (token == null && me == null) return;
    forgetReplies();
    token = null;
    me = null;
    sset("token", null);
    sset("me", null);
    epoch++;
    dirty();
  }

  // ------------------------------------------------------------ data that screens load

  function keyOf(deps) {
    try {
      return JSON.stringify(deps.map((d) => toJ(prim(d), true)));
    } catch (e) {
      return String(Math.random());
    }
  }
  // a derived value that calls the API: loads again when its inputs change
  class Load {
    constructor(inst, deps, fetch) {
      this.inst = inst;
      this.deps = deps;
      this.fetch = fetch;
      this.value = null;
      this.loaded = false;
      this.loading = false;
      this.error = null;
      this.key = undefined;
      this.epoch = -1;
      this.seq = 0;
    }
    sync() {
      const k = keyOf(this.deps());
      if (k !== this.key || this.epoch !== epoch) {
        this.key = k;
        this.epoch = epoch;
        this.run();
      }
      return this.value;
    }
    async run() {
      const seq = ++this.seq;
      this.loading = true;
      try {
        const v = await this.fetch();
        if (seq === this.seq) {
          this.value = v;
          this.loaded = true;
          this.error = null;
        }
      } catch (e) {
        if (seq === this.seq) this.error = X.errv(e);
      } finally {
        if (seq === this.seq) {
          this.loading = false;
          dirty();
        }
      }
    }
  }
  // `paged get ...`: pages loaded as the list scrolls
  class Paged {
    constructor(inst, deps, fetch, onFirst) {
      this.inst = inst;
      this.deps = deps;
      this.fetch = fetch;
      this.onFirst = onFirst;
      this.items = [];
      this.meta = null;
      this.loading = false;
      this.loaded = false;
      this.error = null;
      this.done = false;
      this.page = 0;
      this.cursor = null;
      this.cmode = false;
      this.key = undefined;
      this.epoch = -1;
      this.seq = 0;
      this.timer = 0;
    }
    sync() {
      const k = keyOf(this.deps());
      if (k !== this.key || this.epoch !== epoch) {
        const now = this.key === undefined || this.epoch !== epoch;
        this.key = k;
        this.epoch = epoch;
        clearTimeout(this.timer);
        if (now) this.load(true);
        else {
          this.loading = true;
          this.timer = setTimeout(() => this.load(true), 250);
        }
      }
      return this;
    }
    async load(first) {
      const seq = ++this.seq;
      this.loading = true;
      if (first) this.error = null;
      dirty();
      try {
        const extra = { $auto: true };
        if (!first) {
          if (this.cmode) extra.cursor = this.cursor;
          else extra.page = this.page + 1;
        }
        const r = await this.fetch(extra);
        if (seq !== this.seq || this.inst.dead) return;
        let rows = [];
        let more = false;
        if (r == null) rows = [];
        else if (Array.isArray(r)) rows = r;
        else {
          rows = Array.isArray(r.data) ? r.data : [];
          this.meta = r.meta || null;
          if (r.next_cursor !== undefined && !(r.meta && r.meta.pagination)) {
            this.cmode = true;
            this.cursor = r.next_cursor;
            more = r.next_cursor != null;
          } else if (r.meta && r.meta.pagination) {
            const pg = r.meta.pagination;
            this.page = pg.current_page;
            more = pg.current_page < pg.last_page;
          }
        }
        this.items = first ? rows : this.items.concat(rows);
        this.done = !more;
        this.loaded = true;
        if (first && this.onFirst && r != null) {
          try {
            await this.onFirst(r);
          } catch (e) {
            console.error(e);
          }
        }
      } catch (e) {
        if (seq === this.seq) this.error = X.errv(e);
      } finally {
        if (seq === this.seq) {
          this.loading = false;
          dirty();
        }
      }
    }
    more() {
      if (!this.done && !this.loading && !this.error) this.load(false);
    }
    prop(k) {
      switch (k) {
        case "items": return this.items;
        case "meta": return this.meta;
        case "loading": return this.loading;
        case "error": return this.error;
        case "refresh": return this.load(true);
        case "count": case "len": return this.items.length;
        case "empty": return this.items.length === 0;
      }
      return listProp(this.items, k);
    }
    call(m, a) {
      switch (m) {
        case "refresh": return this.load(true);
        case "insert_first":
          this.items = [a[0]].concat(this.items);
          dirty();
          return null;
        case "remove": {
          const f = a[0];
          this.items = this.items.filter((x) => !(typeof f === "function" ? X.t(f(x)) : X.eq(x, f)));
          dirty();
          return null;
        }
      }
      return listCall(this.items, m, a);
    }
  }

  // ------------------------------------------------------------ instances of screens, sheets and components

  let iid = 0;
  function mkInst(f, props, parent) {
    const $ = { id: ++iid, s: {}, p: props || {}, errs: {}, ikeys: new Set(), loads: [], parent, dead: false };
    $.load = (deps, fetch) => {
      const L = new Load($, deps, fetch);
      $.loads.push(L);
      const get = () => (L.loaded || L.loading || L.error ? L.value : L.sync());
      // `d = x`: shows x until the data loads again (a load still on its way is dropped)
      get.set = (v) => {
        L.seq++;
        L.value = v;
        L.loaded = true;
        L.loading = false;
        L.error = null;
        dirty();
        return v;
      };
      return get;
    };
    $.paged = (deps, fetch, onFirst) => {
      const P = new Paged($, deps, fetch, onFirst);
      const get = () => P.sync();
      get.set = (v) => {
        P.items = arr(v).slice();
        dirty();
        return v;
      };
      return get;
    };
    try {
      $.view = f($);
    } catch (e) {
      console.error(e);
      $.view = () => errBox($, e);
    }
    return $;
  }
  function renderInst($) {
    try {
      for (const L of $.loads) L.sync();
      if ($.loads.some((L) => !L.loaded && L.error)) return errBox($, null);
      if ($.loads.some((L) => !L.loaded)) return X.e("col", { center: true, pad: [32] }, [X.e("spinner", {})]);
      $.ikeys = new Set();
      return $.view();
    } catch (e) {
      console.error(e);
      return errBox($, e);
    }
  }
  function errBox($, e) {
    const L = $.loads.find((x) => x.error);
    const err = e || (L && L.error);
    const msg = err ? err.message || String(err) : "";
    return X.e("col", { center: true, pad: [32], gap: 12 }, [
      X.e("icon", { name: "error", color: "error", fs: 40 }),
      X.e("text", { center: true }, [msg]),
      X.e("button", { tap: () => { $.loads.forEach((x) => x.error && x.run()); dirty(); } }, [A.locale === "ar" ? "إعادة المحاولة" : "Try again"]),
    ]);
  }
  X.ss = function ($, k, v) {
    $.s[k] = v;
    dirty();
    return v;
  };
  X.run = async function ($, fn) {
    try {
      await fn();
    } catch (e) {
      X.error($, e);
    } finally {
      dirty();
    }
  };

  // ------------------------------------------------------------ the virtual DOM

  X.e = (t, p, k) => ({ t, p: p || {}, k: k == null ? [] : k });
  X.c = (f, name, p) => ({ t: "#c", f, name, p: p || {} });
  // children in order, each with its place in the view as written (`pk`): an element hidden by `if` keeps
  // its place, so the ones after it stay the same elements (a focused text box keeps its focus)
  function norm(kids) {
    const out = [];
    const walk = (k, path) => {
      if (k == null || k === false || k === true) return;
      if (Array.isArray(k)) return k.forEach((x, i) => walk(x, path === "" ? String(i) : path + "." + i));
      if (typeof k === "object") {
        if (k.pk == null) k.pk = path;
        return out.push(k);
      }
      out.push({ t: "#t", s: String(k), pk: path });
    };
    walk(kids, "");
    return out;
  }
  function mk(tag, cls, kids, extra) {
    const L = { tag, cls: cls || [], st: [], at: {}, ev: {}, kids: norm(kids || []), bind: null, mount: null };
    if (extra) Object.assign(L, extra);
    return L;
  }
  function raw(t, tag, cls, kids, extra) {
    return { t, L: mk(tag, cls, kids, extra) };
  }

  const COLORS = new Set(["muted", "brand", "accent", "error", "surface", "surface_high", "text", "gray", "grey", "primary", "success", "warning", "danger", "info", "indigo", "blue", "green", "red", "amber", "orange", "purple", "pink", "teal", "cyan", "black", "white"]);
  function color(c) {
    if (c == null) return null;
    c = c instanceof XEnum ? c.value : X.show(c);
    if (!c) return null;
    if (c[0] === "#") return c;
    if (COLORS.has(c) || (A.colors && c in A.colors)) return "var(--x-" + c + ")";
    return c;
  }
  const px = (n) => num(n) + "px";
  // icons that point one way, mirrored in right-to-left apps (the same set Android mirrors)
  const MIRRORED = new Set(
    "accessible accessible_forward add_to_home_screen airplane_ticket align_horizontal_left align_horizontal_right alt_route announcement arrow_back arrow_back_ios arrow_forward arrow_forward_ios arrow_left arrow_right arrow_right_alt article assignment assignment_return assistant_direction backspace battery_unknown bluetooth_searching branding_watermark call_made call_merge call_missed call_missed_outgoing call_received call_split chat chrome_reader_mode comment compare_arrows contact_support directions_bike directions_run directions_walk drive_file_move dvr event_note exit_to_app fact_check featured_play_list featured_video feed follow_the_signs format_align_left format_align_right format_indent_decrease format_indent_increase format_list_bulleted format_textdirection_l_to_r format_textdirection_r_to_l forward forward_to_inbox grading help help_center help_outline input insert_comment insert_drive_file keyboard_arrow_left keyboard_arrow_right keyboard_backspace keyboard_return keyboard_tab label label_important label_off last_page launch library_books list list_alt live_help login logout manage_search menu_book menu_open merge_type message missed_video_call mobile_screen_share more multiline_chart navigate_before navigate_next next_plan next_week not_listed_location note note_add notes offline_share open_in_new outbound phone_callback phone_forwarded phone_missed playlist_add playlist_add_check playlist_play queue_music read_more receipt_long redo reply reply_all rotate_left rotate_right rtt rule schedule_send screen_share segment send send_and_archive send_to_mobile short_text shortcut show_chart sort speaker_notes star_half sticky_note_2 stop_screen_share subject text_snippet toc trending_down trending_flat trending_up undo view_list view_quilt view_sidebar volume_down volume_mute volume_off volume_up wrap_text wysiwyg".split(" ")
  );
  function iconV(name, cls) {
    // `flag_outlined`, `send_rounded`: names in Flutter's style draw the plain icon of the font
    let n = X.show(name).replace(/(.)_(outlined|outline|rounded|sharp|filled)$/, "$1");
    if (n === "copy") n = "content_copy";
    const c = ["x-icon"].concat(MIRRORED.has(n) ? ["x-mirror"] : [], cls || []);
    return raw("#icon", "span", c, [n], { at: { "aria-hidden": "true" } });
  }
  function userImage(u) {
    for (const k of ["avatar_url", "photo_url", "image_url", "avatar", "photo", "image", "picture"]) {
      const v = X.get(u, k);
      if (typeof v === "string" && v) return v;
      if (v && typeof v === "object" && typeof v.url === "string") return v.url;
    }
    return null;
  }
  function initials(u) {
    const n = typeof u === "string" ? u : X.show(X.get(u, "name") || X.get(u, "title") || "");
    const w = n.trim().split(/\s+/).filter(Boolean);
    return ((w[0] || "?")[0] + (w.length > 1 ? w[w.length - 1][0] : "")).toUpperCase();
  }

  // an element vnode becomes a DOM description: tag, classes, style, attributes, events and children
  function lower(v) {
    const p = v.p;
    const t = v.t;
    const L = mk("div", ["x-" + t], null);
    let kids = v.k;
    switch (t) {
      case "col": case "row": case "stack": case "text": break;
      case "icon":
        L.tag = "span";
        L.at["aria-hidden"] = "true";
        kids = [X.show(p.name)];
        break;
      case "image":
        if (p.src) {
          L.tag = "img";
          L.at.src = X.show(p.src);
          L.at.alt = "";
          L.at.loading = "lazy";
        } else {
          L.cls.push("x-noimg");
          kids = [iconV("image")];
        }
        break;
      case "avatar": {
        const src = userImage(p.user);
        kids = src ? [raw("#img", "img", [], [], { at: { src, alt: "" } })] : [initials(p.user)];
        break;
      }
      case "button":
        L.tag = "button";
        L.at.type = "button";
        if (p.disabled) L.at.disabled = true;
        break;
      case "icon_button":
        L.tag = "button";
        L.at.type = "button";
        L.at["aria-label"] = X.show(p.name).replace(/_/g, " ");
        kids = [iconV(p.name)];
        break;
      case "input": return lowerInput(v);
      case "segmented": {
        const [inst, k] = p.bind;
        kids = p.opts.map(([val, label]) =>
          raw("#seg", "button", ["x-seg-b", X.eq(inst.s[k], val) ? "x-on" : ""], [label], {
            at: { type: "button" },
            ev: { click: () => { inst.s[k] = val; dirty(); if (p.change) p.change(); } },
          })
        );
        break;
      }
      case "chip":
        L.tag = "button";
        L.at.type = "button";
        if (p.avatar != null) kids = [lower(X.e("avatar", { user: p.avatar, size: 22 }))].concat(kids);
        break;
      case "tag":
        L.tag = "span";
        break;
      case "divider":
        L.at.role = "separator";
        break;
      case "space":
        if (p.n != null) L.st.push("flex:0 0 " + px(p.n), "width:" + px(p.n), "height:" + px(p.n));
        else L.cls.push("x-grow");
        break;
      case "spinner":
        if (p.n != null) L.st.push("width:" + px(p.n), "height:" + px(p.n));
        L.at.role = "progressbar";
        break;
      case "empty":
        kids = [iconV(p.icon), raw("#et", "div", ["x-empty-t"], [p.title]), p.msg != null ? raw("#em", "div", ["x-empty-m"], [p.msg]) : null];
        break;
      case "list": {
        kids = listKids(v);
        const src = p.src;
        if (src instanceof Paged) L.mount = (el) => pullToRefresh(el, src);
        break;
      }
    }
    mods(L, p, t);
    if (p.tap) {
      const tap = p.tap;
      L.ev.click = (e) => {
        e.stopPropagation();
        tap();
      };
      L.cls.push("x-tap");
    }
    if (p.long_press) {
      const lp = p.long_press;
      L.ev.contextmenu = (e) => {
        e.preventDefault();
        e.stopPropagation();
        lp();
      };
    }
    L.kids = norm(kids);
    v.L = L;
    return v;
  }
  function mods(L, p, t) {
    const s = L.st;
    if (p.pad != null) {
      const a = p.pad;
      if (a.length === 1) s.push("padding:" + px(a[0]));
      else s.push("padding-inline-start:" + px(a[0]), "padding-top:" + px(a[1]), "padding-inline-end:" + px(a[2] == null ? a[0] : a[2]), "padding-bottom:" + px(a[3] == null ? a[1] : a[3]));
    }
    if (p.gap != null) s.push("gap:" + px(p.gap));
    if (p.expand) L.cls.push("x-expand");
    if (p.center) L.cls.push("x-center");
    if (p.end) L.cls.push("x-end");
    if (p.scroll) L.cls.push("x-scroll");
    if (p.bold) L.cls.push("x-bold");
    if (p.italic) L.cls.push("x-italic");
    if (p.ellipsis) L.cls.push("x-ellipsis");
    if (p.safe) L.cls.push("x-safe");
    if (p.bg != null) s.push("background:" + color(p.bg));
    if (p.color != null) {
      const c = color(p.color);
      if (c) {
        s.push("--c:" + c);
        L.cls.push("x-colored");
      }
    }
    if (p.fs != null) s.push("font-size:" + px(p.fs));
    if (p.w != null) s.push("width:" + p.w);
    if (p.size != null) {
      const sz = Array.isArray(p.size) ? p.size : [p.size];
      if (t === "icon" || t === "text") s.push("font-size:" + px(sz[0]));
      else s.push("width:" + px(sz[0]), "height:" + px(sz[1] == null ? sz[0] : sz[1]), "flex:none");
    }
  }
  function lowerInput(v) {
    const p = v.p;
    const [inst, k] = p.bind;
    const cur = inst.s[k];
    const ed = cur instanceof Editor ? cur : null;
    const lines = p.lines || null;
    const multi = !!(lines && (lines[1] || lines[0]) > 1);
    const box = mk(multi ? "textarea" : "input", ["x-input"], null);
    const at = box.at;
    if (p.hint != null) at.placeholder = X.show(p.hint);
    if (p.max != null) at.maxlength = num(p.max);
    if (p.readonly) at.readonly = true;
    if (multi) {
      at.rows = num(lines[0]) || 1;
      box.st.push("max-height:calc(" + (num(lines[1] || lines[0]) * 1.45) + "em + 24px)");
    } else {
      at.type = { password: "password", email: "email", tel: "tel", number: "number", url: "url" }[p.kind] || "text";
      if (p.kind === "number") at.inputmode = "decimal";
      if (p.kind === "email") at.autocomplete = "email";
      if (p.kind === "password") at.autocomplete = k.includes("confirm") ? "new-password" : "current-password";
      if (p.kind === "tel") at.autocomplete = "tel";
    }
    box.bind = { inst, k, ed, kind: p.kind, change: p.change };
    if (p.tap) box.ev.click = () => p.tap();
    inst.ikeys.add(k);
    const err = inst.errs[k];
    const L = mk("div", ["x-field", err ? "x-bad" : ""], [{ t: "#box", L: box }, err ? raw("#ferr", "div", ["x-ferr"], [err]) : null]);
    mods(L, p, "input");
    v.L = L;
    return v;
  }
  function listKids(v) {
    const p = v.p;
    const src = p.src;
    const isP = src instanceof Paged;
    const items = arr(src);
    const kids = [];
    items.forEach((it, i) => {
      let r = norm(p.item ? p.item(it, i) : []);
      const w = r.length === 1 ? r[0] : X.e("col", {}, r);
      w.key = it != null && typeof it === "object" && it.id != null ? "r" + it.id : "i" + i;
      kids.push(w);
    });
    const keyed = (v, k) => (v && typeof v === "object" ? Object.assign(v, { key: k }) : v);
    if (isP && src.error && items.length === 0) {
      kids.push(keyed(raw("#lerr", "div", ["x-loadrow", "x-err"], [src.error.message, raw("#retry", "button", ["x-link"], [A.locale === "ar" ? "إعادة المحاولة" : "Try again"], { at: { type: "button" }, ev: { click: () => src.load(true) } })]), "$err"));
    } else if (items.length === 0 && !(isP && (src.loading || !src.loaded)) && p.empty) {
      kids.push(keyed(p.empty, "$empty"));
    }
    if (isP && src.loading) kids.push(keyed(raw("#lspin", "div", ["x-loadrow"], [raw("#sp", "div", ["x-spinner"], [])]), "$spin"));
    else if (isP && !src.done && !src.error && src.loaded) kids.push(keyed(raw("#sent", "div", ["x-sentinel"], [], { mount: (el) => watch(el, src) }), "$more"));
    return kids;
  }
  // pull to refresh: a paged list pulled down at the top of its scroll, on a touch screen
  function scroller(el) {
    for (let e = el; e && e !== document.body; e = e.parentElement) {
      const oy = getComputedStyle(e).overflowY;
      if ((oy === "auto" || oy === "scroll") && e.scrollHeight > e.clientHeight) return e;
    }
    return document.scrollingElement || document.documentElement;
  }
  let pullEl = null;
  function pullShow(el, d, spinning) {
    if (!pullEl) {
      pullEl = document.createElement("div");
      pullEl.className = "x-pull";
      pullEl.innerHTML = '<div class="x-spinner"></div>';
      document.body.appendChild(pullEl);
    }
    pullEl.style.top = Math.max(0, el.getBoundingClientRect().top) + "px";
    pullEl.style.transform = "translate(-50%, " + (d - 48) + "px) rotate(" + Math.round(d * 4) + "deg)";
    pullEl.style.opacity = String(Math.min(1, d / 64));
    pullEl.classList.toggle("x-on", !!spinning);
  }
  function pullHide() {
    if (!pullEl) return;
    pullEl.style.opacity = "0";
    pullEl.style.transform = "translate(-50%, -48px)";
    pullEl.classList.remove("x-on");
  }
  function pullToRefresh(el, src) {
    el._pullSrc = src;
    if (el._pull) return;
    el._pull = true;
    // the browser's own pull (which reloads the page) gives way to the list's
    document.documentElement.style.overscrollBehaviorY = "contain";
    let y0 = null;
    let d = 0;
    let sc = null;
    el.addEventListener("touchstart", (e) => {
      sc = scroller(el);
      y0 = !el._pulling && e.touches.length === 1 && sc.scrollTop <= 0 ? e.touches[0].clientY : null;
      d = 0;
    }, { passive: true });
    el.addEventListener("touchmove", (e) => {
      if (y0 == null) return;
      if (sc.scrollTop > 0) {
        y0 = null;
        pullHide();
        return;
      }
      d = Math.min(96, Math.max(0, (e.touches[0].clientY - y0) * 0.5));
      if (d > 0) pullShow(el, d, false);
    }, { passive: true });
    const end = async () => {
      if (y0 == null) return;
      y0 = null;
      if (d < 64) return pullHide();
      el._pulling = true;
      pullShow(el, 64, true);
      try {
        await el._pullSrc.load(true);
      } catch (err) {}
      el._pulling = false;
      pullHide();
    };
    el.addEventListener("touchend", end);
    el.addEventListener("touchcancel", () => {
      y0 = null;
      pullHide();
    });
  }

  let io = null;
  function watch(el, src) {
    el._src = src;
    if (el._watched) return;
    el._watched = true;
    if (!io) {
      io = new IntersectionObserver(
        (entries) => {
          for (const en of entries) if (en.isIntersecting && en.target._src) en.target._src.more();
        },
        { rootMargin: "300px" }
      );
    }
    io.observe(el);
  }

  function same(o, v) {
    if (!o || o.t !== v.t || o.key !== v.key) return false;
    if (v.t === "#c") return o.f === v.f;
    if (v.t === "#i") return o.inst === v.inst;
    if (v.t === "#t") return true;
    if (!v.L) lower(v);
    return !!o.L && o.L.tag === v.L.tag;
  }
  function create(v, pi) {
    if (v.t === "#t") return (v.d = document.createTextNode(v.s));
    if (v.t === "#c" || v.t === "#i") {
      if (v.t === "#c") v.inst = mkInst(v.f, v.p, pi);
      v.sub = norm([renderInst(v.inst)])[0] || X.e("col", {});
      create(v.sub, v.inst);
      return (v.d = v.sub.d);
    }
    if (!v.L) lower(v);
    const L = v.L;
    const el = document.createElement(L.tag);
    v.d = el;
    apply(el, L, null);
    for (const k of L.kids) el.appendChild(create(k, pi));
    if (L.mount) L.mount(el);
    return el;
  }
  function update(o, v, pi) {
    if (v.t === "#t") {
      v.d = o.d;
      if (o.s !== v.s) v.d.nodeValue = v.s;
      return;
    }
    if (v.t === "#c" || v.t === "#i") {
      if (v.t === "#c") {
        v.inst = o.inst;
        v.inst.p = v.p;
      }
      const sub = norm([renderInst(v.inst)])[0] || X.e("col", {});
      v.sub = patch(o.sub, sub, v.inst);
      v.d = v.sub.d;
      return;
    }
    if (!v.L) lower(v);
    const el = (v.d = o.d);
    apply(el, v.L, o.L);
    kidsUpdate(el, o.L.kids, v.L.kids, pi);
    if (v.L.mount) v.L.mount(el);
  }
  function patch(o, v, pi) {
    if (o && same(o, v)) update(o, v, pi);
    else {
      create(v, pi);
      if (o && o.d && o.d.parentNode) o.d.parentNode.replaceChild(v.d, o.d);
      if (o) dispose(o);
    }
    return v;
  }
  function dispose(o) {
    if (!o) return;
    if (o.t === "#c") {
      if (o.inst) o.inst.dead = true;
      dispose(o.sub);
    } else if (o.t === "#i") dispose(o.sub);
    else if (o.L) o.L.kids.forEach(dispose);
  }
  function kkey(v, i) {
    return v.key != null ? "k" + v.key : "p" + (v.pk != null ? v.pk : i) + v.t + (v.t === "#c" ? v.name : "");
  }
  function kidsUpdate(el, olds, news, pi) {
    const map = new Map();
    olds.forEach((o, i) => map.set(kkey(o, i), o));
    const used = new Set();
    news.forEach((v, i) => {
      const o = map.get(kkey(v, i));
      if (o && !used.has(o) && same(o, v)) {
        used.add(o);
        update(o, v, pi);
      } else create(v, pi);
    });
    olds.forEach((o) => {
      if (!used.has(o)) {
        dispose(o);
        if (o.d && o.d.parentNode === el) el.removeChild(o.d);
      }
    });
    let next = null;
    for (let i = news.length - 1; i >= 0; i--) {
      const d = news[i].d;
      if (d.parentNode !== el || d.nextSibling !== next) el.insertBefore(d, next);
      next = d;
    }
  }
  function apply(el, L, oL) {
    const cls = L.cls.filter(Boolean).join(" ");
    if (el.className !== cls) el.className = cls;
    const css = L.st.join(";");
    if (!oL || oL.st.join(";") !== css) {
      const h = el.style.height;
      el.style.cssText = css;
      if (L.bind && h) el.style.height = h;
    }
    for (const a in L.at) {
      const val = L.at[a];
      if (val == null || val === false) el.removeAttribute(a);
      else {
        const s = val === true ? "" : String(val);
        if (el.getAttribute(a) !== s) el.setAttribute(a, s);
      }
    }
    if (oL) for (const a in oL.at) if (!(a in L.at)) el.removeAttribute(a);
    el.onclick = L.ev.click || null;
    el.oncontextmenu = L.ev.contextmenu || null;
    if (L.bind) bindInput(el, L.bind);
  }
  function bindInput(el, b) {
    const cur = b.ed ? b.ed.text : b.inst.s[b.k];
    if (b.ed) b.ed.el = el;
    if (b.kind === "number") {
      const same = el.value.trim() === "" ? cur == null : Number(el.value) === cur;
      if (!same) el.value = cur == null ? "" : X.show(cur);
    } else {
      const want = cur == null ? "" : X.show(cur);
      if (el.value !== want) el.value = want;
    }
    el._b = b;
    if (!el._bound) {
      el._bound = true;
      el.addEventListener("input", () => {
        const b2 = el._b;
        const rawv = el.value;
        if (b2.ed) b2.ed.text = rawv;
        else b2.inst.s[b2.k] = b2.kind === "number" ? (rawv.trim() === "" ? null : Number(rawv)) : rawv;
        delete b2.inst.errs[b2.k];
        if (b2.k.endsWith("_confirmation")) delete b2.inst.errs[b2.k.slice(0, -13)];
        if (el.tagName === "TEXTAREA") grow(el);
        dirty();
        if (b2.change) b2.change();
      });
    }
    if (el.tagName === "TEXTAREA") setTimeout(() => grow(el));
  }
  // a text box with `lines 1..4` grows with its text up to its most lines
  function grow(el) {
    el.style.height = "auto";
    el.style.height = el.scrollHeight + 2 + "px";
  }

  // ------------------------------------------------------------ rendering

  let rootEl = null;
  let rootV = null;
  let queued = false;
  function dirty() {
    if (queued || !A) return;
    queued = true;
    Promise.resolve().then(render);
  }
  X.dirty = dirty;
  function render() {
    queued = false;
    const cur = nav.stack[nav.pos];
    if (!cur) return;
    const kids = [Object.assign(raw("#screen", "main", ["x-screen"], [{ t: "#i", inst: cur.inst, key: "i" }]), { key: "s" + cur.id })];
    sheets.forEach((sh) => kids.push(sheetV(sh)));
    if (menu) kids.push(menuV());
    if (toasts.length) kids.push(raw("#toasts", "div", ["x-toasts"], toasts.map((t) => Object.assign(raw("#toast", "div", ["x-toast", t.err ? "x-err" : ""], [t.msg]), { key: "t" + t.id })), { at: { role: "status", "aria-live": "polite" } }));
    if (devProblems) kids.push(devV());
    const v = raw("#root", "div", ["x-app"], kids);
    rootV = patch(rootV, v, null);
    if (rootV.d.parentNode !== rootEl) rootEl.appendChild(rootV.d);
    // the page behind an open sheet or menu stays still
    document.documentElement.classList.toggle("x-locked", !!(sheets.length || menu));
  }

  // ------------------------------------------------------------ sheets, menus and notices

  let sheets = [];
  let sid = 0;
  function sheetV(sh) {
    // `height 74%`: a fixed share of the screen, where an `expand` list scrolls; otherwise as tall as its content
    const h = sh.height ? String(sh.height).replace(/%$/, "dvh") : null;
    const panel = raw("#panel", "div", ["x-sheet", h ? "x-fixed" : ""], [{ t: "#i", inst: sh.inst, key: "i" }], { at: { role: "dialog", "aria-modal": "true" } });
    if (h) panel.L.st.push("height:" + h);
    const bd = raw("#bd", "div", ["x-backdrop"], [], { ev: { click: () => closeSheet(sh) } });
    return Object.assign(raw("#sheet", "div", ["x-sheet-wrap"], [bd, panel]), { key: "sh" + sh.id });
  }
  function closeSheet(sh) {
    sheets = sheets.filter((x) => x !== sh);
    sh.inst.dead = true;
    dirty();
  }
  X.open = function ($, name, props) {
    const d = SHEETS[name];
    if (!d) {
      const s = SCREENS.find((x) => x.name === name);
      if (s && s.route != null) return X.go($, s.route.replace(/:(\w+)/g, (m, n) => encodeURIComponent(X.show(idOf(props[n])))));
      throw new XError("server_error", "no sheet named " + name, 500);
    }
    menu = null;
    sheets.push({ id: ++sid, inst: mkInst(d.f, props || {}, $), height: d.height });
    dirty();
  };

  let menu = null;
  X.menu = function ($, items) {
    menu = { $, items: items.filter((it) => it.show) };
    dirty();
  };
  function menuV() {
    const m = menu;
    const items = m.items.map((it, i) =>
      Object.assign(
        raw("#mi", "button", ["x-mi", it.error ? "x-err" : ""], [it.icon ? iconV(it.icon) : null, raw("#ml", "span", [], [X.show(it.label)])], {
          at: { type: "button" },
          ev: { click: () => { menu = null; X.run(m.$, it.act); } },
        }),
        { key: "m" + i }
      )
    );
    const bd = raw("#bd", "div", ["x-backdrop"], [], { ev: { click: () => { menu = null; dirty(); } } });
    return Object.assign(raw("#menu", "div", ["x-sheet-wrap", "x-menu"], [bd, raw("#panel", "div", ["x-sheet"], items, { at: { role: "menu" } })]), { key: "menu" });
  }

  let toasts = [];
  let tid = 0;
  function toast(msg, err) {
    const t = { id: ++tid, msg: X.show(msg), err: !!err };
    toasts.push(t);
    if (toasts.length > 3) toasts.shift();
    dirty();
    setTimeout(() => {
      toasts = toasts.filter((x) => x !== t);
      dirty();
    }, err ? 5000 : 3000);
  }
  X.toast = (msg) => toast(X.tr(X.show(msg)), false);
  X.error = function ($, e) {
    const err = X.errv(e);
    if (!(e instanceof XError)) console.error(e);
    // field errors show under their inputs; the toast says what no input on the screen shows
    let msg = err.message;
    if (err.errors && $) {
      $.errs = {};
      let other = null;
      for (const k in err.errors) {
        const m = err.errors[k];
        const text = Array.isArray(m) ? X.show(m[0]) : X.show(m);
        $.errs[k] = text;
        if (!$.ikeys.has(k) && other == null) other = text;
      }
      msg = other;
    }
    if (msg) toast(msg, true);
    dirty();
  };
  X.copy = function (text) {
    try {
      navigator.clipboard.writeText(X.show(text));
    } catch (e) {}
  };
  X.haptic = function (kind) {
    try {
      if (navigator.vibrate) navigator.vibrate(kind === "select" ? 5 : 10);
    } catch (e) {}
  };
  const debs = new Map();
  X.debounce = function ($, key, ms, fn) {
    const k = $.id + ":" + key;
    clearTimeout(debs.get(k));
    debs.set(k, setTimeout(() => X.run($, fn), ms));
  };
  X.needLogin = function ($) {
    if (token != null) return true;
    if (A.login) X.go($, A.login);
    else toast(A.locale === "ar" ? "سجّل الدخول أولاً." : "Sign in first.", true);
    return false;
  };

  // ------------------------------------------------------------ navigation

  X.screen = (name, meta, f) => SCREENS.push({ name, route: meta.route, params: meta.params || [], f, segs: meta.route == null ? null : meta.route.split("/").filter(Boolean) });
  X.sheet = (name, meta, f) => (SHEETS[name] = { name, height: meta.height, params: meta.params || [], f });

  const nav = { stack: [], pos: -1 };
  let nid = 0;
  function matchRoute(path) {
    const segs = path.split("?")[0].split("/").filter(Boolean).map((s) => {
      try {
        return decodeURIComponent(s);
      } catch (e) {
        return s;
      }
    });
    for (const s of SCREENS) {
      if (!s.segs || s.segs.length !== segs.length) continue;
      const props = {};
      let ok = true;
      s.segs.forEach((pat, i) => {
        if (pat[0] === ":") props[pat.slice(1)] = segs[i];
        else if (pat !== segs[i]) ok = false;
      });
      if (!ok) continue;
      for (const [n, ty] of s.params) if (n in props && (ty === "int" || ty === "num")) props[n] = Number(props[n]);
      return { s, props };
    }
    return null;
  }
  function notFound($) {
    return () =>
      X.e("col", { center: true, pad: [32], gap: 12 }, [
        X.e("icon", { name: "explore_off", color: "muted", fs: 48 }),
        X.e("text", { bold: true, fs: 18 }, [A.locale === "ar" ? "الصفحة غير موجودة" : "Page not found"]),
        X.e("button", { tap: () => X.go($, A.home || "/") }, [A.locale === "ar" ? "الرئيسية" : "Home"]),
      ]);
  }
  function entry(path, withVal) {
    const m = matchRoute(path);
    let inst;
    if (m) {
      if (withVal !== undefined) {
        const free = m.s.params.find(([n]) => !(n in m.props));
        if (free) m.props[free[0]] = withVal;
      }
      inst = mkInst(m.s.f, m.props, null);
    } else inst = mkInst(notFound, { path }, null);
    return { id: ++nid, path, inst };
  }
  X.go = function ($, path, withVal) {
    path = X.show(path);
    sheets.forEach((s) => (s.inst.dead = true));
    sheets = [];
    menu = null;
    const e = entry(path, withVal);
    nav.stack.length = nav.pos + 1;
    nav.stack.push(e);
    nav.pos++;
    hpush(e.id, path);
    window.scrollTo(0, 0);
    dirty();
  };
  X.back = function () {
    if (menu) {
      menu = null;
      return dirty();
    }
    if (sheets.length) return closeSheet(sheets[sheets.length - 1]);
    if (nav.pos > 0) {
      nav.pos--;
      hback(1);
    } else {
      const e = entry(A.home || "/");
      nav.stack = [e];
      nav.pos = 0;
      hreplace(e.id, e.path);
    }
    dirty();
  };

  // history changes run one at a time: a step back finishes before the next push
  const hq = [];
  let hbusy = false;
  let htimer = 0;
  function hpush(id, path) {
    hq.push(["push", id, path]);
    hrun();
  }
  function hreplace(id, path) {
    hq.push(["replace", id, path]);
    hrun();
  }
  function hback(n) {
    hq.push(["back", n]);
    hrun();
  }
  function hrun() {
    while (!hbusy && hq.length) {
      const op = hq.shift();
      if (op[0] === "push") history.pushState({ x: op[1] }, "", op[2]);
      else if (op[0] === "replace") history.replaceState({ x: op[1] }, "", op[2]);
      else {
        hbusy = true;
        history.go(-op[1]);
        htimer = setTimeout(hdone, 700);
      }
    }
  }
  function hdone() {
    clearTimeout(htimer);
    hbusy = false;
    hrun();
  }
  function onPop(ev) {
    if (hbusy) return hdone();
    // the browser's back or forward button
    const id = ev.state && ev.state.x;
    sheets.forEach((s) => (s.inst.dead = true));
    sheets = [];
    menu = null;
    const i = nav.stack.findIndex((e) => e.id === id);
    if (i >= 0) nav.pos = i;
    else {
      const e = entry(location.pathname);
      nav.stack.length = nav.pos + 1;
      nav.stack.push(e);
      nav.pos = nav.stack.length - 1;
      history.replaceState({ x: e.id }, "", location.pathname + location.search);
    }
    dirty();
  }

  // ------------------------------------------------------------ dev mode

  let devProblems = null;
  function devV() {
    return Object.assign(
      raw("#dev", "div", ["x-dev"], [raw("#dh", "div", ["x-dev-h"], ["x check: " + devProblems.length + " problem" + (devProblems.length === 1 ? "" : "s") + "; the page shows the last version that passed"])].concat(devProblems.map((p, i) => Object.assign(raw("#dp", "div", ["x-dev-p"], [p]), { key: "p" + i })))),
      { key: "dev" }
    );
  }
  function devPoll() {
    setInterval(async () => {
      try {
        const r = await fetch("/_x/dev", { cache: "no-store" });
        const j = await r.json();
        if (j.build && j.build !== A.build) return location.reload();
        const p = j.problems && j.problems.length ? j.problems : null;
        if (JSON.stringify(p) !== JSON.stringify(devProblems)) {
          devProblems = p;
          dirty();
        }
      } catch (e) {}
    }, 1000);
  }

  // ------------------------------------------------------------ start

  X.start = function (app) {
    A = app;
    A.enums = A.enums || {};
    const root = document.documentElement;
    root.lang = A.locale || "en";
    root.dir = A.dir || "ltr";
    for (const k in A.colors || {}) root.style.setProperty("--x-" + k, A.colors[k]);
    token = sget("token");
    try {
      const m = sget("me");
      me = m ? hyd(JSON.parse(m)) : null;
    } catch (e) {
      me = null;
    }
    rootEl = document.getElementById("x-app") || document.body;
    window.addEventListener("popstate", onPop);
    // Escape closes the menu, then the top sheet
    window.addEventListener("keydown", (ev) => {
      if (ev.key === "Escape" && (menu || sheets.length)) {
        ev.preventDefault();
        X.back();
      }
    });
    let path = location.pathname;
    let search = location.search;
    if (!matchRoute(path) && path === "/" && A.home && A.home !== "/") {
      path = A.home;
      search = "";
    }
    const e = entry(path);
    nav.stack = [e];
    nav.pos = 0;
    history.replaceState({ x: e.id }, "", path + search);
    render();
    if (A.dev) devPoll();
    // offline use: built apps keep their page and scripts in a service worker; in dev, it would keep old
    // versions, so it goes
    if ("serviceWorker" in navigator && window.isSecureContext) {
      if (A.dev) {
        navigator.serviceWorker.getRegistrations().then((rs) => rs.forEach((r) => r.unregister())).catch(() => {});
        if (typeof caches !== "undefined") caches.keys().then((ks) => ks.forEach((k) => k.startsWith("x-shell-") && caches.delete(k))).catch(() => {});
      } else {
        navigator.serviceWorker.register("/x-sw.js").catch(() => {});
      }
    }
    window.addEventListener("online", () => {
      if (!offline) return;
      setOffline(false);
      epoch++;
      dirty();
    });
  };
})();
