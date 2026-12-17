# The X guide

This guide is for people: how to install `x`, have an AI agent make an app in X, run and test it, build it for each platform, and put it on a server. The language itself is in [SPEC.md](SPEC.md), which `x docs` prints; agents read that. How `x` works inside is in [COMPILER.md](COMPILER.md).

## Contents

1. [What X is](#what-x-is)
2. [Install x](#install-x)
3. [Make an app with an agent](#make-an-app-with-an-agent)
4. [Check, test and run](#check-test-and-run)
5. [The language in brief](#the-language-in-brief)
6. [Data, files, time and settings](#data-files-time-and-settings)
7. [Build for each platform](#build-for-each-platform)
8. [Put it on a server](#put-it-on-a-server)
9. [Reference](#reference)
10. [What X doesn't do yet](#what-x-doesnt-do-yet)

## What X is

X is a language for AI agents to write apps in, and `x` is the one tool that does everything with it. An app is a folder with `src/*.x` files, read as one program. The program says what the app has, and X supplies the usual work around it:

- **Data**: `model` blocks become database tables, with relations, indexes, validation and file fields. X creates missing tables and columns at start.
- **API**: `api` blocks become HTTP endpoints with a JSON envelope, typed and validated params, sign-in with bearer tokens, rate limits and paging.
- **Admin panel**: an `admin` block becomes a full panel at `/admin`: lists with search, filters and bulk actions, forms with sections and conditions, uploads, sign-in for admins.
- **Screens**: `screen`, `sheet` and `component` blocks become the web app, the Android app and the iOS app, from the same code.
- **Jobs**: `job` and `every` blocks run in the background, with retries and schedules.
- **Tests**: `test` blocks call the endpoints through the real request path, on a fresh database each.

An agent writes the program; people read it, mostly through `x show`, which prints any model, endpoint or screen with what X adds to it and where it is used. Finished apps call no AI service.

## Install x

`x` is one Rust program with no other parts to install. There are no downloads yet, so build it:

1. Install Rust with rustup (https://rustup.rs). On Windows, rustup also offers the Visual Studio build tools that Rust needs: take them.
2. In the `x` folder of this repository:
   ```
   cargo build --release
   ```
   This takes a few minutes and makes `x/target/release/x.exe` on Windows, `x/target/release/x` elsewhere (about 6.7 MB).
3. Put that folder on your PATH, or copy `x` into a folder that is. Then `x version` prints the version.

What each target needs on your machine:

| To do this | You need |
|---|---|
| Write, check, test, run the API and the web app, build the API program, the web files and the admin panel | Only `x` |
| Build or run the Android app | Android Studio (it brings the Android SDK, a JDK and Gradle), and an emulator or a phone with USB debugging on |
| Build the iOS app | A Mac with Xcode 15 or later |
| Build or run the Windows app | Windows 10 or 11 with the WebView2 runtime (Windows 11 has it; Windows 10 gets it with Edge updates) |
| Build the API program for Linux, or deploy to a Linux server | The Linux build of `x` (next section) |
| Deploy | A Linux server you can reach with `ssh` and a key |

**The Linux build of `x`.** `x build api --os linux` and `x deploy` start from a Linux build of `x`, called `x-linux-x64`, next to `x`. On Linux, your own build is that program: copy `x` to `x-linux-x64`. On Windows, `x/tools/build-linux.ps1` builds it: it needs Rust's Linux target (`rustup target add x86_64-unknown-linux-musl`) and zig (https://ziglang.org/download/) on the PATH, or `$env:ZIG` set to `zig.exe`. Build it again after changing `x`.

## Make an app with an agent

### 1. Make the folder

```
x new clinic
```

In a terminal, `x new` asks what the app needs:

- which targets: `api`, `web`, `android`, `ios`, `windows`, `admin`;
- how people sign in: by phone, by email, or not at all;
- for phone sign-in, the country (`IQ`, `US`...), which decides how numbers are read;
- which database: SQLite (a file, no setup), PostgreSQL or MySQL.

At the end it prints the same choices as one command, such as `x new clinic --targets api,web,admin --auth phone --region IQ --db sqlite`, which you can give it next time. An agent or a script runs it that way too: without a terminal, `x new` never asks, and a missing choice stops it with one line that lists the options. `x new -n` takes the defaults: an API with email sign-in on SQLite.

The new folder has:

- `src/app.x`: the app, sign-in and a `Note` model that belongs to its user, with its API (and a screen and an admin panel when you chose those targets);
- `src/tests.x`: tests for it, which pass;
- `CLAUDE.md`: tells the agent that this app is X, to read `x docs` first and to run `x check` after every edit;
- `.claude/settings.json`: a hook that runs `x check` after each edit to a `.x` file and shows the agent what is wrong;
- `.mcp.json`: starts `x mcp`, which gives the agent `check`, `test`, `outline`, `docs` and `build` as tools;
- `.gitignore`.

`x new` never overwrites an app. Without a name it sets up the folder you are in.

### 2. Describe the app to the agent

Open the folder in Claude Code (in a terminal, `claude` inside the folder) and say what the app is for, who uses it, and what each kind of user can do. The agent doesn't need to know X: `CLAUDE.md` sends it to `x docs`, and the hook corrects it. A first prompt can look like this:

> Read `x docs`. This is a clinic booking app for Iraq, in Arabic. Patients sign up with their phone number, see doctors by specialty, see a doctor's free slots for the next two weeks and book one; they can cancel up to two hours before. Staff use the admin panel to add doctors and their weekly hours, and to see and cancel bookings. Every night, send nothing, but mark the appointments that nobody came to as no-shows. Write tests for booking, double booking, cancelling and the no-show job. Run `x check` and `x test` until both pass.

What helps:

- Say who the users are, what each can do, and the rules that matter (limits, who can see what, what happens on a clash).
- Name the language and country (`locale ar`, `region IQ`) when they matter: right-to-left layout, phone numbers and dates follow them.
- Ask for tests of the rules you care about, and for `x check` and `x test` to pass.
- For a change later, say what should change, not how: "Patients can rate a doctor once after a visit; show the average on the doctor's page."

The agent works in small steps: it edits a file, the hook runs `x check`, and any problem (`src/app.x:12: E203 Order has no field 'stauts' (did you mean 'status'?)`) goes straight back to it.

### 3. Review what it wrote

- `x show` prints the app at a glance: models, endpoints, screens, jobs.
- `x show Appointment` (any name) prints that block as written, what X adds to it (columns, relations pointing at it, who may call an endpoint) and where it is used.
- `x outline` prints only names and signatures: the whole app on one screen.
- `x check` prints every problem, one line each; nothing means none.

## Check, test and run

### x check

`x check` reads the program and reports every problem with its file, line, a code and usually a "did you mean". Errors (codes starting with E) stop `x run`, `x test` and `x build`; warnings (W) don't. `x check --json` prints the same as JSON.

### x test

```
x test               # every test
x test booking       # tests whose name contains "booking"
```

Each `test` block runs on a fresh database in memory. A call like `post appointments(slot: s)` goes through the real request path, so it checks sign-in, validation and the reply as a client would see them. `me = u` acts as user `u`. Jobs that a request queues run before the test goes on. A failed `expect` prints both sides.

To run the tests on PostgreSQL or MySQL, set `X_TEST_DB` to a database made for tests: X drops every table in it first.

```
X_TEST_DB=postgres://user:password@localhost/clinic_test x test
```

### x run

```
x run
```

`x run` serves the app on http://localhost:8080 (`--port 3000` or `PORT` for another port): the API, the web app when the app targets web, and the admin panel. It watches `src/*.x`: an edit that passes `x check` is served at once, the database gets any new tables or columns, and open pages reload themselves. An edit with errors keeps the last good version running, and the page shows the problems on top until they're fixed.

To see the app:

- **Web**: open http://localhost:8080 in a browser.
- **API**: call it with any HTTP client. Replies use the envelope `{success, message, data, meta}`, or `{success: false, code, message, errors}` for errors:
  ```
  curl http://localhost:8080/api/v1/doctors
  ```
- **Admin panel**: make an admin, then open http://localhost:8080/admin and sign in.
  ```
  x admin 07701234567
  ```
  `x admin` makes that user an admin, creating the user if needed, and prints a new password for a new user (`--password` sets one; `--set field=value` fills other required fields).
- **Android**: `x run android` (see below) installs the app on the emulator or phone and points it at this server.
- **Windows**: `x run windows` opens the app in its own window on this server, with the developer tools on F12.

The data is in `<app>.db` in the app folder, or the server database (next section). Uploaded files are in `storage/` beside it.

## The language in brief

The agent learns X from `x docs`; this is enough to read what it writes. `x docs <topic>` prints one part: `files app config types enum model queries code api auth jobs admin ui messages test native cli example`.

```
app clinic
  targets api web android admin
  locale ar                     # Arabic: right-to-left screens and messages
  region IQ                     # how phone numbers are read
  timezone Asia/Baghdad

auth
  user User
  login phone password
  token 90d
  admin role == staff

model Doctor
  name text 2..80
  specialty Specialty
  photo image?
  is_active bool = true
  slots [Slot]
  out id name specialty photo.url

enum Specialty
  general "عام"
  dental "أسنان"

api /api/v1
  get doctors(specialty Specialty?) public
    Doctor.where(is_active).filter(specialty).order(name).page

  post appointments(slot Slot)
    check slot.free else fail slot_taken 409
    return Appointment.create(slot, patient: me) status 201

every day 03:00
  Appointment.where(slot.starts_at < now and status == booked).update(status: no_show)

test "a taken slot can't be booked twice"
  ...
```

- **Blocks** start at the left edge; their contents are indented by 2 spaces. `#` with a space starts a comment.
- **`model`**: one line per field, `name Type [limits] [?] [= default]`. A field of another model's type is a relation; `[Model]` is the other side. X adds `id`, `created_at`, `updated_at`.
- **`api`**: one line per endpoint: method, path, params with their types and limits; the body below. The last expression is the reply's `data`. Endpoints need a signed-in user unless marked `public`.
- **Queries**: `Doctor.where(...)`, `.filter(...)`, `.order(...)`, `.page`. Everything compiles to SQL.
- **`screen`, `sheet`, `component`**: states, data loaded from the API (`get doctors(...)`), and a view: one element per line (`col`, `row`, `list`, `text`, `button`, `input`...), children indented, the tap action after `->`.
- **`admin`**: the panel's resources, with their forms, tables, filters and actions.
- **`job`** and **`every`**: background work, `queue job(args)` to start one.
- **`messages`**: the text of replies and screens in the app's language.
- **`test`**: calls endpoints and checks the replies with `expect`.
- **`extern` and `native`**: ways out to code in other languages (below).

## Data, files, time and settings

**Databases.** An app says `db sqlite`, `db postgres` or `db mysql`, and the same code runs on all three.

- SQLite keeps the data in `<app>.db`.
- PostgreSQL and MySQL take the server's address from `DATABASE_URL` (`postgres://user:password@host:5432/name`, `mysql://user:password@host:3306/name`). Without it, the app runs on SQLite and says so.
- `X_DB` overrides both, as a file name or a URL.

At start X creates missing tables, columns and indexes. It never drops or renames anything; it reports such differences instead.

**Files.** A field or param of type `image` (public) or `file` (private) takes an upload. The upload comes as multipart form data, or as a `data:` URL in JSON (the apps send that).

- X checks a file's size and its real type from its first bytes.
- Files are stored under `storage/` beside the database (`X_STORAGE` moves it).
- A private file's link is signed and expires; `X_KEY` sets the signing key (by default one is made once and kept in the database).
- Set `X_URL` to the app's public address (`https://clinic.example.com`) when links must use it rather than the address each request came in on.

**Time.** Times are stored in UTC and shown in the app's `timezone`, with daylight saving. `every day at 09:00` runs at 09:00 local time all year.

**Settings.** A `config` block holds settings with defaults (`max_questions = 20`); an environment variable with the key in upper case (`MAX_QUESTIONS=30`) overrides one when the app runs.

**Code in other languages.**

- An `extern "python3 helpers/text.py"` block names server functions that a helper program implements, in any language, over JSON lines on its stdin and stdout. X starts it on first use and keeps it running.
- A `native js`, `native kotlin` or `native swift` fn is code for one app platform (sharing a file, reading the phone's battery): the web app, Android or iOS.

## Build for each platform

`x build` puts what it makes in `dist/` and takes the targets as words: `x build api web` makes both. Without a target it builds the API.

### API server

```
x build api                 # dist/<app>-api(.exe), for this system
x build api --os linux      # dist/<app>-api-linux, for any Linux on x86-64
```

The result is one program: a copy of `x` with the app inside, as its syntax trees (the source text doesn't ship). Start it and it serves the API, the web app when the app targets web, and the admin panel. It needs no other files; the database and `storage/` are made beside it. It reads `PORT`, `X_DB` or `DATABASE_URL`, config overrides and the other variables in the reference below. `./clinic-api admin <login>` makes an admin in its data.

### Web

```
x build web --api https://api.example.com
```

`dist/web` holds `index.html`, the runtime and the app's script, for any static host; `--api` is where the API is (by default the same address as the page). Send unknown paths to `index.html` so the app's routes work (`404.html` is a copy, for hosts that serve that). The built app keeps working offline with the data it has already seen. The API program also serves the web app itself, so a separate host is optional.

### Android

```
x run android                              # build, install and start it on the emulator or phone
x build android --api https://api.example.com           # dist/<app>-debug.apk
x build android --api https://api.example.com --release # dist/<app>.apk, smaller
x build android --api https://api.example.com --bundle  # dist/<app>.aab, for Google Play
```

The app is native (Kotlin and Jetpack Compose) and made from the same screens as the web app.

- **Running it.** Start an emulator in Android Studio (Device Manager), or plug in a phone with USB debugging on, then run `x run android`. It serves the API and installs the app, which reaches this computer's server through `adb`. Edited screens appear in the running app at once, without a new build.
- **Building it.** `x build android` writes a Gradle project to `dist/android` and builds it. It finds the SDK, JDK and Gradle where Android Studio puts them. The first build downloads what it needs and takes a few minutes. Without the SDK or Gradle, it writes the project and says to open it in Android Studio.
- **The address.** Without `--api`, the app calls `http://10.0.2.2:8080`, which is this computer as the emulator sees it.
- **Store builds.** A release build for the store must be signed with your key: set `X_KEYSTORE` to the keystore file and `X_KEYSTORE_PASSWORD`, `X_KEY_ALIAS`, `X_KEY_PASSWORD`. Without them it is signed with the debug key, for testing, and `x` says so.
- **Version, id and icon.** `--version 1.2.0 --code 12` set the version, and `--id com.example.clinic` the app id (by default `dev.x.<app>`). An `icon.png` beside `src/` becomes the launcher icon; without one, the icon is the brand color with a white x.

### iOS

```
x build ios --api https://api.example.com --id com.example.clinic --team ABCDE12345
```

This writes an Xcode project to `dist/ios`: a native app (Swift and SwiftUI, iOS 17 and later) made from the same screens.

- **Building it.** Build it on a Mac with Xcode 15 or later. Copy the folder to the Mac, then in it either run `sh run-simulator.sh` (it builds the app and starts it in the iPhone simulator) or open the `.xcodeproj` and press Run.
- **A phone.** To run it on a phone, choose your team under Signing in Xcode, or pass `--team`.
- **The address.** Without `--api`, the app calls `http://localhost:8080`, which is the Mac itself as the simulator sees it.
- **Live screens.** `x run ios` writes the project for this computer's address on the network and serves the API; edited screens then appear in the app without a new build. On a Mac it also starts the simulator.
- **Icon.** An `icon.png` of 1024 by 1024 pixels beside `src/` becomes the app icon.

The iOS project is new: it has been checked but not yet compiled on a Mac, so the first build may need fixes (send them back to whoever maintains `x`).

### Windows

```
x build windows                                  # dist/<app>.exe, the API inside
x build windows --api https://api.example.com    # the screens only, calling that server
```

The app is one `.exe`, a copy of `x` with the app inside, that opens its screens in a window of its own (in WebView2, the web view Windows has).

- **Its data.** Without `--api`, its API runs inside it, answering only its own window, and its database and files are in `%LOCALAPPDATA%\<app id>`.
- **Running it twice.** A second start brings the open window to the front.
- **Icon.** `icon.png` becomes its icon.
- **An admin.** `<app>.exe admin <login>` makes an admin in its data.
- **Dev.** `x run windows` opens the app's window on the dev server, with the developer tools on F12.

### Admin panel

The admin panel needs no build: the API program serves it at `/admin` (or the path in the `admin` block). Only active users who pass the `admin` rule in `auth` can sign in, and `x admin` (or `<app> admin`) makes one.

## Put it on a server

```
x deploy ssh://root@203.0.113.10
```

`x deploy` runs the tests, builds the API program for Linux, and over one ssh connection:

1. Puts the program in `/srv/<app>` (as root; otherwise `~/<app>`; a `/folder` at the end of the address picks another place), and keeps the previous version.
2. Runs it as a systemd service that restarts it. As root it gets a user of its own; without root, it becomes a user service, or a background process where there is no systemd.
3. Waits for it to answer on `/_x/health`. If the new version doesn't answer, the previous one is put back at once.

To use it:

- **ssh.** ssh must sign in without questions: set up a key, and connect once by hand so the server is known.
- **Settings.** They live in the `env` file in that folder (`PORT`, `DATABASE_URL`, `X_URL`, config values); the database and uploads stay there too.
- **Options.** `--port 8081` sets the port, `--rollback` goes back one version, `--dry-run` prints the script instead of running it, and `--skip-tests` skips the tests.
- **HTTPS.** For a domain with HTTPS, put a proxy such as Caddy in front of the port.

`x deploy` has been tried only against a stand-in for a server so far, so watch its first run on a real one.

## Reference

### Commands

| Command | What it does |
|---|---|
| `x new [name] [--targets ...] [--auth phone\|email\|none] [--region XX] [--db sqlite\|postgres\|mysql] [-n]` | Make an app folder set up for an agent |
| `x check [folder] [--json]` | Every problem, one line each |
| `x test [folder] [filter]` | Run the tests, each on a fresh database |
| `x run [api\|web] [folder] [--port N]` | Serve the app and reload on edits (`api`: only the API; `web`: the screens even when the app doesn't target web) |
| `x run android [folder]` | Also install and start the app on the emulator or phone |
| `x run ios [folder]` | Also write `dist/ios` for this server (and start the simulator on a Mac) |
| `x run windows [folder]` | Also open the app's window |
| `x build [api] [web] [android] [ios] [windows] [folder]` | Build into `dist/`; flags: `--api URL`, `--os linux`, `--id`, `--release`, `--bundle`, `--version`, `--code`, `--team` |
| `x deploy <ssh://user@host[:port][/folder]> [folder]` | Put the API on a Linux server (`--port`, `--rollback`, `--dry-run`, `--skip-tests`) |
| `x admin <email or phone> [folder] [--password p] [--set field=value]` | Make an admin user |
| `x add <target> [folder]` | Add a target to an app with what it needs: for `admin`, an admin rule and a resource for every model; for an app target, a first screen |
| `x show [name] [folder]` | The app at a glance, or one block with what X adds and where it's used |
| `x outline [folder]` | Names and signatures only |
| `x docs [topic]` | The language guide, or one topic |
| `x corpus [folder...] [--out file.jsonl]` | Training data for a model that writes X (below) |
| `x mcp` | `check`, `test`, `outline`, `docs` and `build` as tools for an agent (MCP over stdio) |
| `x version` | The version |

### Environment variables

When an app runs (`x run`, a built program, a deployed server):

| Variable | Meaning |
|---|---|
| `PORT` | The port (default 8080) |
| `X_DB` | The database: a file name or a URL; overrides everything else |
| `DATABASE_URL` | The server database of an app with `db postgres` or `db mysql` |
| `X_STORAGE` | The folder for uploaded files (default: `storage` beside the database) |
| `X_URL` | The app's public address, for links to files |
| `X_KEY` | The key that signs private file links |
| `X_MAX_BODY` | The largest request body, as a size such as `20MB` (default 50MB) |
| `X_HELPER_TIMEOUT` | Seconds a helper call may take (default 30) |
| `X_HELPER_LOG=1` | Log how long each helper call took |
| `X_SQL_LOG=1` | Print every SQL statement with its values |
| A config key in upper case | Overrides that `config` value |

For `x` itself:

| Variable | Meaning |
|---|---|
| `X_TEST_DB` | Run `x test` on this PostgreSQL or MySQL database (all its tables are dropped first) |
| `X_RUNTIMES` | Where `x build --os linux` finds `x-linux-x64` |
| `X_SSH` | The ssh program `x deploy` uses |
| `ANDROID_HOME`, `ANDROID_SDK_ROOT` | The Android SDK |
| `X_JAVA_HOME`, `JAVA_HOME` | The JDK for Gradle (Android Studio's own is tried first) |
| `GRADLE_HOME` | Gradle |
| `X_KEYSTORE`, `X_KEYSTORE_PASSWORD`, `X_KEY_ALIAS`, `X_KEY_PASSWORD` | The key that signs Android release builds |
| `X_RUNTIME_DIR` | For work on `x` itself: read the web runtime from this folder on each request |
| `ZIG` | For `tools/build-linux.ps1`: where `zig.exe` is |

### What x writes

| Path | What |
|---|---|
| `<app>.db`, `storage/` | The SQLite database and uploaded files, in the app folder (beside a built program) |
| `dist/<app>-api`, `dist/<app>-api-linux` | The API program |
| `dist/web/` | The web app's files |
| `dist/<app>-debug.apk`, `dist/<app>.apk`, `dist/<app>.aab` | Android builds; `dist/android/` is the Gradle project |
| `dist/ios/` | The Xcode project and `run-simulator.sh` |
| `dist/<app>.exe` | The Windows app |

### Training data for a model

`x corpus` turns apps into training data for a model that writes X, for fine-tuning elsewhere (X calls no AI service, and the training itself isn't part of X):

```
x corpus examples/shop examples/clinic examples/quiz --out corpus.jsonl
```

Each app that passes `x check` gives one record per top-level block, in the JSON-lines chat form that common fine-tuning tools read:

- the user turn holds the app's outline and the block's first line;
- the answer is the block as written.

The three examples give 138 records. A useful model needs many more apps; every app an agent writes adds its blocks.

## What X doesn't do yet

- **Platforms**: desktop apps for macOS and Linux (only Windows has its window), and a compiled iOS app (the project is written and checked, but no Mac has built it yet).
- **Services**: push notifications and payments. X stays free of outside services.
- **Pickers**: one file per picker.
- **Extern components**: screens that use one show nothing for it, with a warning.
- **The text cursor on iOS**: the editor's `before_cursor` is the whole text there.
- **Builds**: ARM builds for Linux, and macOS builds from another system.
- **Databases**: TLS to PostgreSQL and MySQL (connect on the same machine or through an SSH tunnel). On PostgreSQL, text sorts by the database's collation; SQLite and MySQL compare bytes.
- **The admin panel**: dashboard widgets, charts, export and import, and permissions per resource beyond the admin rule.
- **Regexes**: no look-around (`(?=`, `(?!`, `(?<=`).
- **The web app offline**: it shows what it has seen, but writes need the network.

[COMPILER.md](COMPILER.md) has the full list, with what has been tested where.
