// Redraws the widgets as soon as what is playing changes. macOS refuses this request from the app's own
// process but takes it from this helper, a second background app with the same identifier.
// Arguments: the app group, and the app's process id, so that the helper quits with the app.

import AppKit
import WidgetKit

/// What the file says, without the time it was written.
func said(_ file: URL) -> NSDictionary? {
    guard let data = try? Data(contentsOf: file),
          var all = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
    else {
        return nil
    }
    all["at"] = nil
    return all as NSDictionary
}

let arguments = CommandLine.arguments
guard arguments.count == 3,
      let parent = pid_t(arguments[2]),
      let folder = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: arguments[1])
else {
    exit(2)
}
let file = folder.appendingPathComponent("playing.json")

let application = NSApplication.shared
application.setActivationPolicy(.prohibited)

var last: NSDictionary?
let timer = DispatchSource.makeTimerSource(queue: .main)
timer.schedule(deadline: .now(), repeating: 0.5)
timer.setEventHandler {
    let now = said(file)
    if let now, now != last {
        last = now
        WidgetCenter.shared.reloadAllTimelines()
    }
    // Signal 0 only asks whether the app is still there.
    if kill(parent, 0) != 0 {
        // Time for the last request to leave.
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { exit(0) }
    }
}
timer.resume()
application.run()
