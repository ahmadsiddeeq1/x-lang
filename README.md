# X

X is a programming language for AI agents to write apps in. One X program describes a whole app: its data, API, admin panel, screens and background jobs. The `x` tool checks the program, runs it while you work on it, tests it, and builds it for each place it runs:

| Target | What `x build` makes |
|---|---|
| API | One server program with the database (SQLite, PostgreSQL or MySQL) and file storage handled inside |
| Web | The web app's files for any static host, or served by the API program |
| Admin | An admin panel at `/admin`, served by the API program |
| Android | A native app (Kotlin and Jetpack Compose) as an APK or a Play Store bundle |
| iOS | A native app (Swift and SwiftUI) as an Xcode project, built on a Mac |
| Windows | One `.exe` that opens the app in a window, with its API inside or calling a server |

The agent writes far less code than it would in a usual stack: the same app is about 4 times smaller in X than in Laravel and Flutter. Whole agent sessions came out only 1.6 times cheaper, though, because most of their cost was the agent's thinking ([REPORT.md](REPORT.md) has the numbers). People read and review X with `x show`, which prints any part of the app with what X adds to it.

```
model Product
  name text ..100
  price num 0..
  stock int = 0
  photo image?
  out id name price stock photo.url

api /api
  get products(search text ..50?) public
    Product.where(name.contains(search) if search).order(name).page

screen Products route "/"
  state search = ""
  items = paged get products(search)
  col
    input search hint "Search"
    list items as p expand
      row pad 12 -> go "/product/{p.id}"
        image p.photo_url size(56)
        col expand
          text p.name bold
          text "{p.price} IQD" muted
```

## Start here

1. Build `x` (it is one Rust program): install Rust from rustup.rs, then run `cargo build --release` in `x/`. Put `x/target/release` on your PATH.
2. Make an app: `x new shop` asks a few questions and sets the folder up for an AI agent.
3. Open the folder in Claude Code and describe the app you want. The agent reads `x docs`, writes `src/*.x`, and a hook runs `x check` after each edit.
4. Try it: `x test` runs the tests, `x run` serves it on http://localhost:8080.

[docs/GUIDE.md](docs/GUIDE.md) walks through all of this, with prompts for the agent and how to test each target.

## Documentation

- [docs/GUIDE.md](docs/GUIDE.md): the guide for people: installing, making apps with an agent, running, testing, building every target, deploying, settings and limits.
- [docs/SPEC.md](docs/SPEC.md): the language itself, written for the agent (what `x docs` prints).
- [docs/COMPILER.md](docs/COMPILER.md): how `x` is built, for anyone changing it.
- [REPORT.md](REPORT.md): why X exists, what it saves, and the history of each phase.

## What's in this folder

- `x/`: the `x` tool (Rust). The runtimes for the web, Android and iOS are inside it.
- `examples/`: three runnable apps with tests: a shop, a clinic and a quiz.
- `docs/`: the guide, the language spec and the compiler notes.
- `bench/`, `samples/`, `blind-test/`, `control/`, `proto/`: Phase 0's measurements and prototype checker.

X calls no AI service: an agent writes the app, and the finished app needs no AI to run.
