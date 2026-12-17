# X language guide (v0.1)

X is written by AI, for AI. One program describes a whole app: data, API, admin panel, screens and jobs. The `x` compiler turns it into small native outputs per target. People review it with `x show`.

How to write X:
- Say less. Use the built-in blocks (`model`, `api`, `auth`, `admin`, `screen`) and leave out everything marked automatic.
- Follow the forms in this guide exactly; there is one way to write each thing.
- Run `x check` after every edit and fix what it reports first.

## files
- Source is `src/*.x`, read as one program; file order doesn't matter. Indent with 2 spaces. `# ` (hash and space) starts a comment.
- `PascalCase` for models, enums, types, screens and components; `snake_case` for everything else.
- Top-level blocks: `app auth config const enum type model extern fn api job every admin screen sheet component messages test native`.
- A line that starts with `.` continues the line above. Inside `( ) [ ] { }` lines continue freely, and a line break works like a comma.
- `if c: stmt`, `else: stmt`, `for x in xs: stmt` and match arms `value: stmt` put a one-statement block on the same line.
- Call parentheses touch the name: `f(x)`. `f (x)` is two values.

## app
```
app shop
  targets api web android ios windows macos linux admin
  db sqlite                          # sqlite | postgres | mysql
  locale ar                          # ar = right-to-left
  region IQ                          # how phone numbers are read
  timezone Asia/Baghdad              # today/now use it (stored as UTC)
  colors brand #6C3BFF, accent #FFB300    # theme colors, used by name in the UI
  rate api 120/min                   # "api" applies to every endpoint
  rate auth 10/min ip, 5/min phone.as_phone ?? ip    # several limits, each with a key
```
Rate keys: `user` (default; the IP when signed out), `ip`, or an expression over the request's fields. Code can read `app.name` and `app.timezone`.

`db postgres` and `db mysql` take the server's address from `DATABASE_URL` (`postgres://user:password@host:5432/name`, `mysql://user:password@host:3306/name`); without it the app keeps its data in SQLite and says so at start. `X_DB` overrides both: a file or a URL. The same app runs on all three: the code doesn't change.

## config
```
config
  max_questions = 20
  support_email = "help@example.com"
```
An env var with the key's name in upper case overrides it. Read with `config.max_questions`.

## types
- Scalars: `int num bool text date time json`. Semantic: `email phone url color password image file`.
- Limits follow the type: `text 2..100`, `text ..30` (length); `int 1..20`, `num 0..100`, `int 1..` (value). Limits may use `config` values.
- `T?` may be null; the `?` goes after the limits: `text ..30?`. `[T]` is a list, `a|b|c` an inline enum, `{k: v}` a map.
- `phone` is stored as E.164 using `region`. It accepts local and international forms, spaces and Arabic-Indic digits. `phone mobile` allows mobile numbers only. `p.local` gives "07701234567"; `s.as_phone` reads text (null if invalid).
- `password` is stored hashed, is never sent out, and needs 8+ characters. Check one with `p.matches(plain)`.
- `image` is a public file (`.url`). `file` is private; its `.url` is a signed link that works for one to two hours. Both have `.mime .size .name`. Upload params: `file 10MB jpg png webp pdf` (default 10MB; `image` takes jpg png webp gif heic unless types are listed). The type comes from the file's first bytes, not its name. Clients send files as multipart form data, or as `data:` URLs in JSON. A file a row doesn't take is deleted when the request ends; replacing or deleting a row's file deletes it.
- Text from requests is trimmed; empty text counts as null, and text fields store "" as null. Numbers and booleans sent for a text param are read as text.
- `type Name` declares a record: fields written like model fields, with no table. Use it for JSON columns and params.
- Durations `250ms 15s 10m 2h 7d` (`n.minutes`, `n.days` from a number); sizes `2MB`.

## enum
```
enum Verdict (color, points num)     # optional extra columns; untyped columns are text
  correct "صحيحة" success 1          # value "label" then the columns in order
  partial "صحيحة جزئياً" warning 0.5
  incorrect "خاطئة" danger 0
  fn earned = points > 0             # per value; self = the value
```
Use `v.label`, `v.value` (text), the columns (`v.points`), `Verdict.all` and `Verdict.parse(text)` (null if unknown). Where the type is known (a field, a param, a comparison, a `match` subject, a return type), write values bare: `status == graded`. There a value name wins over a field, function or global of the same name: in `due == today`, `today` is the value; elsewhere `today` is today's date. A `color` column colors the value's badge in the admin.

## model
```
model Comment ulid soft owner user  # flags: ULID ids, soft delete, owner
  body text ..500 "التعليق"         # name Type [limits][?] [= default] [unique] [index] [hidden] ["Label"]
  user User                         # belongs-to: column user_id; required = deleted with the user
  parent Comment?                   # optional = set to null when the other row is deleted
  source Source? on delete cascade  # override: cascade | null | restrict
  replies [Comment] order id desc   # has-many; the other model points back
  likes [User] link                 # many-to-many; X makes the link table (with created_at)
  index (video, parent, created_at)
  unique (user, video)
  top_level = parent == null        # computed field
  fn can_edit(u User) = user == u   # method: bare names are this row's fields; self = the row
  fn excerpt = body.cut(80)         # no params: read like a field (c.excerpt)
  client expanded bool = false      # only in the apps: not stored, not sent
  out ...                           # how it looks in the API, see "api"
  prune created_at < now - 60d      # rows deleted every day
  on save                           # hooks: create | update | save | delete
    if created or changed(body): ...
```
Automatic: `id` (int; `ulid` = ULID text), `created_at`, `updated_at`, `deleted_at` with `soft`. Each relation `x` also gives `x_id` and is indexed. A belongs-to also loads soft-deleted rows. Two `link` fields between the same two models are the two sides of one table. Deleting a row deletes its files, in one transaction with its cascades. `owner user`: path params of this model only find the signed-in user's rows; others get 404. Labels are used by the admin panel and in validation messages. Computed fields and one-expression `fn`s also work inside queries.
`extern model Name`, `extern type Name`, `extern fn name(...) [Type]`, `extern component Name(...)` and `extern api` blocks (endpoint lines without bodies) name things defined outside this program. Their insides are not checked.

A helper program in any language can implement extern fns on the server:
```
extern "python3 helpers/text.py"
  fn arabic_normalize(t text) text
  fn longest(posts [Post]) Post?
```
X starts the command in the app's folder (a built app: the binary's folder) once per worker, on first use, and keeps it. Each call is one JSON line on its stdin, `{"id": 1, "fn": "arabic_normalize", "args": ["..."]}`, and the helper answers one line on stdout: `{"id": 1, "result": ...}`, or `{"id": 1, "error": {"code": "spam_title", "message": "…", "status": 422}}` for an app error (any other error text is a server error). Args go out as the API sends them (rows in their `out` shape); the result comes back as the declared type (a model from its id or an object with one, an enum from its value). Other lines it prints go to the log. A call without an answer in 30 s (`X_HELPER_TIMEOUT`) fails with `helper_timeout` and the helper starts again.

## queries
```
Question.where(published and subject == s)   # bare names = fields of the queried model
  .filter(year, round)                       # bare param names: field == param, only for params that were given
  .filter(type == written)                   # any other expression: same as where
  .where(body.contains(q) if q)              # "x if c" is null when c is false; where(null) is ignored
  .order(year desc nulls last, id)
  .page                                      # reads page and per_page (default 20, max 50)
```
- Reading: `.find(id)`, `.find(phone: p)` (null when p is null; its arguments are values from outside the query), `.first`, `.count`, `.count(cond)`, `.exists`, `.any(cond)`, `.sum(f)`, `.take(n)`, `.shuffle` (random order), `.order_as(f, list)` (in the list's order), `.map(f)` (one column; inside `where` it is a subquery), `.cursor(20)` (reads `cursor`), `.group(year, round).count` (rows with the group fields and `count`).
- Relations work the same: `s.chapters.where(...)`, `rels.empty`, `x in rels`, `me in liked_by`. Everything compiles to SQL; there are no N+1 queries.
- Writing: `Model.create(f: v, g)` (`g` means `g: g`); `Model.add(...)` inserts and ignores duplicates, returning true if it inserted. `q.update(f: v)`, `q.delete`, `q.inc(f[, n])` and `q.dec(f[, n])` (never below 0) return the number of rows changed. On a row: `r.save` (no-op when unchanged), `r.update(...)`, `r.refresh`, `r.delete`, `r.inc(f[, n])`, `r.dec(f[, n])`.
- Many-to-many: `me.bookmarks.add(q)` (false if it was there), `.remove(q)` (false if it wasn't), `.has(q)`. Order by the link row with `.order(link.created_at desc)`.
- Inside `where`, the queried model's fields hide outer names. Use `self.x` for the outer row's field, and start from a relation (`subject.chapters.where(...)`) instead of comparing with a variable of the same name.
- Rows written in a `transaction` that fails are rolled back, and files saved in it are deleted.

## code
- Operators: `+ - * / %`, `== != < <= > >=`, `and or not` (give bool), `a ? b : c`, `a ?? b`, `a?.b` (a null stops the chain), `x in xs`, `x not in xs` (also for text), `1..20`, `xs[i]`, `m[k]`. From loosest to tightest: `x if c`, `a ? b : c`, `??`, `or`, `and`, `not`, comparisons and `in`, `..`, `+ -`, `* / %`, unary `-`. `int / int` gives a `num`.
- `if x` is false for null, false, 0, "" and empty lists, and true for everything else.
- Values: `"text {expr}"`, `"""multi-line"""` (the text runs from the line after the opening quotes to the line before the closing ones; common indent removed), `[a, b]`, `{k: v, k2}` (`k2` means `k2: k2`), `{...m, k: v}`, `x{a b}` (a map of x's fields a and b; null if x is null), lambdas `x => expr` and `(a, i) => expr`.
- Where a function is expected, a bare expression works, with the item's fields or `it`: `xs.filter(type == written)`.
- Globals: `me` (signed-in user or null), `now`, `today`, `app`, `config`, `t(key, {args})` (a message).
- Math: `max min round(x, 2) floor clamp(x, lo, hi)`.
- Text: `.trim .lower .upper .len .contains(s) .starts(s) .cut(n) .split(s) .digits .as_int .as_phone .matches(/re/) .match(/re/)` (list of the groups, `m[0]` being the first; the whole match when the pattern has no groups; null when it doesn't match) and `.replace(/re/m, s)`. Regexes have no look-around (`(?=`, `(?!`, `(?<=`).
- Lists: `.map .filter .find .any .all .none .count .count(cond) .sum(f) .first .last .sort(f [desc]) .unique .take(n) .shuffle .group(f)` (pairs of key and items) `.to_map(k, v) .join(s) .add(x) .empty`; `xs += ys` appends.
- Time: `t1 - t2` is a duration (`.seconds`, `.minutes`); `today + 1d`; `day.start` (midnight in the app timezone); `.date`, `.year .month .day .hour .minute .weekday` (1 = Monday) in the app timezone; `.format("D j M, H:i")` with PHP's date letters (`d j D l N m n M F Y y H G h g i s A a`); in the apps, day and month names follow the app's `locale`. Daylight saving follows the zone's rules. A time written without a zone (`"2026-03-08 02:30"`) is the app zone's wall-clock time: one that happens twice is the first, one that doesn't moves forward by the gap. `every day at 09:00` runs at 09:00 local time all year.
- Statements:
```
x = expr                       # new variable or assignment; `a, b = f()` unpacks `return a, b`
r.f = v                        # also += and -=
if cond / else if cond / else  # blocks
for x in xs                    # also `for x, i in xs`; continue, break
match v                        # arms "value: result" and "else: result"; a bare `match` takes the first true condition; also an expression
return [expr] [status 201] [msg key | msg "text" | msg(expr)] [meta {...}]
check cond else fail ...       # or: check cond else invalid field: code
fail code [status] [{data}] [msg ...] [with {args}]   # error reply; default status 400
fail e                         # raise an Error value; Error(code, status, data, msg: "", args: {}) makes one
invalid field: code            # 422 validation error on that request field
try / catch [Type] [e]         # PdfError, Error; an empty catch ignores the error
transaction                    # block; its value is the last expression
lock "key" 150s wait 120s      # block; waiting too long = fail try_again 503
queue job_name(args)           # run a job in the background
report e                       # log an error and go on
```
- `fn name(a Type, b = default) [ReturnType]`, then `= expr` or a block whose last expression is the result. A return type can be an inline enum (`graded|grading`). A `fn` with no params is called with or without `()`. `const NAME = expr`.

## api
```
api /api/v1                    # base path and JSON envelope; `api /api plain` = no envelope
  get subjects/:subject/questions(year int 1980..2100?, search text ..100?)
    check_subject(subject)
    subject.questions.where(published).filter(year).page
  post auth/login(phone text ..30, password text) public rate auth
    ...
```
- Endpoint line: `get|post|put|delete path(params) [public|admin] [rate name]`, the body indented below; its last expression is the reply's `data`. Blocks with the same base path merge.
- Signed-in users only by default. `public` = anyone (`me` may be null); `admin` = admins only.
- `:name` in a path loads a row by id, 404 if missing: the model named like it (`:practice_session` = PracticeSession), or the type of the param with that name. Other path params are text.
- Params: `name Type [limits][?] [= default] [rules]`; after the type, the parts may come in any order. GET reads the query string; the others read the JSON or multipart body. A model param `stage Stage` reads `stage_id` and loads the row (422 if missing); `stage Stage where is_active` restricts it. Limits may use `config` and path params.
- Rules: `unique(Model)` (no row has this value), `confirmed` (needs `name_confirmation`), `different(other)`, `current` (the signed-in user's password); for lists `distinct`, `distinct(field)`, `..50` (most items). `?` = may be missing or null; `given(name)` says whether it was sent.
- `return x status 201 msg registered meta {k: v}` sets the reply. Such a `return` inside a `fn` makes a reply value the endpoint can return.
- Envelope: success `{success: true, message, data, meta?}`, error `{success: false, code, message, errors?, data?}`. `.page` adds `meta.pagination {current_page, last_page, per_page, total}`; `.cursor(n)` adds `next_cursor`. Plain: the data itself; a page is `{data, next_cursor, meta?}`.
- Messages come from `messages` by code or key; with none, the message is the code with spaces (`out_of_stock` → "Out of stock"). Built-in codes bring their status (`fail not_found` is a 404): validation_failed 422, unauthenticated 401, forbidden 403, account_disabled 403, not_found 404, route_not_found 404, method_not_allowed 405, file_too_large 413, too_many_requests 429 (data.retry_after), try_again 503, invalid_signature 403, maintenance 503, server_error 500.
- Rows are sent through their model's `out` shape:
```
out id name phone.local stage{id name} created_at    # phone.local → key "phone_local"
out full ... chapters.where(is_active) years: exam_years(self)   # named shape; "..." = the default shape
out(reveal = true) body answer: answer if reveal     # shape with params: q.out(reveal: false)
```
Items: `field`, `a.b` (key `a_b`, null-safe), `rel{items}` (nested; null if missing), `rels.where(c)` (key `rels`, each in its own `out`), `rel` alone (its own `out`), `key: expr`, `key?: expr` (key left out when null). Enums are sent as their value, times as ISO 8601. Put several items on a line, or continue on indented lines. Pick a shape with `s.out(full)`.

## auth
```
auth
  user User
  login phone password       # or: login email password
  token 365d                 # bearer tokens
  active is_active           # when false, every request fails 403 account_disabled
  admin role == admin        # defines me.is_admin
```
Built in: `login(user, device_name)` returns `{token, token_type: "Bearer", expires_at, user}` (user through `out`); also `logout()` (this token), `logout_others()` and `revoke_tokens(user or users)`. Deleting a user deletes its tokens. Write the register, login and profile endpoints yourself with these.

## jobs
```
job grade(s PracticeSession) tries 3 backoff 15s, 60s timeout 10m
  ...
  on fail                    # after the last try, or at once for an error that can't be retried
    ...
every day 03:00              # also: every 5m, every hour
  ...
```
`queue grade(s)` runs it in the background. A model param is stored as its id; if the row is gone, the job is skipped. A failed run is logged and tried again; errors with `retryable` false (like `PdfError`) skip the retries.

## admin
```
admin /admin brand app.name color indigo font Cairo collapsible login email
  group "المحتوى"                 # sidebar groups, in order
    Subject "مادة" "المواد الدراسية" icon book-open reorder sort_order
      form
        section "المادة" cols 2
          stage preload reset branches
          name placeholder "مثال: الفيزياء"
          branches multiple options stage?.branches
      table
        name search sort
        chapters.count "الفصول"
      filters stage is_active
      delete warn "…" bulk
      relation chapters "فصل" "الفصول"
        form / table / delete      # the same parts as a resource
```
- `admin` options: `brand expr`, `color name`, `font name`, `collapsible`, `login email|phone` (the sign-in field; default: the one in `auth`).
- Resource line: `Model "singular" "plural"`, then `icon name`, `title field` (default: `name` or `title`), `order f [desc]`, `reorder f` (drag to reorder; also the default order).
- Form lines: `field [options] ["Label"]`. Labels, types, limits and validation come from the model. Options: `preload`, `reset f` (clear f when this changes), `multiple`, `options <expr>`, `placeholder ""`, `help <expr>`, `rows N`, `full`, `max 2MB`, `dir name`, `reveal`, `default v`, and `required|disabled|hidden [if cond]`. In conditions and option expressions, form field names are their current values; `record` is the row being edited (null when creating); `creating` and `editing` give the page mode. In a relation's form, the parent's field holds the parent row.
- `section "Title" [cols N] [if cond]` groups form lines; `form cols N` sets columns when there are no sections.
- Table lines: `path [options] ["Label"]` or `key: expr [options] ["Label"]`. A path through a has-many lists the values (`branches.name badge`); `rel.count` and `rel.count(cond)` count. Options: `search sort badge color(expr) toggle icon circular wrap since date "Y-m-d" empty "—" optional hidden` (`optional`: the user can hide the column; `hidden`: starts hidden) and `disabled if cond`. An indented `on change` block runs after a `toggle` changes, with `record`.
- `filters` lists fields: relations and enums become selects, bools yes/no. A computed field works too when its path ends in one of those (`doctor = slot.doctor`).
- `delete [warn "text"] [bulk] [hidden if cond]` enables deleting. `bulk name "Label" [icon i] [color] [confirm "text"]` with an indented block runs on `records` (a query of the selected rows); `toast "text"` shows a notice. `on save` runs after a save, with `record` and `changed(field)`.
- Only active admins can sign in. Phone fields show and search in local form. Password fields left empty keep the old value. Fields used in conditions or options update the form as they change, and choices load fresh each time a form or list opens. A column's label defaults to its field's label (`stage.name` → the label of `stage`). An upload goes to `dir`'s folder (`max 2MB dir subject-icons`). Colors: `gray primary success warning danger info`.
- `x admin <email or phone>` makes that user an admin (creating it if needed) and prints a new password for a new user; `--password p` sets one, `--set field=value` fills other required fields. The login must be the kind the panel signs in with (`login email` in the block, else the app's login): `x admin` refuses a phone number for a panel that signs in by email. A built app takes the same command: `./quiz admin admin@example.com`.

## ui
```
sheet Comments(video Video, on_count fn(int)) height 74%     # also: screen Name(params) route "/path"
  state sort top|newest = top              # changing a state re-renders
  state draft = editor()                   # text box: .text .before_cursor .replace_before_cursor(re, s) .clear .focus .unfocus
  state photo = picker("image/*", 5MB)     # a file to pick: .pick() .picked .name .size .type .url .clear
  items = paged get videos/{video.id}/comments(sort) on_first(r => on_count(r.meta.total))
  shown = items.items.count                # derived value
  fn send()                                # action; API calls inside are awaited
    ...
  component Tile(c Comment, reply = false) # nested: sees the sheet's state and fns
    row pad 16
      on long_press -> open_menu(c)
      text c.body
  col                                      # the view: one element per line, children indented
    text "{shown} comments" bold 16
    list items as c expand
      Tile(c)
```
- Elements: `col`, `row`, `stack`, `list source as x` (infinite scroll and pull to refresh for a paged source; an `empty icon "title" ["message"]` child shows when there are no items), `text expr`, `icon name`, `image url`, `avatar user`, `button "Label"`, `icon_button name`, `input state [hint ""] [lines 1..4] [max 500] [readonly(cond)]`, `segmented state a "A" b "B"`, `chip "label" [avatar u]`, `tag "text"`, `divider`, `space [N]`, `spinner [N]`, components by name `Tile(c)`, and `for x in xs` (repeats its children).
- Icons are Material Symbols names (`push_pin`, `arrow_back`, `delete`). Icons that point one way (`arrow_back`, `send`, `reply`) are mirrored in right-to-left apps, so `arrow_back` is always "back". A name in Flutter's style (`flag_outlined`, `send_rounded`) draws the plain icon. On Android, a newer Symbols name that the older Material Icons set lacks draws the nearest icon (`keep` draws `push_pin`).
- Modifiers after an element, in any order: `pad N` or `pad(l, t, r, b)`, `gap N`, `expand`, `center`, `end`, `scroll`, `safe` (safe area and keyboard), `bg color`, `size(n)`, a bare number (text or icon size), colors `muted brand error surface surface_high` (and the app's `colors`) or `color(expr)`, `bold italic ellipsis`, `if cond` (shown only when true). The tap action `-> action` comes last and takes the rest of the line. Other events go on their own line among the children: `on long_press|change|tap -> action`.
- Actions: `go "/route" [with x]`, `back`, `open Sheet(args)`, a `menu` block of `item icon "Label" [error] [if cond] -> action` lines (icon and label may be `(expr)`), `toast "text"`, `error e`, `copy text`, `haptic light|select`, `need_login()` (false, and shows sign-in, when signed out), a `debounce 250ms` block, fn calls and assignments. The view refreshes after every action.
- `signed_in` is true when someone is signed in. Formatting: `compact(1200)` = "1.2K", `time_ago(t)`. UI text is translated through `messages` when an entry with the same text exists.
- Files: `photo.pick()` opens the system's file picker (call it first in a tap's action) and is true when a file was chosen; a file over the picker's size is refused with a message. `image photo.url` shows it before it is sent; passing the picker to an API call (`post snaps(caption, photo)`) sends the file to an `image` or `file` param.
- Offline: a built web app keeps its page and scripts, and the API replies it has read, so it opens and shows those without a network, with a notice; writes need the network and fail with "Can't reach the server". Signing in or out forgets the kept replies.
- API calls: `get|post|put|delete path(args)` matching an endpoint in `api` (`{expr}` fills a `:param`). The result is the reply's data; a page or cursor reply gives `.data`, `.meta` and `.next_cursor`. `paged get ...` makes a source with `.items .refresh .insert_first(x) .remove(cond) .meta` and `on_first(fn)`; it reloads when its inputs change. Rows in the apps have the model's `out` keys plus its `client` fields.

## messages
```
messages ar
  registered "تم إنشاء الحساب"
  fewer_questions "وجدنا {count} من {requested} أسئلة"
```

## test
```
test "login fails with a wrong password"
  r = post auth/login(phone: "07701234567", password: "wrong")
  expect r.code == invalid_credentials
```
Each test gets a fresh database. `me = u` acts as that user (no token needed). `upload("tea.png")` is a small file of that type to send or store (`upload("big.pdf", size: 11MB)` for limits). A call like `post orders(items: [...])` or `get doctors/{d.id}` goes through the real request path and returns `{status, success, code, message, data, errors, meta}`; a row argument is sent as its id. A bare name compared with text is that text (`r.code == out_of_stock`). Jobs a request queues run before the test goes on. A failed `expect` shows both sides.

## native
```
native js fn share(text text) bool
  """
  if (!navigator.share) return false;
  await navigator.share({ text });
  return true;
  """
```
The escape hatch for platform SDKs: `js` (the web app), `kotlin`, `swift` and `c`. The code between the `"""` stays as written (no `{}` values, no `\` escapes). The params are variables of the same names and the code returns the fn's value; a `js` fn whose code uses `await` waits, so call it in an action, not in the view. Give a fn one block per language, each with the same params. A fn with no block for a target gives null there, with a warning. A `kotlin` block is the body of a `suspend fun` (so it may wait; call it in an action): `text` params are `String`, `int` `Long`, `num` `Double`, `bool` `Boolean` and others `Any?`; `context` is the app's `Context` and `activity` the current activity (or null); `import` lines in the block go to the top of the file. A `swift` block is the body of a throwing Swift function that runs on the action's own thread (so it may wait; call it in an action): the params are typed the same way (`String`, `Int`, `Double`, `Bool`, others `Any?`); `onMain { ... }` runs UIKit code on the main thread and gives its value (`return try onMain { UIDevice.current.name }`), and `waitFor { done in ... }` waits until the code calls `done(value)` once, from any thread; `import` lines go to the top of the file.

## cli
```
x new [name] [--targets api,web,android,ios,windows,macos,linux,admin] [--auth phone|email|none] [--region IQ] [--db sqlite|postgres|mysql] [--extras payments,push,admin] [-n]
x check [--json]       # every problem, one line each
x run [api|web|android|ios|windows]  # dev server (android: also the app on the emulator or phone; ios: also dist/ios for this server, and the simulator on a Mac; windows: also its window), reloading after each edit
x test [filter]        # the test blocks
x add <target>         # add web, admin, android... with what it needs: for admin an `admin` rule and a block for every model; for app targets a first screen
x show [name]          # the app at a glance, or one model, enum, fn, endpoint, screen or job: its source, what X adds, where it is used
x build <target...>    # release output in dist/ (api --os linux: a Linux server binary from any system)
x outline              # names and signatures only: read this instead of whole files
x corpus [folders] [--out f.jsonl]   # training data for a model that writes X: each top-level block of each app that passes x check
x docs [topic]         # this guide, or one topic
x deploy <ssh://user@host[:port][/folder]> [--port N] [--rollback]   # put the app's server on a Linux machine
x admin <email|phone> [--password p] [--set f=v]   # make or find an admin user
x mcp                  # check, test, outline, docs and build as MCP tools
```
- `x new` asks its questions in a wizard when a person runs it in a terminal. Without a terminal (an AI or a script) it never asks: it uses the flags, and if a required choice is missing (`--targets`, `--auth`, and `--region` for phone sign-in) it stops with a one-line error that lists the options. `-n` takes the defaults instead: an API with email sign-in on SQLite. The wizard ends by printing the equivalent command. Without a name, `x new` sets up the current folder; it never overwrites an app.
- `x new` writes `src/app.x` (sign-in, a `Note` model owned by its user and its API, plus screens and an admin panel when those targets are chosen), `src/tests.x`, `CLAUDE.md` ("This app is X. Read `x docs` first. Run `x check` after every edit."), `.mcp.json` (runs `x mcp`), `.claude/settings.json` (a hook that runs `x check --hook` after each edit to a `.x` file and shows Claude the problems) and `.gitignore`.
- `x check` output: `src/app.x:12: E203 Order has no field 'stauts' (did you mean 'status'?)`.
- `x test` runs each test on a fresh SQLite database in memory. `X_TEST_DB=postgres://...` (or `mysql://...`) runs them on that database instead: it drops every table in it first, so give it one made for tests.
- `x run` serves the API, and the web app on the same port when the app targets web; it reloads after each edit that passes `x check`. `x build web [--api URL]` writes the web app to `dist/web` for any static host.
- Android apps are native (Kotlin and Jetpack Compose, no web view). `x build android [--api URL] [--id com.example.app]` writes the project to `dist/android` and, when the Android SDK and Gradle are on the machine (Android Studio installs both), builds `dist/<app>-debug.apk`; `--release` builds a shrunk `dist/<app>.apk` and `--bundle` a `dist/<app>.aab` for Google Play, signed with the key in `X_KEYSTORE` (`X_KEYSTORE_PASSWORD`, `X_KEY_ALIAS`, `X_KEY_PASSWORD`), else with the debug key for testing. `--version 1.2.0 --code 12` set the version. Without `--api` the app calls `http://10.0.2.2:8080`, the computer as the emulator sees it. An `icon.png` beside `src/` becomes the launcher icon.
- `x run android [--port N]` serves the API and builds, installs and starts the app on the one connected emulator or phone (USB debugging on), which reaches the server through `adb reverse`. Edited screens show up in the running app at once, without a new build; problems in the sources show over it. Only a change to a `native kotlin` fn needs `x run android` again.
- iOS apps are native too (Swift and SwiftUI, iOS 17 and later, no web view), from the same screens. `x build ios [--api URL] [--id com.example.app] [--team TEAMID]` writes an Xcode project to `dist/ios`, which a Mac with Xcode 15 or later builds: there, `sh run-simulator.sh` builds the app and starts it in the iPhone simulator, or open the `.xcodeproj` and press Run (on a phone, after choosing the team under Signing). Without `--api` the app calls `http://localhost:8080`, the Mac itself as the simulator sees it. `--version 1.2.0 --code 12` set the version. A bundle id takes letters, digits, hyphens and dots (the default is `dev.x.<app>`). An `icon.png` of 1024 by 1024 beside `src/` becomes the app icon, else the brand color with a white x.
- `x run ios [--port N]` serves the API and writes `dist/ios` for this server, at the computer's address on its network; on a Mac it then starts the app in the simulator. From Windows or Linux, copy `dist/ios` to a Mac once and run it there (the Mac must reach this computer's port). Edited screens show up in the running app without a new build; a change to a `native swift` fn needs a new build.
- Windows apps are one program: `x build windows [--api URL] [--id com.example.app]` writes `dist/<app>.exe`, a copy of x with the app inside that opens it in a window of its own (the web screens in the web view Windows has, WebView2; no console, no installer). Without `--api` the app's API runs inside it too, on 127.0.0.1 and answering only its own window, with the database and uploads in `%LOCALAPPDATA%\<id>`; with `--api` the screens call that server. A second start brings the open window to the front. `icon.png` becomes the program's and the window's icon. From a terminal, `<app>.exe admin <login>` makes an admin in its data.
- `x run windows [--port N]` serves the app as `x run web` does and opens its window on it, with the developer tools on F12; edits show up at once, and closing the window ends the run.
- `x deploy ssh://user@host` runs the tests, builds the server for Linux and, over one ssh connection, puts it in `/srv/<app>` (for root; else `~/<app>`; a `/folder` in the address overrides), keeps the previous version, and runs it as a systemd service that restarts it (a user service, or a background process, where it can't). It waits for the app to answer; a new version that doesn't is replaced by the previous one at once. `--rollback` goes back one version. Settings live in `env` in that folder (`PORT`, `DATABASE_URL`, `X_URL`, config values); the database and uploads stay there too. ssh must already sign in without questions (a key, and the server known). For a domain with HTTPS, put a proxy such as Caddy in front.

## example
```
app shop
  targets api web android
  db sqlite

auth
  user User
  login email password
  token 30d
  admin role == admin

model User
  name text 2..60 "الاسم"
  email email unique
  password password
  role customer|admin = customer
  orders [Order]
  out id name email

model Product
  name text ..100 "الاسم"
  price num 0.. "السعر"
  stock int = 0
  photo image?
  out id name price stock photo.url

model Order owner user
  user User
  items [OrderItem]
  status pending|paid|shipped = pending
  total = items.sum(price * qty)
  out id status total items{product qty price} created_at

model OrderItem
  order Order
  product Product
  qty int 1..
  price num

type CartLine
  product Product
  qty int 1..

api /api
  get products(search text ..50?) public
    Product.where(name.contains(search) if search).order(name).page
  post orders(items [CartLine] ..20)
    o = transaction
      o = Order.create(user: me)
      for l in items
        check l.product.stock >= l.qty else fail out_of_stock 409 {product_id: l.product.id}
        OrderItem.create(order: o, product: l.product, qty: l.qty, price: l.product.price)
        l.product.dec(stock, l.qty)
      o
    return o status 201 msg order_placed

admin /admin
  group "المتجر"
    Product "منتج" "المنتجات"
      form
        name
        price
        stock
        photo max 2MB
      table
        photo circular
        name search sort
        price sort
        stock sort

screen Products route "/"
  state search = ""
  items = paged get products(search)
  col
    input search hint "ابحث"
    list items as p expand
      empty shopping_bag "لا توجد منتجات"
      row pad 12 -> go "/product/{p.id}"
        image p.photo_url size(56)
        col expand
          text p.name bold
          text "{p.price} د.ع" muted
```
