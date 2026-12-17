// The X app runtime for iOS: the app's start. Every X app uses this same file; the app itself is app.json in the
// app's bundle, written by `x build ios`.
import SwiftUI

@main
struct XMain: App {
    init() {
        guard let url = Bundle.main.url(forResource: "app", withExtension: "json"),
              let text = try? String(contentsOf: url, encoding: .utf8) else {
            fatalError("x: app.json isn't in the app")
        }
        Gil.lock()
        A.load(text)
        Rt.start()
        Gil.unlock()
    }

    var body: some Scene {
        WindowGroup {
            XRoot()
        }
    }
}
