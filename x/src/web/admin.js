// The X admin panel: a small page that draws the `admin` block from <path>/_api.
(function () {
  "use strict";
  const CFG = window.XADMIN || { api: "/admin/_api", base: "/admin" };
  const KEY = "x-admin:" + CFG.base;
  const S = { boot: null, schema: null, token: localStorage.getItem(KEY) || "", shell: null, narrow: localStorage.getItem(KEY + ":narrow") === "1" };
  let AR = false;
  const app = document.getElementById("app");

  // ---------------------------------------------------------------- words

  const T = {
    en: {
      signin: "Sign in", signin_to: "Sign in to manage {x}", email: "Email", phone: "Phone number", password: "Password", search: "Search",
      new_: "New {x}", create: "Create", create_more: "Create & add another", save: "Save changes", cancel: "Cancel", del: "Delete", edit: "Edit",
      sure: "Are you sure?", del_one: "Delete this {x}?", del_many: "Delete {n} selected?", saved: "Saved", created: "Created", deleted: "Deleted",
      none: "No {x} yet", none_found: "Nothing matches", of: "{a}–{b} of {n}", signout: "Sign out", all: "All", yes: "Yes", no: "No",
      selected: "{n} selected", del_sel: "Delete", clear: "Clear", remove: "Remove", choose: "Choose a file", change: "Change", columns: "Columns",
      confirm: "Confirm", type_search: "Type to search…", no_match: "No matches", too_big: "The file is larger than {x}.", bad_type: "This type of file is not allowed.",
      failed: "Something went wrong.", offline: "Can't reach the server.", collapse: "Collapse menu", menu: "Menu", show_pw: "Show password",
      reorder: "Drag to reorder", open: "Open", skipped: "{n} could not be deleted.", none_sel: "—", fix: "Please fix the highlighted fields.",
      prev: "Previous", next: "Next", loading: "Loading…", upto: "Up to {x}",
    },
    ar: {
      signin: "تسجيل الدخول", signin_to: "سجّل الدخول لإدارة {x}", email: "البريد الإلكتروني", phone: "رقم الهاتف", password: "كلمة المرور", search: "بحث",
      new_: "إضافة {x}", create: "إنشاء", create_more: "إنشاء وإضافة آخر", save: "حفظ التغييرات", cancel: "إلغاء", del: "حذف", edit: "تعديل",
      sure: "هل أنت متأكد؟", del_one: "حذف {x}؟", del_many: "حذف {n} من العناصر المحددة؟", saved: "تم الحفظ", created: "تمت الإضافة", deleted: "تم الحذف",
      none: "لا يوجد {x} بعد", none_found: "لا توجد نتائج مطابقة", of: "{a}–{b} من {n}", signout: "تسجيل الخروج", all: "الكل", yes: "نعم", no: "لا",
      selected: "تم تحديد {n}", del_sel: "حذف", clear: "إلغاء التحديد", remove: "إزالة", choose: "اختر ملفاً", change: "تغيير", columns: "الأعمدة",
      confirm: "تأكيد", type_search: "اكتب للبحث…", no_match: "لا توجد نتائج", too_big: "حجم الملف أكبر من {x}.", bad_type: "نوع الملف غير مسموح.",
      failed: "حدث خطأ ما.", offline: "تعذّر الاتصال بالخادم.", collapse: "طي القائمة", menu: "القائمة", show_pw: "إظهار كلمة المرور",
      reorder: "اسحب لإعادة الترتيب", open: "فتح", skipped: "تعذّر حذف {n}.", none_sel: "—", fix: "يرجى تصحيح الحقول المحددة.",
      prev: "السابق", next: "التالي", loading: "جارٍ التحميل…", upto: "حتى {x}",
    },
  };
  function t(k, vars) {
    let s = T[AR ? "ar" : "en"][k] || k;
    if (vars) for (const v in vars) s = s.split("{" + v + "}").join(vars[v]);
    return s;
  }

  // ---------------------------------------------------------------- the page

  function h(tag, attrs, ...kids) {
    const el = document.createElement(tag);
    if (attrs) {
      for (const k in attrs) {
        const v = attrs[k];
        if (v == null || v === false) continue;
        if (k === "class") el.className = v;
        else if (k === "style") {
          for (const s in v) if (v[s] != null) el.style.setProperty(s, v[s]);
        } else if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
        else if (k === "value" || k === "checked" || k === "disabled" || k === "selected") el[k] = v;
        else el.setAttribute(k, v === true ? "" : v);
      }
    }
    put(el, kids);
    return el;
  }
  function put(el, ...cs) {
    for (const c of cs) {
      if (c == null || c === false) continue;
      if (Array.isArray(c)) put(el, ...c);
      else el.appendChild(typeof c === "object" ? c : document.createTextNode(String(c)));
    }
    return el;
  }
  function clear(el) {
    while (el.firstChild) el.removeChild(el.firstChild);
    return el;
  }
  const enc = encodeURIComponent;

  const ICONS = {
    "book-open": "menu_book", users: "group", user: "person", "user-group": "groups", "user-circle": "account_circle", "no-symbol": "block",
    "check-circle": "check_circle", "x-circle": "cancel", "x-mark": "close", "academic-cap": "school", "document-text": "description",
    document: "draft", "question-mark-circle": "help", cog: "settings", "cog-6-tooth": "settings", "shopping-bag": "shopping_bag",
    "shopping-cart": "shopping_cart", calendar: "calendar_month", "calendar-days": "calendar_month", clock: "schedule", "chart-bar": "bar_chart",
    "chart-pie": "pie_chart", tag: "sell", photo: "image", bell: "notifications", envelope: "mail", phone: "call", heart: "favorite",
    trash: "delete", pencil: "edit", "pencil-square": "edit_square", plus: "add", "archive-box": "inventory_2", "building-office": "apartment",
    "building-storefront": "storefront", "map-pin": "location_on", "credit-card": "credit_card", banknotes: "payments", cube: "deployed_code",
    beaker: "science", "light-bulb": "lightbulb", "chat-bubble-left": "chat", "chat-bubble-left-right": "forum", "lock-closed": "lock",
    "globe-alt": "public", film: "movie", "musical-note": "music_note", "puzzle-piece": "extension", "rectangle-stack": "stacks",
    "list-bullet": "list", "queue-list": "view_list", "squares-2x2": "grid_view", "table-cells": "table", identification: "badge",
    briefcase: "work", truck: "local_shipping", gift: "redeem", trophy: "emoji_events", fire: "local_fire_department", sparkles: "auto_awesome",
    "arrow-path": "refresh", eye: "visibility", "eye-slash": "visibility_off", "magnifying-glass": "search", funnel: "filter_list",
    "bars-3": "menu", "video-camera": "videocam", camera: "photo_camera", microphone: "mic", "paper-clip": "attach_file", printer: "print",
    "shield-check": "verified_user", wrench: "build", clipboard: "content_paste", "clipboard-document-list": "assignment", megaphone: "campaign",
    ticket: "confirmation_number", "receipt-percent": "receipt", calculator: "calculate", "currency-dollar": "attach_money", language: "translate",
    "rocket-launch": "rocket_launch", "device-phone-mobile": "smartphone", "computer-desktop": "computer", "server-stack": "dns",
    "circle-stack": "database", "command-line": "terminal", "code-bracket": "code", "home-modern": "home", "face-smile": "mood",
    "hand-thumb-up": "thumb_up", "presentation-chart-line": "monitoring", "document-duplicate": "file_copy", "folder-open": "folder_open",
  };
  function icon(name, cls) {
    return h("span", { class: "i" + (cls ? " " + cls : ""), "aria-hidden": "true" }, ICONS[name] || String(name || "circle").replace(/-/g, "_"));
  }
  const COLORS = {
    gray: "#6b7280", grey: "#6b7280", success: "#16a34a", warning: "#d97706", danger: "#dc2626", info: "#0284c7", indigo: "#4f46e5",
    blue: "#2563eb", green: "#16a34a", red: "#dc2626", amber: "#d97706", orange: "#ea580c", purple: "#9333ea", pink: "#db2777",
    teal: "#0d9488", cyan: "#0891b2", black: "#111827", white: "#9ca3af",
  };
  function colorOf(name) {
    if (!name) return null;
    if (name[0] === "#") return name;
    if (name === "primary") return "var(--p)";
    return (S.boot && S.boot.colors && S.boot.colors[name]) || COLORS[name] || null;
  }
  function badge(text, color) {
    return h("span", { class: "badge", style: { "--c": colorOf(color) } }, text);
  }

  let toastBox = null;
  function toast(msg, bad) {
    if (!msg) return;
    if (!toastBox || !toastBox.isConnected) {
      toastBox = h("div", { class: "toasts", role: "status", "aria-live": "polite" });
      document.body.appendChild(toastBox);
    }
    const el = h("div", { class: "toast" + (bad ? " bad" : "") }, icon(bad ? "error" : "check_circle"), h("span", null, msg));
    toastBox.appendChild(el);
    setTimeout(() => el.remove(), bad ? 6000 : 3500);
  }
  function showErr(e) {
    toast(e && e.message ? e.message : t("failed"), true);
  }

  // ---------------------------------------------------------------- the API

  function setToken(tok) {
    S.token = tok || "";
    if (S.token) localStorage.setItem(KEY, S.token);
    else localStorage.removeItem(KEY);
  }
  function api(method, path, body) {
    const headers = { Accept: "application/json" };
    if (S.token) headers.Authorization = "Bearer " + S.token;
    const opts = { method, headers };
    if (body instanceof FormData) opts.body = body;
    else if (body !== undefined) {
      headers["Content-Type"] = "application/json";
      opts.body = JSON.stringify(body);
    }
    return fetch(CFG.api + path, opts).then(
      (r) =>
        r.text().then((txt) => {
          let j = null;
          try {
            j = txt ? JSON.parse(txt) : null;
          } catch (e) {}
          if (r.ok) return j;
          if (r.status === 401 && path !== "/login") {
            setToken("");
            start();
          }
          const err = new Error((j && j.message) || t("failed"));
          err.status = r.status;
          err.errors = (j && j.errors) || {};
          throw err;
        }),
      () => {
        throw new Error(t("offline"));
      }
    );
  }

  // ---------------------------------------------------------------- start and sign in

  function start() {
    api("GET", "/boot")
      .then((b) => {
        apply(b);
        if (!b.me) {
          if (S.token) setToken("");
          return loginPage();
        }
        render();
      })
      .catch((e) => {
        S.shell = null;
        clear(app);
        put(app, h("div", { class: "login" }, h("div", { class: "card" }, h("p", { class: "sub" }, e.message), h("button", { class: "btn", onclick: start }, "↻"))));
      });
  }
  function apply(b) {
    S.boot = b;
    S.schema = b.schema;
    AR = b.locale === "ar";
    document.documentElement.dir = b.dir || "ltr";
    document.documentElement.lang = b.locale || "en";
    document.title = b.brand;
    document.documentElement.style.setProperty("--p", colorOf(b.color) || COLORS.indigo);
  }

  function loginPage() {
    S.shell = null;
    const phone = S.boot.login_phone;
    const err = h("div", { class: "err", role: "alert" });
    const login = h("input", { class: "in", id: "x-login", type: phone ? "tel" : "email", autocomplete: phone ? "tel" : "username", dir: "ltr", required: true });
    const pw = h("input", { class: "in", id: "x-pw", type: "password", autocomplete: "current-password", required: true });
    const btn = h("button", { class: "btn primary", type: "submit" }, t("signin"));
    const form = h(
      "form",
      {
        onsubmit: (e) => {
          e.preventDefault();
          btn.disabled = true;
          err.textContent = "";
          api("POST", "/login", { login: login.value, password: pw.value })
            .then((j) => {
              setToken(j.token);
              apply(j);
              render();
            })
            .catch((e) => {
              btn.disabled = false;
              err.textContent = (e.errors && e.errors.login && e.errors.login[0]) || e.message;
              pw.select();
            });
        },
      },
      h("div", { class: "field" }, h("label", { class: "lb", for: "x-login" }, phone ? t("phone") : t("email")), login),
      h("div", { class: "field" }, h("label", { class: "lb", for: "x-pw" }, t("password")), pw, err),
      btn
    );
    clear(app);
    put(
      app,
      h("div", { class: "login" }, h("div", { class: "card" }, h("span", { class: "logo" }, (S.boot.brand || "X").trim().charAt(0).toUpperCase()), h("h1", null, S.boot.brand), h("p", { class: "sub" }, t("signin_to", { x: S.boot.brand })), form))
    );
    login.focus();
  }

  function signOut() {
    api("POST", "/logout").catch(() => {});
    setToken("");
    S.shell = null;
    location.hash = "";
    start();
  }

  // ---------------------------------------------------------------- the frame

  function shell() {
    if (S.shell && S.shell.root.isConnected) return S.shell;
    const side = h("aside", { class: "side" + (S.narrow ? " narrow" : "") });
    const backdrop = h("div", { class: "backdrop", onclick: () => openSide(false) });
    const nav = h("nav", { class: "nav" });
    for (const g of S.schema.groups) {
      if (g.label) put(nav, h("div", { class: "group-title" }, g.label));
      for (const id of g.items) {
        const r = S.schema.resources[id];
        put(nav, h("a", { href: "#/r/" + enc(id), "data-id": id, title: r.plural, onclick: () => openSide(false) }, icon(r.icon || "circle"), h("span", { class: "label" }, r.plural)));
      }
    }
    put(side, h("div", { class: "brand" }, h("span", { class: "logo" }, (S.boot.brand || "X").trim().charAt(0).toUpperCase()), h("span", { class: "label" }, S.boot.brand)), nav);
    function openSide(on) {
      side.classList.toggle("open", on);
      backdrop.classList.toggle("open", on);
    }
    const me = S.boot.me || {};
    const userBtn = h("button", { class: "btn ghost user", type: "button" }, h("span", { class: "avatar" }, String(me.name || "?").trim().charAt(0).toUpperCase()), h("span", { class: "name" }, me.name), icon("expand_more"));
    userBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      popup(userBtn, [h("button", { type: "button", onclick: signOut }, icon("logout"), t("signout"))]);
    });
    const top = h(
      "header",
      { class: "top" },
      h("button", { class: "btn ghost icon menu-btn", type: "button", title: t("menu"), "aria-label": t("menu"), onclick: () => openSide(true) }, icon("menu")),
      S.boot.collapsible
        ? h(
            "button",
            {
              class: "btn ghost icon collapse-btn",
              type: "button",
              title: t("collapse"),
              "aria-label": t("collapse"),
              onclick: () => {
                S.narrow = !S.narrow;
                localStorage.setItem(KEY + ":narrow", S.narrow ? "1" : "0");
                side.classList.toggle("narrow", S.narrow);
              },
            },
            icon("dock_to_right")
          )
        : null,
      h("div", { class: "grow" }),
      userBtn
    );
    const content = h("main", { class: "content" });
    const root = h("div", { class: "layout" }, side, backdrop, h("div", { class: "main" }, top, content));
    clear(app);
    put(app, root);
    S.shell = { root, nav, content };
    return S.shell;
  }

  function popup(anchor, items) {
    document.querySelectorAll(".pop").forEach((p) => p.remove());
    const r = anchor.getBoundingClientRect();
    const box = h("div", { class: "pop", style: { top: r.bottom + window.scrollY + 6 + "px" } }, items);
    if (AR) box.style.left = Math.max(8, r.left + window.scrollX) + "px";
    else box.style.right = Math.max(8, document.documentElement.clientWidth - r.right - window.scrollX) + "px";
    document.body.appendChild(box);
    const close = (e) => {
      if (!box.contains(e.target)) {
        box.remove();
        document.removeEventListener("click", close, true);
      }
    };
    setTimeout(() => document.addEventListener("click", close, true), 0);
    return box;
  }

  function modal(title, body, opts) {
    opts = opts || {};
    const prev = document.activeElement;
    const close = () => {
      ov.remove();
      document.removeEventListener("keydown", onKey);
      if (prev && prev.focus) prev.focus();
      if (opts.onClose) opts.onClose();
    };
    const onKey = (e) => {
      if (e.key === "Escape") close();
    };
    const box = h(
      "div",
      { class: "modal" + (opts.wide ? " wide" : ""), role: "dialog", "aria-modal": "true", "aria-label": title },
      h("div", { class: "modal-head" }, h("span", null, title), h("button", { class: "btn ghost icon sm", type: "button", "aria-label": t("cancel"), onclick: close }, icon("close"))),
      h("div", { class: "modal-body" }, body),
      opts.foot ? h("div", { class: "modal-foot" }, opts.foot) : null
    );
    const ov = h("div", {
      class: "overlay",
      onmousedown: (e) => {
        if (e.target === ov) close();
      },
    }, box);
    document.body.appendChild(ov);
    document.addEventListener("keydown", onKey);
    return { close, box };
  }

  function confirmBox(title, text, okText, color) {
    return new Promise((resolve) => {
      let done = false;
      const ok = h("button", { class: "btn solid " + (color === "danger" || !color ? "danger" : "primary"), type: "button" }, okText || t("confirm"));
      if (color && color !== "danger" && colorOf(color)) {
        ok.className = "btn primary";
        ok.style.background = colorOf(color);
        ok.style.borderColor = colorOf(color);
      }
      const cancel = h("button", { class: "btn", type: "button" }, t("cancel"));
      const m = modal(title, [h("div", { class: "confirm-icon" }, icon("warning")), text ? h("p", { style: { margin: 0, color: "var(--muted)" } }, text) : null], {
        foot: [cancel, ok],
        onClose: () => {
          if (!done) resolve(false);
        },
      });
      ok.addEventListener("click", () => {
        done = true;
        m.close();
        resolve(true);
      });
      cancel.addEventListener("click", () => m.close());
      ok.focus();
    });
  }

  // ---------------------------------------------------------------- routing

  function route() {
    const raw = location.hash.replace(/^#\/?/, "");
    const [path, query] = raw.split("?");
    return { parts: path.split("/").filter(Boolean).map(decodeURIComponent), qs: new URLSearchParams(query || "") };
  }
  window.addEventListener("hashchange", () => {
    if (S.schema) render();
  });

  function render() {
    if (!S.schema) return start();
    const { parts, qs } = route();
    const sh = shell();
    let rid = parts[0] === "r" ? parts[1] : null;
    if (!rid || !S.schema.resources[rid]) {
      const first = S.schema.groups.find((g) => g.items.length);
      if (!first) {
        clear(sh.content);
        return;
      }
      location.replace("#/r/" + enc(first.items[0]));
      return;
    }
    const res = S.schema.resources[rid];
    for (const a of sh.nav.querySelectorAll("a")) a.classList.toggle("on", a.dataset.id === (res.parent ? topOf(res).id : rid));
    clear(sh.content);
    window.scrollTo(0, 0);
    if (res.parent) {
      location.replace("#/r/" + enc(topOf(res).id));
      return;
    }
    if (parts[2] === "new" && res.form) put(sh.content, editPage(res, null));
    else if (parts[2] && res.form) put(sh.content, editPage(res, parts[2]));
    else put(sh.content, listPage(res, qs));
  }
  function topOf(res) {
    while (res.parent) res = S.schema.resources[res.parent];
    return res;
  }

  // ---------------------------------------------------------------- lists

  function listPage(res, qs) {
    document.title = res.plural + " · " + S.boot.brand;
    const head = h(
      "div",
      { class: "page-head" },
      h("div", null, h("h1", null, res.plural)),
      h("div", { class: "head-acts" }, res.form ? h("a", { class: "btn primary", href: "#/r/" + enc(res.id) + "/new" }, icon("add"), t("new_", { x: res.singular })) : null)
    );
    const list = listView(res, {
      qs,
      onOpen: res.form ? (row) => (location.hash = "#/r/" + enc(res.id) + "/" + enc(row.id)) : null,
    });
    return [head, list.el];
  }

  /** A table of a resource's rows: search, filters, sorting, pages, selection, bulk actions, toggles and dragging. */
  function listView(res, o) {
    const st = { q: "", page: 1, per: 25, sort: "", dir: "", f: {}, sel: new Set(), rows: [], total: 0, loading: true };
    if (o.qs) {
      st.q = o.qs.get("q") || "";
      st.page = +o.qs.get("page") || 1;
      st.sort = o.qs.get("sort") || "";
      st.dir = o.qs.get("dir") || "";
      for (const f of res.filters) if (o.qs.get("f." + f.name)) st.f[f.name] = o.qs.get("f." + f.name);
    }
    const colKey = KEY + ":cols:" + res.id;
    let hidden = null;
    try {
      hidden = JSON.parse(localStorage.getItem(colKey) || "null");
    } catch (e) {}
    if (!hidden) {
      hidden = {};
      for (const c of res.columns) if (c.hidden) hidden[c.key] = true;
    }
    const canSelect = res.bulks.length > 0 || (res.delete && res.delete.bulk);
    const el = h("div", { class: "card list" });
    const searchIn = res.search ? h("input", { class: "in", type: "search", placeholder: t("search"), value: st.q, "aria-label": t("search") }) : null;
    let timer = 0;
    if (searchIn)
      searchIn.addEventListener("input", () => {
        clearTimeout(timer);
        timer = setTimeout(() => {
          st.q = searchIn.value.trim();
          st.page = 1;
          load();
        }, 300);
      });
    const filterEls = {};
    const filters = res.filters.map((f) => {
      const sel = h("select", { class: "in filter", "aria-label": f.label }, h("option", { value: "" }, f.label + ": " + t("all")));
      if (st.f[f.name]) put(sel, h("option", { value: st.f[f.name] }, "…"));
      sel.value = st.f[f.name] || "";
      sel.addEventListener("change", () => {
        st.f[f.name] = sel.value;
        st.page = 1;
        load();
      });
      filterEls[f.name] = sel;
      return sel;
    });
    function fillFilters(all) {
      for (const f of res.filters) {
        const sel = filterEls[f.name];
        if (!sel || !all[f.name]) continue;
        clear(sel);
        put(sel, h("option", { value: "" }, f.label + ": " + t("all")), all[f.name].map((op) => h("option", { value: String(op.v) }, op.l)));
        sel.value = st.f[f.name] || "";
      }
    }
    let meta = true;
    const optional = res.columns.filter((c) => c.optional || c.hidden);
    const colBtn = optional.length
      ? h("button", { class: "btn icon", type: "button", title: t("columns"), "aria-label": t("columns") }, icon("view_column"))
      : null;
    if (colBtn)
      colBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        popup(
          colBtn,
          optional.map((c) => {
            const cb = h("input", { type: "checkbox", checked: !hidden[c.key] });
            cb.addEventListener("change", () => {
              hidden[c.key] = !cb.checked;
              localStorage.setItem(colKey, JSON.stringify(hidden));
              draw();
            });
            return h("label", null, cb, c.label);
          })
        );
      });
    const toolbar = searchIn || filters.length || colBtn ? h("div", { class: "toolbar" }, searchIn ? h("div", { class: "search" }, icon("search"), searchIn) : null, filters, h("div", { class: "grow" }), colBtn) : null;
    const bulkbar = h("div", { class: "bulkbar", hidden: true });
    const body = h("div", null, h("div", { class: "loading" }, t("loading")));
    put(el, [toolbar, bulkbar, body]);

    function params() {
      const p = new URLSearchParams();
      if (st.q) p.set("q", st.q);
      if (st.page > 1) p.set("page", st.page);
      if (st.sort) {
        p.set("sort", st.sort);
        p.set("dir", st.dir || "asc");
      }
      for (const k in st.f) if (st.f[k]) p.set("f." + k, st.f[k]);
      return p;
    }
    function load() {
      const p = params();
      if (o.qs) {
        const keep = p.toString();
        const want = "#/r/" + enc(res.id) + (keep ? "?" + keep : "");
        if (location.hash !== want) history.replaceState(null, "", want);
      }
      if (o.parent != null) p.set("_parent", o.parent);
      p.set("per", st.per);
      if (meta && res.filters.length) p.set("meta", "1");
      return api("GET", "/r/" + enc(res.id) + "?" + p.toString())
        .then((j) => {
          if (j.filters) {
            meta = false;
            fillFilters(j.filters);
          }
          st.rows = j.rows;
          st.total = j.total;
          st.page = j.page;
          st.per = j.per;
          st.loading = false;
          const ids = new Set(st.rows.map((r) => String(r.id)));
          for (const s of [...st.sel]) if (!ids.has(s)) st.sel.delete(s);
          draw();
        })
        .catch(showErr);
    }
    const dragOn = () => res.reorder && !st.q && !st.sort && Object.values(st.f).every((v) => !v);

    function draw() {
      const cols = res.columns.filter((c) => !hidden[c.key]);
      drawBulk();
      clear(body);
      if (!st.rows.length) {
        const filtered = st.q || Object.values(st.f).some((v) => v);
        put(body, h("div", { class: "empty" }, icon(filtered ? "search_off" : res.icon || "inbox"), filtered ? t("none_found") : t("none", { x: res.plural })));
        return;
      }
      const thead = h("tr");
      if (dragOn()) put(thead, h("th", { class: "drag", title: t("reorder") }));
      if (canSelect) {
        const all = h("input", { type: "checkbox", "aria-label": t("all"), checked: st.rows.length > 0 && st.rows.every((r) => st.sel.has(String(r.id))) });
        all.addEventListener("change", () => {
          for (const r of st.rows) all.checked ? st.sel.add(String(r.id)) : st.sel.delete(String(r.id));
          draw();
        });
        put(thead, h("th", { class: "chk" }, all));
      }
      for (const c of cols) {
        const sorted = st.sort === c.key;
        const th = h("th", { class: c.sortable ? "sortable" : null, "aria-sort": sorted ? (st.dir === "desc" ? "descending" : "ascending") : null }, c.label, c.sortable ? icon(sorted ? (st.dir === "desc" ? "arrow_downward" : "arrow_upward") : "unfold_more") : null);
        if (c.sortable)
          th.addEventListener("click", () => {
            if (st.sort !== c.key) {
              st.sort = c.key;
              st.dir = "asc";
            } else if (st.dir === "asc") st.dir = "desc";
            else {
              st.sort = "";
              st.dir = "";
            }
            st.page = 1;
            load();
          });
        put(thead, th);
      }
      put(thead, h("th", { class: "acts" }));
      const tbody = h("tbody");
      let dragged = null;
      for (const row of st.rows) {
        const tr = h("tr", { class: o.onOpen ? "click" : null });
        if (dragOn()) {
          tr.draggable = true;
          put(tr, h("td", { class: "drag" }, icon("drag_indicator")));
          tr.addEventListener("dragstart", (e) => {
            dragged = tr;
            tr.classList.add("dragging");
            e.dataTransfer.effectAllowed = "move";
            e.dataTransfer.setData("text/plain", String(row.id));
          });
          tr.addEventListener("dragend", () => {
            tr.classList.remove("dragging");
            tbody.querySelectorAll(".over").forEach((x) => x.classList.remove("over"));
          });
          tr.addEventListener("dragover", (e) => {
            if (!dragged || dragged === tr) return;
            e.preventDefault();
            tbody.querySelectorAll(".over").forEach((x) => x.classList.remove("over"));
            tr.classList.add("over");
          });
          tr.addEventListener("drop", (e) => {
            e.preventDefault();
            if (!dragged || dragged === tr) return;
            tbody.insertBefore(dragged, tr);
            const ids = [...tbody.children].map((x) => x.dataset.id);
            api("POST", "/r/" + enc(res.id) + "/reorder" + parentQ(), { ids }).then(load).catch(showErr);
          });
        }
        tr.dataset.id = String(row.id);
        if (canSelect) {
          const cb = h("input", { type: "checkbox", "aria-label": row.title, checked: st.sel.has(String(row.id)) });
          cb.addEventListener("click", (e) => e.stopPropagation());
          cb.addEventListener("change", () => {
            cb.checked ? st.sel.add(String(row.id)) : st.sel.delete(String(row.id));
            draw();
          });
          put(tr, h("td", { class: "chk", onclick: (e) => e.stopPropagation() }, cb));
        }
        for (const c of cols) put(tr, cell(c, row.cells[c.key], row));
        const acts = h("td", { class: "acts" });
        if (o.onOpen) put(acts, h("button", { class: "btn ghost sm icon", type: "button", title: t("edit"), "aria-label": t("edit"), onclick: (e) => (e.stopPropagation(), o.onOpen(row)) }, icon("edit")));
        if (row.delete)
          put(
            acts,
            h("button", { class: "btn ghost sm icon danger", type: "button", title: t("del"), "aria-label": t("del"), onclick: (e) => (e.stopPropagation(), del([row.id], row.title)) }, icon("delete"))
          );
        put(tr, acts);
        if (o.onOpen) tr.addEventListener("click", () => o.onOpen(row));
        put(tbody, tr);
      }
      put(body, h("div", { class: "tbl-wrap" }, h("table", { class: "tbl" }, h("thead", null, thead), tbody)));
      if (!dragOn() || st.total > st.rows.length) {
        const a = (st.page - 1) * st.per + 1;
        const b = Math.min(st.total, st.page * st.per);
        const prev = h("button", { class: "btn sm", type: "button", disabled: st.page <= 1 }, icon(AR ? "chevron_right" : "chevron_left"), t("prev"));
        const next = h("button", { class: "btn sm", type: "button", disabled: b >= st.total }, t("next"), icon(AR ? "chevron_left" : "chevron_right"));
        prev.addEventListener("click", () => {
          st.page--;
          load();
        });
        next.addEventListener("click", () => {
          st.page++;
          load();
        });
        put(body, h("div", { class: "pager" }, h("span", null, t("of", { a, b, n: st.total })), h("div", { class: "btns" }, prev, next)));
      }
    }
    function drawBulk() {
      clear(bulkbar);
      bulkbar.hidden = !st.sel.size;
      if (!st.sel.size) return;
      const ids = [...st.sel];
      put(bulkbar, h("span", null, t("selected", { n: ids.length })));
      for (const b of res.bulks) {
        const btn = h("button", { class: "btn sm" + (b.color ? " tone" : ""), type: "button", style: { "--c": colorOf(b.color) } }, b.icon ? icon(b.icon) : null, b.label);
        btn.addEventListener("click", async () => {
          if (b.confirm && !(await confirmBox(b.label, b.confirm, b.label, b.color || "primary"))) return;
          btn.disabled = true;
          api("POST", "/r/" + enc(res.id) + "/bulk/" + enc(b.name) + parentQ(), { ids })
            .then((j) => {
              (j.toasts || []).forEach((m) => toast(m));
              if (!(j.toasts || []).length) toast(t("saved"));
              st.sel.clear();
              load();
            })
            .catch((e) => {
              btn.disabled = false;
              showErr(e);
            });
        });
        put(bulkbar, btn);
      }
      if (res.delete && res.delete.bulk) put(bulkbar, h("button", { class: "btn sm danger", type: "button", onclick: () => del(ids, null) }, icon("delete"), t("del_sel")));
      put(bulkbar, h("div", { class: "grow" }), h("button", { class: "btn sm ghost", type: "button", onclick: () => (st.sel.clear(), draw()) }, t("clear")));
    }
    async function del(ids, title) {
      const q = ids.length === 1 ? t("del_one", { x: title || res.singular }) : t("del_many", { n: ids.length });
      if (!(await confirmBox(q, res.delete && res.delete.warn, t("del"), "danger"))) return;
      api("POST", "/r/" + enc(res.id) + "/delete" + parentQ(), { ids })
        .then((j) => {
          if (j.deleted) toast(t("deleted"));
          if (j.skipped) toast(t("skipped", { n: j.skipped }), true);
          for (const id of ids) st.sel.delete(String(id));
          load();
        })
        .catch(showErr);
    }
    function parentQ() {
      return o.parent != null ? "?_parent=" + enc(o.parent) : "";
    }
    function cell(c, v, row) {
      const td = h("td", { class: c.wrap ? "wrap" : null });
      if (!v) return td;
      if (v.img) return put(td, h("img", { class: "cell-img" + (c.circular ? " round" : ""), src: v.img, alt: "", loading: "lazy" })), td;
      if (v.file) return put(td, h("a", { href: v.file, target: "_blank", rel: "noopener", onclick: (e) => e.stopPropagation() }, icon("attach_file"), " ", v.text || t("open"))), td;
      if ("bool" in v) {
        if (c.toggle) {
          const sw = h("button", { type: "button", class: "switch" + (v.bool ? " on" : ""), role: "switch", "aria-checked": v.bool ? "true" : "false", "aria-label": c.label, disabled: !!v.disabled });
          sw.addEventListener("click", (e) => {
            e.stopPropagation();
            const on = !sw.classList.contains("on");
            sw.classList.toggle("on", on);
            sw.disabled = true;
            api("POST", "/r/" + enc(res.id) + "/" + enc(row.id) + "/toggle/" + enc(c.key) + parentQ(), { value: on })
              .then((j) => {
                (j.toasts || []).forEach((m) => toast(m));
                const i = st.rows.findIndex((r) => String(r.id) === String(row.id));
                if (i >= 0) st.rows[i] = j.row;
                draw();
              })
              .catch((e) => {
                showErr(e);
                load();
              });
          });
          put(td, sw);
        } else if (c.icon) put(td, icon(v.bool ? "check_circle" : "cancel", v.bool ? "ok" : "off"));
        else put(td, v.bool ? t("yes") : t("no"));
        return td;
      }
      const has = (v.text != null && v.text !== "") || (v.list && v.list.length);
      if (!has) {
        if (v.empty) put(td, h("span", { class: "muted" }, v.empty));
        return td;
      }
      if (v.list) {
        const lim = c.limit || v.list.length;
        if (c.badge) v.list.slice(0, lim).forEach((x, i) => put(td, badge(x, (v.colors && v.colors[i]) || v.color)));
        else put(td, v.list.slice(0, lim).join(AR ? "، " : ", "));
        if (v.list.length > lim) put(td, h("span", { class: "muted" }, " +" + (v.list.length - lim)));
        return td;
      }
      if (c.badge) put(td, badge(v.text, v.color));
      else {
        const sp = h("span", { class: c.bold ? "bold" : null, title: v.title || (c.wrap ? null : v.text) }, v.text);
        if (v.color && colorOf(v.color)) sp.style.color = colorOf(v.color);
        put(td, sp);
      }
      return td;
    }
    load();
    return { el, reload: load };
  }

  // ---------------------------------------------------------------- forms

  function editPage(res, id) {
    const wrap = h("div");
    const title = h("h1", null, id == null ? t("new_", { x: res.singular }) : "…");
    const acts = h("div", { class: "head-acts" });
    put(wrap, h("div", { class: "page-head" }, h("div", null, h("div", { class: "crumbs" }, h("a", { href: "#/r/" + enc(res.id) }, res.plural), icon(AR ? "chevron_left" : "chevron_right"), h("span", null, id == null ? t("create") : t("edit"))), title), acts));
    document.title = (id == null ? t("new_", { x: res.singular }) : res.singular) + " · " + S.boot.brand;
    const form = formView(res, {
      id,
      onLoad: (j) => {
        if (id != null) {
          title.textContent = j.title || res.singular;
          document.title = (j.title || res.singular) + " · " + S.boot.brand;
          if (j.delete)
            put(
              acts,
              h(
                "button",
                {
                  class: "btn danger",
                  type: "button",
                  onclick: async () => {
                    if (!(await confirmBox(t("del_one", { x: j.title || res.singular }), res.delete && res.delete.warn, t("del"), "danger"))) return;
                    api("DELETE", "/r/" + enc(res.id) + "/" + enc(id))
                      .then((r) => {
                        if (r.deleted) {
                          toast(t("deleted"));
                          location.hash = "#/r/" + enc(res.id);
                        } else toast(t("skipped", { n: 1 }), true);
                      })
                      .catch(showErr);
                  },
                },
                icon("delete"),
                t("del")
              )
            );
        }
      },
      onDone: (j, more) => {
        if (more) {
          clear(S.shell.content);
          put(S.shell.content, editPage(res, null));
        } else if (id == null && res.relations.length) location.hash = "#/r/" + enc(res.id) + "/" + enc(j.id);
        else if (id == null) location.hash = "#/r/" + enc(res.id);
        else title.textContent = j.title || title.textContent;
      },
      onCancel: () => (location.hash = "#/r/" + enc(res.id)),
    });
    put(wrap, form.el);
    if (id != null)
      for (const rid of res.relations) {
        const rel = S.schema.resources[rid];
        const lv = listView(rel, { parent: id, onOpen: rel.form ? (row) => childForm(rel, id, row.id, () => lv.reload()) : null });
        put(
          wrap,
          h(
            "section",
            { class: "card rel" },
            h("div", { class: "rel-head" }, h("h2", null, rel.plural), rel.form ? h("button", { class: "btn sm primary", type: "button", onclick: () => childForm(rel, id, null, () => lv.reload()) }, icon("add"), t("new_", { x: rel.singular })) : null),
            lv.el
          )
        );
      }
    return wrap;
  }

  function childForm(rel, parent, id, after) {
    let m = null;
    const f = formView(rel, {
      id,
      parent,
      compact: true,
      onDone: (j, more) => {
        after();
        m.close();
        if (more) childForm(rel, parent, null, after);
      },
      onCancel: () => m.close(),
    });
    m = modal(id == null ? t("new_", { x: rel.singular }) : rel.singular, f.el, { wide: true });
  }

  /** A resource's form: its sections and fields, updated as live fields change, saved with files. */
  function formView(res, o) {
    const el = h("div", null, h("div", { class: "loading" }, t("loading")));
    const F = { values: {}, labels: {}, state: { fields: {}, sections: [] }, files: {}, cleared: {}, fields: {}, sections: [], errors: {} };
    const pq = o.parent != null ? "?_parent=" + enc(o.parent) : "";
    const live = new Set((res.form && res.form.live) || []);
    api("GET", "/r/" + enc(res.id) + "/" + (o.id != null ? enc(o.id) : "new") + pq)
      .then((j) => {
        F.values = j.values || {};
        F.labels = j.labels || {};
        F.state = j.state || F.state;
        build();
        if (o.onLoad) o.onLoad(j);
      })
      .catch((e) => {
        clear(el);
        put(el, h("div", { class: "empty" }, icon("error"), e.message));
      });

    function build() {
      clear(el);
      const form = h("form", { novalidate: true, onsubmit: (e) => (e.preventDefault(), save(false)) });
      res.form.sections.forEach((s, i) => {
        const grid = h("div", { class: "form-grid", style: { "--cols": s.cols } });
        for (const f of s.fields) {
          const w = field(f);
          F.fields[f.name] = w;
          put(grid, w.el);
        }
        const sec = h("section", { class: "card section" }, s.title ? h("h2", null, s.title) : null, grid);
        F.sections.push(sec);
        put(form, sec);
      });
      const saveBtn = h("button", { class: "btn primary", type: "submit" }, o.id == null ? t("create") : t("save"));
      const more = o.id == null ? h("button", { class: "btn", type: "button", onclick: () => save(true) }, t("create_more")) : null;
      F.buttons = [saveBtn, more].filter(Boolean);
      put(form, h("div", { class: "form-actions" }, saveBtn, more, h("button", { class: "btn ghost", type: "button", onclick: () => o.onCancel && o.onCancel() }, t("cancel"))));
      put(el, form);
      applyState();
      const first = form.querySelector("input:not([type=hidden]):not([disabled]), select:not([disabled]), textarea:not([disabled])");
      if (first && !o.compact) first.focus();
    }

    function changed(name) {
      const f = res.form.sections.flatMap((s) => s.fields).find((x) => x.name === name);
      if (f && f.reset)
        for (const r of f.reset) {
          const w = F.fields[r];
          if (!w) continue;
          F.values[r] = Array.isArray(F.values[r]) ? [] : null;
          delete F.labels[r];
          w.set(F.values[r]);
        }
      if (F.errors[name]) {
        delete F.errors[name];
        F.fields[name] && F.fields[name].error(null);
      }
      if (live.has(name)) refresh();
    }
    let rt = 0;
    let seq = 0;
    function refresh() {
      clearTimeout(rt);
      rt = setTimeout(() => {
        const n = ++seq;
        const body = Object.assign({}, plainValues());
        if (o.id != null) body._id = o.id;
        api("POST", "/r/" + enc(res.id) + "/state" + pq, body)
          .then((st) => {
            if (n !== seq) return;
            F.state = st;
            applyState();
          })
          .catch(showErr);
      }, 200);
    }
    function applyState() {
      const st = F.state || {};
      (st.sections || []).forEach((on, i) => F.sections[i] && (F.sections[i].hidden = !on));
      for (const name in F.fields) {
        const s = (st.fields || {})[name] || {};
        F.fields[name].state(s);
      }
    }
    function plainValues() {
      const out = {};
      for (const k in F.values) {
        const v = F.values[k];
        if (v && typeof v === "object" && !Array.isArray(v)) continue; // a stored file
        out[k] = v;
      }
      return out;
    }

    function save(more) {
      const files = Object.keys(F.files);
      let body;
      const vals = plainValues();
      for (const k in F.cleared) vals[k] = null;
      if (files.length) {
        body = new FormData();
        for (const k in vals) {
          const v = vals[k];
          if (Array.isArray(v)) v.forEach((x) => body.append(k + "[]", String(x)));
          else body.append(k, v == null ? "" : String(v));
        }
        for (const k of files) body.append(k, F.files[k], F.files[k].name);
      } else body = vals;
      F.buttons.forEach((b) => (b.disabled = true));
      const path = "/r/" + enc(res.id) + (o.id != null ? "/" + enc(o.id) : "") + pq;
      api("POST", path, body)
        .then((j) => {
          F.buttons.forEach((b) => (b.disabled = false));
          (j.toasts || []).forEach((m) => toast(m));
          toast(o.id == null ? t("created") : t("saved"));
          F.files = {};
          F.cleared = {};
          if (o.onDone) o.onDone(j, more);
        })
        .catch((e) => {
          F.buttons.forEach((b) => (b.disabled = false));
          F.errors = {};
          let shown = false;
          for (const k in e.errors || {}) {
            const name = k.split(".")[0];
            F.errors[name] = e.errors[k][0];
            if (F.fields[name] && !F.fields[name].el.hidden) {
              F.fields[name].error(e.errors[k][0]);
              shown = true;
            } else toast(e.errors[k][0], true);
          }
          if (shown) {
            toast(t("fix"), true);
            const bad = el.querySelector(".field.bad input, .field.bad select, .field.bad textarea");
            if (bad) bad.focus();
          } else if (!Object.keys(e.errors || {}).length) showErr(e);
        });
    }

    /** One field: its label, control, help and error, and how state and values reach it. */
    function field(f) {
      const id = "f-" + res.id.replace(/\W/g, "_") + "-" + f.name;
      const req = h("span", { class: "req", hidden: !f.required, "aria-hidden": "true" }, "*");
      const help = h("div", { class: "help", hidden: !f.help }, f.help || "");
      const err = h("div", { class: "err", hidden: true, role: "alert" });
      const set = (v) => {
        F.values[f.name] = v;
        changed(f.name);
      };
      let ctl;
      let setter = () => {};
      let setOptions = null;
      let disable = (on) => ctl.querySelectorAll("input,select,textarea,button").forEach((x) => (x.disabled = on));
      const v0 = F.values[f.name];
      switch (f.type) {
        case "bool": {
          const sw = h("button", { type: "button", id, class: "switch" + (v0 ? " on" : ""), role: "switch", "aria-checked": v0 ? "true" : "false" });
          sw.addEventListener("click", () => {
            const on = !sw.classList.contains("on");
            sw.classList.toggle("on", on);
            sw.setAttribute("aria-checked", on ? "true" : "false");
            set(on);
          });
          ctl = h("label", { class: "switch-row" }, sw, h("span", null, f.label));
          setter = (v) => {
            sw.classList.toggle("on", !!v);
            sw.setAttribute("aria-checked", v ? "true" : "false");
          };
          disable = (on) => (sw.disabled = on);
          break;
        }
        case "textarea":
        case "json": {
          const ta = h("textarea", { class: "in" + (f.type === "json" ? " mono" : ""), id, rows: f.rows || (f.type === "json" ? 6 : 3), placeholder: f.placeholder, dir: f.type === "json" ? "ltr" : null });
          ta.value = v0 == null ? "" : String(v0);
          ta.addEventListener("input", () => set(ta.value));
          ctl = ta;
          setter = (v) => (ta.value = v == null ? "" : String(v));
          disable = (on) => (ta.disabled = on);
          break;
        }
        case "select":
        case "belongs":
        case "parent": {
          if (f.type === "parent") {
            ctl = h("input", { class: "in", id, disabled: true, value: F.labels[f.name] || "" });
            disable = () => {};
            break;
          }
          if (f.type === "belongs" && !f.preload) {
            const c = combo(f, id, v0, F.labels[f.name], (v, l) => {
              F.labels[f.name] = l;
              set(v);
            });
            ctl = c.el;
            setter = c.set;
            disable = c.disable;
            break;
          }
          const sel = h("select", { class: "in", id });
          const fill = (opts) => {
            const cur = F.values[f.name];
            clear(sel);
            put(sel, h("option", { value: "" }, f.placeholder || "—"));
            let found = false;
            for (const op of opts || []) {
              const val = String(op.v);
              if (cur != null && String(cur) === val) found = true;
              put(sel, h("option", { value: val }, op.l));
            }
            if (cur != null && cur !== "" && !found && F.labels[f.name]) put(sel, h("option", { value: String(cur) }, F.labels[f.name]));
            sel.value = cur == null ? "" : String(cur);
          };
          fill(f.options);
          sel.addEventListener("change", () => {
            F.labels[f.name] = sel.selectedOptions[0] ? sel.selectedOptions[0].textContent : null;
            set(sel.value === "" ? null : sel.value);
          });
          ctl = sel;
          setter = () => fill(F.lastOptions && F.lastOptions[f.name] ? F.lastOptions[f.name] : f.options);
          setOptions = (opts) => {
            (F.lastOptions = F.lastOptions || {})[f.name] = opts;
            fill(opts);
          };
          disable = (on) => (sel.disabled = on);
          break;
        }
        case "links": {
          const m = multi(f, id, Array.isArray(v0) ? v0 : [], F.labels[f.name] || [], (vals, labels) => {
            F.labels[f.name] = labels;
            set(vals);
          });
          ctl = m.el;
          setter = m.set;
          setOptions = m.options;
          disable = m.disable;
          break;
        }
        case "image":
        case "file": {
          const fb = fileBox(f, id, v0, (file, cleared) => {
            if (file) {
              F.files[f.name] = file;
              delete F.cleared[f.name];
            } else {
              delete F.files[f.name];
              if (cleared) F.cleared[f.name] = true;
            }
            changed(f.name);
          });
          ctl = fb.el;
          disable = fb.disable;
          break;
        }
        case "password": {
          const inp = h("input", { class: "in", id, type: "password", autocomplete: "new-password", placeholder: f.placeholder });
          inp.addEventListener("input", () => set(inp.value));
          if (f.reveal) {
            const eye = h("button", { class: "btn ghost sm icon", type: "button", title: t("show_pw"), "aria-label": t("show_pw") }, icon("visibility"));
            eye.addEventListener("click", () => {
              const show = inp.type === "password";
              inp.type = show ? "text" : "password";
              eye.firstChild.textContent = show ? "visibility_off" : "visibility";
            });
            ctl = h("div", { class: "reveal" }, inp, eye);
          } else ctl = inp;
          setter = (v) => (inp.value = v || "");
          break;
        }
        case "color": {
          const pick = h("input", { class: "in color", type: "color", value: /^#[0-9a-f]{6}$/i.test(v0 || "") ? v0 : "#000000", "aria-label": f.label });
          const txt = h("input", { class: "in", id, value: v0 || "", placeholder: "#6C3BFF", dir: "ltr" });
          pick.addEventListener("input", () => {
            txt.value = pick.value;
            set(pick.value);
          });
          txt.addEventListener("input", () => {
            if (/^#[0-9a-f]{6}$/i.test(txt.value)) pick.value = txt.value;
            set(txt.value);
          });
          ctl = h("div", { class: "pair" }, pick, txt);
          setter = (v) => {
            txt.value = v || "";
            if (/^#[0-9a-f]{6}$/i.test(v || "")) pick.value = v;
          };
          break;
        }
        default: {
          const types = { int: "number", num: "number", email: "email", url: "url", phone: "tel", date: "date", datetime: "datetime-local" };
          const inp = h("input", {
            class: "in",
            id,
            type: types[f.type] || "text",
            placeholder: f.placeholder,
            step: f.type === "int" ? "1" : f.type === "num" ? "any" : null,
            min: (f.type === "int" || f.type === "num") && f.min != null ? f.min : null,
            max: (f.type === "int" || f.type === "num") && f.max != null ? f.max : null,
            maxlength: f.type === "text" && f.max != null ? f.max : null,
            dir: ["email", "url", "phone", "int", "num"].includes(f.type) ? "ltr" : null,
            inputmode: f.type === "phone" ? "tel" : null,
          });
          inp.value = v0 == null ? "" : String(v0);
          inp.addEventListener("input", () => set(inp.value === "" ? null : inp.value));
          ctl = inp;
          setter = (v) => (inp.value = v == null ? "" : String(v));
          disable = (on) => (inp.disabled = on);
        }
      }
      const label = f.type === "bool" ? null : h("label", { class: "lb", for: id }, f.label, req);
      const el = h("div", { class: "field" + (f.full ? " full" : "") }, label, ctl, f.type === "bool" ? req : null, help, err);
      return {
        el,
        set: setter,
        error: (msg) => {
          el.classList.toggle("bad", !!msg);
          err.hidden = !msg;
          err.textContent = msg || "";
        },
        state: (s) => {
          el.hidden = !!s.hidden;
          disable(!!s.disabled);
          if ("required" in s) req.hidden = !s.required;
          if ("help" in s) {
            help.textContent = s.help || "";
            help.hidden = !s.help;
          }
          if (s.options && setOptions) setOptions(s.options);
        },
      };
    }

    /** A belongs-to picker that searches the server as you type. */
    function combo(f, id, value, label, onPick) {
      const inp = h("input", { class: "in", id, value: label || "", placeholder: f.placeholder || t("type_search"), autocomplete: "off", role: "combobox", "aria-expanded": "false" });
      const list = h("div", { class: "list", hidden: true, role: "listbox" });
      let cur = value;
      let curLabel = label || "";
      let timer = 0;
      let act = -1;
      let opts = [];
      const show = (items) => {
        opts = items;
        act = -1;
        clear(list);
        if (!f.required) put(list, h("div", { class: "opt muted", onmousedown: (e) => (e.preventDefault(), pick(null, "")) }, "—"));
        if (!items.length) put(list, h("div", { class: "none" }, t("no_match")));
        items.forEach((op) => put(list, h("div", { class: "opt", role: "option", onmousedown: (e) => (e.preventDefault(), pick(op.v, op.l)) }, op.l)));
        list.hidden = false;
        inp.setAttribute("aria-expanded", "true");
      };
      const search = () => {
        api("GET", "/r/" + enc(res.id) + "/options/" + enc(f.name) + "?q=" + enc(inp.value === curLabel ? "" : inp.value.trim()))
          .then((j) => document.activeElement === inp && show(j.options))
          .catch(showErr);
      };
      const pick = (v, l) => {
        cur = v;
        curLabel = l || "";
        inp.value = curLabel;
        list.hidden = true;
        inp.setAttribute("aria-expanded", "false");
        onPick(v, l);
      };
      inp.addEventListener("focus", search);
      inp.addEventListener("input", () => {
        clearTimeout(timer);
        timer = setTimeout(search, 250);
      });
      inp.addEventListener("blur", () => {
        setTimeout(() => {
          list.hidden = true;
          inp.value = curLabel;
        }, 120);
      });
      inp.addEventListener("keydown", (e) => {
        const items = list.querySelectorAll(".opt:not(.muted)");
        if (e.key === "ArrowDown" || e.key === "ArrowUp") {
          e.preventDefault();
          act = Math.max(0, Math.min(items.length - 1, act + (e.key === "ArrowDown" ? 1 : -1)));
          items.forEach((x, i) => x.classList.toggle("act", i === act));
        } else if (e.key === "Enter" && act >= 0 && opts[act]) {
          e.preventDefault();
          pick(opts[act].v, opts[act].l);
        } else if (e.key === "Escape") list.hidden = true;
      });
      return {
        el: h("div", { class: "combo" }, inp, list),
        set: (v) => {
          cur = v;
          curLabel = v == null ? "" : curLabel;
          inp.value = curLabel;
        },
        disable: (on) => (inp.disabled = on),
      };
    }

    /** A many-to-many picker: chips for what is chosen, and a list (or a search) to add more. */
    function multi(f, id, values, labels, onChange) {
      let vals = values.map(String);
      let labs = {};
      values.forEach((v, i) => (labs[String(v)] = labels[i] != null ? labels[i] : String(v)));
      let all = f.options || null;
      const chips = h("div", { class: "chips" });
      const inp = h("input", { class: "in", id, placeholder: f.placeholder || t("type_search"), autocomplete: "off" });
      const list = h("div", { class: "list", hidden: true, role: "listbox" });
      let timer = 0;
      const emit = () => onChange(vals.slice(), vals.map((v) => labs[v]));
      const drawChips = () => {
        clear(chips);
        for (const v of vals)
          put(
            chips,
            h(
              "span",
              { class: "chip" },
              labs[v] || v,
              h("button", { type: "button", "aria-label": t("remove"), onclick: () => ((vals = vals.filter((x) => x !== v)), drawChips(), emit()) }, icon("close"))
            )
          );
      };
      const show = (items) => {
        clear(list);
        const left = items.filter((op) => !vals.includes(String(op.v)));
        if (!left.length) put(list, h("div", { class: "none" }, t("no_match")));
        left.forEach((op) =>
          put(
            list,
            h(
              "div",
              {
                class: "opt",
                onmousedown: (e) => {
                  e.preventDefault();
                  vals.push(String(op.v));
                  labs[String(op.v)] = op.l;
                  drawChips();
                  emit();
                  inp.value = "";
                  find();
                },
              },
              op.l
            )
          )
        );
        list.hidden = false;
      };
      const find = () => {
        const q = inp.value.trim().toLowerCase();
        if (all) show(all.filter((op) => !q || String(op.l).toLowerCase().includes(q)));
        else
          api("GET", "/r/" + enc(res.id) + "/options/" + enc(f.name) + "?q=" + enc(inp.value.trim()))
            .then((j) => document.activeElement === inp && show(j.options))
            .catch(showErr);
      };
      inp.addEventListener("focus", find);
      inp.addEventListener("input", () => {
        clearTimeout(timer);
        timer = setTimeout(find, all ? 0 : 250);
      });
      inp.addEventListener("blur", () => setTimeout(() => (list.hidden = true), 120));
      drawChips();
      return {
        el: h("div", { class: "combo" }, chips, inp, list),
        set: (v) => {
          vals = (v || []).map(String);
          drawChips();
        },
        options: (opts) => {
          all = opts;
          for (const op of opts) labs[String(op.v)] = op.l;
          const keep = new Set(opts.map((op) => String(op.v)));
          const before = vals.length;
          vals = vals.filter((v) => keep.has(v));
          drawChips();
          if (vals.length !== before) emit();
        },
        disable: (on) => {
          inp.disabled = on;
          chips.querySelectorAll("button").forEach((b) => (b.disabled = on));
        },
      };
    }

    /** An upload: the current file or picture, a button to choose another, and one to remove it. */
    function fileBox(f, id, value, onChange) {
      const input = h("input", { type: "file", id, accept: f.accept || (f.type === "image" ? "image/*" : null) });
      const preview = h("div");
      const name = h("span", { class: "name muted" });
      const choose = h("button", { class: "btn sm", type: "button", onclick: () => input.click() }, icon("upload"), value ? t("change") : t("choose"));
      const remove = h("button", { class: "btn sm ghost danger", type: "button", hidden: !value || f.required }, t("remove"));
      let url = null;
      const draw = (src, label, isImage) => {
        clear(preview);
        if (src && isImage) put(preview, h("img", { src, alt: "" }));
        else if (src) put(preview, icon("description"));
        name.textContent = label || "";
        name.classList.toggle("muted", !label);
        if (!label) name.textContent = f.placeholder || (f.max_text ? t("upto", { x: "\u2066" + f.max_text + "\u2069" }) : "");
      };
      if (value && typeof value === "object") draw(value.url, value.name, value.image);
      else draw(null, null, false);
      input.addEventListener("change", () => {
        const file = input.files && input.files[0];
        if (!file) return;
        if (f.max_size && file.size > f.max_size) {
          toast(t("too_big", { x: f.max_text }), true);
          input.value = "";
          return;
        }
        if (f.accept) {
          const ext = "." + (file.name.split(".").pop() || "").toLowerCase();
          const ok = f.accept.split(",").some((a) => a === ext || (a === ".jpg" && ext === ".jpeg"));
          if (!ok) {
            toast(t("bad_type"), true);
            input.value = "";
            return;
          }
        }
        if (url) URL.revokeObjectURL(url);
        url = URL.createObjectURL(file);
        draw(url, file.name, /^image\//.test(file.type));
        remove.hidden = !!f.required;
        choose.lastChild.textContent = t("change");
        onChange(file, false);
      });
      remove.addEventListener("click", () => {
        input.value = "";
        draw(null, null, false);
        remove.hidden = true;
        choose.lastChild.textContent = t("choose");
        onChange(null, true);
      });
      return {
        el: h("div", { class: "file-box" }, preview, name, input, choose, remove),
        disable: (on) => {
          choose.disabled = on;
          remove.disabled = on;
        },
      };
    }

    return { el };
  }

  start();
})();
