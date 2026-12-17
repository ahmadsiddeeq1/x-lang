# X, Phase 0: does it save tokens?

8–9 December 2026. Everything here can be rerun: see "Files" at the end.

## Verdict

**Stop: X doesn't make whole sessions 3× cheaper.**

- **Code:** X needs 4.1× fewer tokens than the Laravel and Flutter originals (3.8× with the older tokenizer). Given the same briefs, the same model wrote 3–9× less code in X than in Laravel + Flutter.
- **Whole sessions, your bar:** fresh agents built the same two briefs both ways, and every API call was counted. X was 2.1× cheaper on the clinic app and 1.25× on the Trendify comments: **1.6× overall**, or 1.3× without one reply the Laravel + Flutter agent lost to the output limit.
- **Why so little:** in every run, 51–62% of the cost was the agent's thinking, and the X agents thought about as much as the Laravel + Flutter ones. The code itself was 4–14% of the cost. X shrinks the code, but the code is a small part of a session.
- **Learnability:** blind agents wrote valid X from the spec alone (with about 60 spec gaps noted), so X can be learned from its guide. It just doesn't pay off in tokens.
- **The fallback:** a TypeScript framework with X's design would save less code than X (about 2.3×), so it would save even less per session.

**Recommendation:** don't build X, or the TypeScript framework, to save tokens. The test favored Laravel + Flutter in one way (an extra rule against lost replies), but to reach 3× the X runs would have had to cost less than half of what they did. In these runs, replies lost to the output limit wasted more (3.5M units) than X saved (1.3M): asking agents for work in pieces that fit in one reply would save more than a new language.

## What was measured

Two things: the size of the code, and the cost of whole agent runs (see "Control test"). For the code, five slices of two real apps were rewritten in X by hand, with the same behavior, and counted against the originals:

| Slice | Original |
|---|---|
| S1 Accounts, sign-in, profile, daily AI limits | AI quiz: Laravel 12 controllers, requests, resources, models, enums, middleware, response envelope, error renderer, usage limiter, migrations, routes |
| S2 Catalog, questions, bookmarks, AI explanations | AI quiz: Laravel |
| S3 Practice sessions, question picking, AI grading | AI quiz: Laravel, including the queued grading job |
| S4 Admin panel: subjects with chapters, users | AI quiz: Filament 4 |
| S5 Comments: API and the app's comment sheet | Trendify: Laravel API and the Flutter sheet |

Tokens were counted with tiktoken (`o200k_base`, the GPT-4o tokenizer, and the older `cl100k_base`). Claude's tokenizer isn't public; both sides are code with the same Arabic strings, so the ratios should carry over roughly, not exactly.

## Code size

| Slice | Original lines | X lines | Original tokens | X tokens | Ratio | Ratio (cl100k) | Ratio without comments |
|---|---:|---:|---:|---:|---:|---:|---:|
| S1 Accounts and limits | 1,226 | 145 | 9,216 | 1,249 | 7.4× | 6.9× | 6.6× |
| S2 Catalog and questions | 1,273 | 250 | 10,078 | 2,500 | 4.0× | 3.9× | 3.8× |
| S3 Practice and grading | 1,549 | 330 | 13,038 | 3,710 | 3.5× | 3.1× | 3.2× |
| S4 Admin panel | 807 | 82 | 5,893 | 929 | 6.3× | 4.9× | 6.3× |
| S5 Trendify comments | 864 | 293 | 8,642 | 3,009 | 2.9× | 2.8× | 2.8× |
| **Total** | **5,719** | **1,100** | **46,867** | **11,397** | **4.1×** | **3.8×** | **3.8×** |

- **The whole: 4.1× fewer tokens** (3.8× with the older tokenizer, 3.8× with comments and blank lines removed on both sides). 90 original files become 6 X files.
- **Biggest where the work is declarative.** Accounts (7.4×) and the admin panel (6.3×) are mostly things X has built in: the response envelope, validation, phone numbers, sign-in, the active-account check, admin forms and tables.
- **Smallest where the work is logic or UI.** Practice and grading is 3.5× (3.1× on cl100k). Trendify comments is 2.9×: its API part is 3.2× and its Flutter UI part 2.6×. Screens are where X saves least.
- **The spec costs 6,764 tokens**, read once per session and then cached (prompt-cache reads cost a tenth). Reading these five slices once in X instead of the originals saves 35,470 tokens, about five times the spec.
- The X samples include configuration and extern declarations that have no counted counterpart (643 tokens); counting them anyway gives 3.9× (3.6× on cl100k).

## Would a TypeScript framework do as well?

The fallback plan was a TypeScript framework with the same ideas. To estimate it, S1 and S4 were written again as TypeScript for an imagined framework with the same built-in features (`bench/ts-estimate/`), formatted the way TypeScript usually is.

| Slice | Original | TypeScript framework | X | TypeScript ÷ X |
|---|---:|---:|---:|---:|
| S1 Accounts and limits | 9,216 | 2,133 (4.3× smaller) | 1,249 (7.4×) | 1.7× |
| S4 Admin panel | 5,893 | 1,735 (3.4× smaller) | 929 (6.3×) | 1.9× |

About two thirds of the saving comes from the design (built-in envelope, auth, validation, admin, data defined once), and one third from the syntax (no imports, braces, quotes, `async`/`await`, or repeated names). A TypeScript framework would keep the larger part, needs no spec, and every model already writes TypeScript fluently. If its 1.7–1.9× overhead held on all slices it would land near 2.3× overall, under the 3× bar; that is an extrapolation from two slices of one imagined framework.

## Blind test

Two fresh agents got only the spec and a plain-English brief. They could not see the samples, the checker or the original code, and could not run anything. I then ran the checker on what they wrote and read every line.

| | Clinic app (new) | Trendify comments |
|---|---|---|
| Scope | app and sign-in, 4 models, 8 endpoints, an hourly job, an admin panel with 3 resources, 5 screens and a sheet | the same feature as S5: the model, 8 endpoints, the comment sheet |
| Written | 5 files, 270 lines, 2,070 tokens | 1 file, 231 lines, 2,684 tokens |
| Checker | 3 reports, all from the checker being stricter than the spec (fixed); now passes | no problems |
| My review | no code that contradicts the spec | no code that contradicts the spec |
| The agent's run | 0.95M input-token units, 8 API calls | 1.05M input-token units, 4 API calls, 19 minutes |

- **The samples weren't squeezed.** The blind comments file is 11% smaller than my hand-written one (2,684 against 3,009 tokens). Counted with it, S5 is 3.2× and the total 4.2×.
- **Both finished in one pass**, with nothing from the brief left out. Their behavior differs from the original only where the brief left room. For example, the original notifies the video's creator about their own comment, while the blind version doesn't.
- **Limits of the check.** The checker can't judge behavior, so that part rests on my reading, and I wrote the spec. Where the spec was silent, the agents invented a form and said so; I counted those as gaps, not errors.

The gaps Phase 1 must settle:
- **Missing features:**
  - Formatting dates and times for display; the clinic agent invented `.format("H:i")`.
  - A confirm dialog and a password input.
  - The app's sign-in flow: where the token is kept, which screen `need_login()` opens, and going on after sign-in.
  - Relations reached through another model, such as an appointment's doctor via its slot.
- **Unclear meanings:**
  - What `.match` returns. The agent and I read it differently: does the list start with the whole match?
  - Whether `find(x)` inside a query sees the model's fields, and what `find(null)` returns.
  - Whether a built-in error code brings its own status.
  - Operator precedence, and early `return` in app actions.
- **Forms the spec never shows:**
  - API calls without arguments, loading one record on a screen, and route params.
  - Whether the app passes a row or its id for a model param.
  - The parts of a `.group` pair, `client` list fields, the values `color(expr)` takes, `pad(...)` with expressions, and the icon set.

## Control test: whole sessions

Fresh agents built the same two briefs in Laravel 12 (Sanctum, Filament 4) and Flutter, with the same model (Claude Opus 5.5), agent type and settings as the blind X runs. The rules were the same too: no commands, only Read and Write, and no looking at other code. The X agents read the 6.8k-token spec; the Laravel + Flutter agents read no guide. For the comments feature, the X agent got Trendify's settings and extern declarations, and the Laravel + Flutter agent got the signatures of the real Trendify helpers the original code uses (`control/trendify-comments/existing/`). The briefs are in `bench/briefs/`.

Every API call of each run was added up from the agents' transcripts (`bench/session_usage.py`). Cost is in input-token units, with Anthropic's price ratios: cache read 0.1, cache write 1.25, output 5. The token figure the agent tool shows when a run ends (about 200k for every run here) is only the final context, not the cost.

| | Clinic app in X | Clinic app in Laravel + Flutter | Comments in X | Comments in Laravel + Flutter |
|---|---:|---:|---:|---:|
| Code written (tokens) | 2,070 | 19,192 | 2,684 | 8,320 |
| API calls | 8 | 41 | 4 | 12 |
| File reads, writes | 5, 5 | 62, 65 | 3, 1 | 7, 8 |
| Output tokens | 113k | 258k | 140k | 163k |
| of it thinking | 106k | 203k (75k without the lost reply) | 131k | 142k |
| **Cost** | **0.95M** | **1.98M** | **1.05M** | **1.32M** |
| Laravel + Flutter ÷ X | | **2.1×** (1.35× without the lost reply) | | **1.25×** |

Overall, the X runs cost 2.0M and the Laravel + Flutter runs 3.3M: **1.6×**, or 1.3× without the lost reply. X wrote 5.8× less code.

- **Thinking is most of the cost:** 51–62% of each run in the table. The code and the agents' replies were 4–14%, and re-reading the context on each call was the rest. The X agents thought about as much as the Laravel + Flutter ones, while working in a language they had just read about.
- **Bigger output risks lost replies.** In a first attempt, both Laravel + Flutter agents thought for 128,000 tokens, the limit of one reply, before writing anything. The harness throws such a reply away and the agent starts over, so they looped until the app's process exited: 2.8M units, nothing written, not counted above. The reruns added one rule: write each file as soon as it is worked out, because a reply holds about 128,000 tokens. Even so, the clinic agent lost its first reply (0.7M units) before it started writing. The X runs stayed just under the limit: their longest replies were 101k and 127k tokens.
- **The extra rule favors Laravel + Flutter**, and the X runs didn't get it. But for X to reach 3×, its runs would have had to cost less than half of what they did.
- **Both sides are complete.** The Laravel + Flutter code covers every part of the briefs I checked, and all of it parses (`php -l`, `dart format`). Like the X code, it was never run.
- **The pause didn't change the X clinic run's cost.** It was stopped by the usage limit, but its cache had already expired during its 14-minute thinking reply.
- **One run per side per task**, so the spread between runs is unknown.

## The checker

`proto/xcheck.py` is a working prototype of `x check`: a parser for the whole spec plus name and type checks (models, fields, relations, enums, `out` shapes, endpoints called from the apps and their params, admin fields and options, config keys, rates, jobs, UI elements and state). Where a type is left open (extern models, JSON) it stays quiet rather than guess.
- Both sample apps and the spec's example pass with no problems.
- In `proto/tests/mutations.py`, 47 typical mistakes are planted one at a time (misspelled fields, enum values, endpoint paths, params, states, types, rates, config keys, admin fields; wrong argument counts; a has-many without a back reference; bad indentation). It reports all 47, most with a "did you mean" hint.
- It can't run code, so it says nothing about behavior.

## Fairness

- Both sides have the same features. The X samples differ in small ways, listed below.
- X's standard library was shaped by this app's conventions: the response envelope, error codes, the Iraqi phone type and the pagination format. That is the bet behind X (a standard library that already does what apps need), but it means these apps fit X well. An app with other conventions would need more X code.
- Each original file is counted once. Excerpts are by line range (`bench/manifest.json`), and when a choice was unclear the one that made the original smaller was taken (migration wrappers left out, for example).
- Left out on both sides: language files, framework defaults, `config/ai.php`, and generic infrastructure (the AI quiz OpenAI client, PDF and image tools, Arabic normalizing, the question generator and book retrieval; Trendify's video lookup, relationships, text filter, notifier, stats, cursor and mention helpers; Flutter's shared widgets).
- PHP `use` lines and Dart imports are counted; X has no imports by design.
- The two AI prompts render to exactly the same text on both sides (`bench/check_prompts.py`).
- Comments: the originals have some (6.7% of their tokens), the X samples none; without them the total is 3.8×.

Behavior differences in the X samples:
- A branch id that doesn't exist gives the generic 422 message instead of `branch_mismatch`, and validation reports one field error at a time where Laravel collects them all.
- `PUT me` ignores an explicit null stage instead of answering 422.
- Trendify's `sort` param answers 422 for unknown values where the original falls back to `top`.
- A soft-deleted parent comment behaves slightly differently in edge cases, because belongs-to relations also load soft-deleted rows.
- UI spacing is approximated with `gap`, the "Creator" tag uses the built-in style, and UI text goes through translations automatically.
- Foreign keys are indexed automatically, so two explicit indexes were dropped; in the admin, `live` is implied and the subjects table may get a row delete action.
- `set_time_limit` was dropped, and `ai.json` also validates the result's type.

Replaced by X built-ins: the envelope (`ApiResponse`, `ApiExceptionRenderer`), pagination, `EnsureUserIsActive` (`active`), the session route binding (`owner user`), the `IraqiPhone` class and rule (the `phone` type), `FileController` and file cleanup (the `file` type), token cleanup on user delete, the `ai_usage_logs` table (built-in AI logging), Trendify's viewer-context priming (`me in thunderers`) and cursor helper (`.cursor`), and the Dart `Comment` model (generated from `out`).

## What Phase 0 can't tell

- **A model trained on X.** Today's models reason about X about as much as about Laravel. Whether a model that had learned X would reason less can't be measured.
- **Fix loops** with a real compiler, real tests and runtime errors, on either side.
- **Longer work**: the runs built from scratch. Reading and changing an existing app, where X's smaller code would be re-read many times, wasn't measured.
- **The output**: speed and binary size need the compiler.
- **Tokenizers**: the code counts use OpenAI's tokenizer; the run costs are Claude's own counts.

## Phase 1: the `x` tool

9 December 2026. You chose to keep building X despite the verdict above. Phase 1 builds the real tool in Rust, API target first.

**What works.** `x/` is one Rust program, about 16,300 lines at first (18,800 with the web target), and the release binary is about 4 MB with SQLite, the HTTP server and bcrypt inside. It has these commands: `x new`, `x check`, `x run`, `x test`, `x build api` (a standalone server binary), `x outline`, `x docs` and `x mcp`. Behind them:
- the parser, the declaration checks, and the name and type checks;
- an interpreter, with queries compiled to SQL;
- the response envelope, validation in English and Arabic, bearer tokens, owner scope, rate limits, locks, transactions, jobs with retries, `every` schedules and prunes.

`docs/COMPILER.md` describes how it's built.

**How it was checked.** `examples/` has three apps with 26 tests, and all of them pass. The apps are the spec's shop, the clinic a blind agent wrote in Phase 0, and the Phase 0 quiz sample, run on SQLite. Also checked by hand over real HTTP:
- tokens and logout;
- form and JSON bodies;
- the rate limit;
- 10 users booking one slot at once: one 201, nine 409;
- a failing job retried 3 times before its `on fail` ran;
- an `every 5s` block;
- a built binary serving the clinic.

A list's belongs-to relations load with one query each, so a list of 20 appointments with their slots and doctors costs 4 queries instead of 42.

**What didn't run yet on 9 December** (all of it was built later; see below):
- MySQL and Postgres: apps ran on SQLite;
- uploads, the admin panel and the app targets other than web;
- `extern` code.

The quiz's `exam_round` uses regex look-ahead, which Rust's `regex` crate lacks. `x check` now reports it, so `samples/quiz` fails the check. The copy in `examples/quiz` has the same patterns rewritten without it, and the benchmark sample is unchanged.

**Name and type checks (10 December).** `x check` now has the prototype's name and type checks, ported to Rust (`x/src/check.rs`). A misspelled field, value, name, param, endpoint or element is reported at its line, usually with a "did you mean" hint, before anything runs:
- It reports all 47 planted mistakes (`python proto/tests/mutations.py --x`), with the same lines and messages as the prototype.
- It reports nothing on the seven apps here, except the look-ahead regexes in `samples/quiz`.
- It takes about 0.1 s per app; the prototype takes 0.8 s.
- 1,000 randomly broken copies of the apps never crashed it.
- `x run`, `x test` and `x build` run it first: errors stop them, warnings don't.

The tests in `examples/` are checked as well. A test's endpoint call returns the whole reply (`r.status`, `r.code`, `r.data`), so `r.sucess` is reported. Keys read from `r.data` aren't checked, because a failed call's `data` holds the error's data.

**`x new` (10 December).** `x new shop --targets api,web --auth email` writes a starter app and sets the folder up for an AI agent:
- `CLAUDE.md` tells the agent to read `x docs` and run `x check`.
- A Claude Code hook runs `x check` after each edit to a `.x` file and shows Claude the problems.
- `.mcp.json` runs `x mcp`, which offers check, test, outline, docs and build as tools.
- The starter has sign-in, a `Note` model owned by its user, the API and tests, plus screens and an admin panel when those targets are chosen. Every kind passes `x check` and its own tests, and one served over HTTP behaved as written.
- A person in a terminal answers a few questions; an AI passes flags, and gets a one-line error listing the options when a choice is missing.

The hook also works in a real Claude Code session (`claude -p` with Haiku). Claude was asked to misspell `is_active`. Right after that edit it was shown `src/app.x:31: E203 User has no field 'is_actve' (did you mean 'is_active'?)`, and it fixed the typo with one more edit. The hook said nothing after the fix. The same session connected to `x mcp` and listed its five tools.

**Web target (10 December).** Screens, sheets and components now run in the browser. `x run` serves the web app beside the API on one port when the app targets web, and `x build web` writes it for any static host. The compiler (`x/src/web.rs`, about 2,200 lines) turns the UI blocks into one JavaScript file; a runtime of about 1,900 lines of JavaScript and 640 of CSS renders it. Both are built into `x`.
- The clinic app's web files come to about 24 KB gzipped: 19 KB runtime, 3 KB styles, 2 KB for its own screens.
- `x run` reloads on each edit. A change that passes `x check` is served at once and the page reloads itself; a change with errors keeps the last good version running, with the problems shown on the page.
- Tested in Chrome with the clinic app (45 doctors) and a test app in Arabic: infinite scroll, filters and search, sign-in and registration with field errors, booking through a sheet, a menu, back and forward, right-to-left layout, translated text, a text editor with `@` mentions, sign-out, an expired token and a phone-sized screen. A starter from `x new --targets web`, a built binary, and `x build web --api` files on a separate server also worked.
- Testing turned up about a dozen problems, all fixed, among them: inputs that never rendered, a text box that lost focus when a row appeared above it, and English punctuation out of place in Arabic text.
- `docs/COMPILER.md` has the details, and what the web can't do yet: pull to refresh, file inputs, offline use and `native js` blocks.

**AI calls removed (12 December).** X apps don't call AI services: the AI writes the app in X, and the finished app needs no AI service. `ai.text` and `ai.json` came into the spec in Phase 0 from the quiz app, which grades answers with OpenAI. They were built on 11 December (Claude and OpenAI over HTTPS), then removed on 12 December, along with the 6 HTTPS crates, the spec's `ai` section and the AI test helpers. The binary is back to 4.8 MB.
- In `examples/quiz`, writing an explanation and grading written answers are now `extern fn`s, like the quiz's other left-out helpers. The Phase 0 samples are unchanged, so the check on `samples/quiz` now also fails on its AI calls.
- The planted mistake for a misspelled AI option is gone from `proto/tests/mutations.py`. The other 46 are all still caught.
- Two interpreter bugs found during that work stay fixed: a fn's inline return union (`graded|grading|limit_reached`) had no values at run time, and a comparison that then failed had already run its left side twice.

## Phases 1 to 4, finished (12 to 17 December)

You asked to complete the phases and then write the documentation. The original plan (8 December) had four: 1 the backend and the CLI, 2 the web, 3 desktop, Android and iOS, 4 a fine-tuned model, binary syntax-tree storage, native desktop widgets and IoT or edge devices. You chose native phone apps (Compose and SwiftUI), the system's web view for desktop apps, no push or payments (X stays free of outside services), and for Phase 4 whatever this PC allows. Where each piece is described: `docs/COMPILER.md` for how it's built and tested, `docs/GUIDE.md` for how to use it.

**The rest of Phases 1 and 2 (12 December):**
- Uploads: `image` and `file` fields and params, type checks from the file's bytes, signed links to private files.
- The admin panel: the `admin` block becomes a whole panel at `/admin`, served by the API program; `x admin` makes admins.
- Time zones with daylight saving, from tz data built into `x`.
- `extern` helper programs in any language, over JSON lines.
- `x show` and `x add`.
- PostgreSQL and MySQL, through their wire protocols, which X speaks itself with no new libraries. All three examples pass their tests on SQLite, PostgreSQL and MySQL.
- A static Linux build of `x` (made on Windows with zig), and `x deploy`, which puts an app on a Linux server over ssh and rolls back a version that doesn't answer. It has been tried only against a stand-in for a server.
- On the web: `native js` blocks, file pickers, pull to refresh and offline use.

**Phase 3:**
- Android (12 and 13 December): a native runtime in Kotlin and Jetpack Compose reads the app's screens as data (`app.json`), so every app uses the same runtime. `x build android` makes an APK or a store bundle with Gradle; `x run android` installs the app on an emulator or phone and shows edited screens in it at once. The clinic's release APK is 1.3 MB. Tested on an emulator.
- Windows (13 December): `x build windows` makes one `.exe` that opens the app in a window, through the WebView2 runtime that Windows has (driven over COM by `x` itself, with no SDK), with the API inside it or calling a server.
- iOS (17 December): a native runtime in Swift and SwiftUI reads the same `app.json`. `x build ios` writes an Xcode project with a script that builds it and starts it in the simulator, and `x run ios` shows edited screens without a new build. It is written and checked, but it has not been compiled: that needs a Mac, and you chose to go on without testing on one.

**Phase 4 (17 December):**
- Binary syntax trees: a built app now carries its program's syntax trees instead of its source text (no comments or layout; the names and strings stay, so it is not a secret form). The payload is 10 to 21% smaller, and the app no longer lexes or checks the program when it starts. Start time didn't change measurably (about 212 ms for the quiz either way), since those steps took only milliseconds.
- A fine-tuned model: training one needs GPUs and a model to start from, which this PC doesn't have, and X calls no AI service. What could be done here is the data: `x corpus` turns apps that pass `x check` into training records (each top-level block, asked for by the app's outline and the block's first line) in the JSON-lines chat form fine-tuning tools read. The three examples give 138 records, far too few for training: each app an agent writes adds more.
- Native desktop widgets: not built. Desktop apps draw their screens in the system's web view. A native runtime would read `app.json` as the phone runtimes do, a piece of work the size of the Android runtime.
- IoT and edge: the API program is a 6 MB static program with SQLite inside, so an x86-64 Linux box runs it as it is. ARM boards (a Raspberry Pi) need Rust's ARM target, which wasn't downloaded.

**Where it stands.** `x` is about 31,500 lines of Rust. Inside it are the web runtime and admin panel (4,400 lines of JavaScript and CSS), the Android runtime (2,900 lines of Kotlin) and the iOS runtime (6,200 lines of Swift with its icon table). The release binary is 6.7 MB on Windows and 6.0 MB for Linux. The checks:
- Rust's own tests: 27 pass.
- The examples: shop 9 tests, clinic 11 and quiz 11, all pass.
- The 46 planted mistakes are all caught.

**Documentation (17 December).** `README.md` says what X is and how to start. `docs/GUIDE.md` is the guide for people: installing, making an app with an agent (with example prompts), checking, testing and running, building each target, deploying, the settings and the limits. `docs/SPEC.md` (the language, for the agent) and `docs/COMPILER.md` (how `x` is built) are up to date with all of the above.

## Files

- `README.md`: what X is and how to start. `docs/GUIDE.md`: the guide for people. `docs/SPEC.md`: the language (what `x docs` prints). `docs/COMPILER.md`: how the `x` tool is built.
- `x/`: the `x` tool (Rust). `cargo build --release` in `x/` makes `x/target/release/x.exe`. The runtimes are in `x/src/web/` (web and admin), `x/src/android/` and `x/src/ios/`.
- `examples/shop`, `examples/clinic`, `examples/quiz`: runnable apps with tests. `x test examples/clinic`.
- `samples/quiz/src/*.x`, `samples/trendify/src/*.x`: the hand-written slices.
- `proto/xcheck.py`: the checker. `python proto/xcheck.py samples/quiz`.
- `proto/tests/mutations.py` (planted mistakes) and `proto/tests/spec_example/` (the spec's example).
- `bench/manifest.json`: every counted file and line range. `bench/count_tokens.py` writes `bench/results.md` (per-file counts) and `bench/results.json`.
- `bench/check_prompts.py`: the prompt comparison. `bench/ts-estimate/`: the TypeScript estimate.
- `blind-test/`: what the blind agents wrote. `bench/blind_eval.py` checks and counts it.
- `control/`: what the Laravel + Flutter agents wrote; `control/trendify-comments/existing/` is what they were given.
- `bench/briefs/`: the four briefs. `bench/runs.json` lists the agent runs, and `bench/session_usage.py` measures them; it writes `bench/session_results.md` and `bench/session_results.json`.
