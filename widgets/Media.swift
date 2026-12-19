// The Radio and Player widgets. The app writes what is playing into the folder it shares with them, and
// their buttons write back what they want; the app has to be running. They hold no account or secret.

import AppIntents
import SwiftUI
import WidgetKit

/// The folder shared with the app, or nothing in a build without a team signature.
private func shared() -> URL? {
    guard let group = Bundle.main.object(forInfoDictionaryKey: "ZuujisGroup") as? String else {
        return nil
    }
    return FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)
}

struct Track: Decodable {
    let title: String
    let subtitle: String
    let playing: Bool
}

private struct Playing: Decodable {
    let at: Int
    var radio: Track? = nil
    var player: Track? = nil
}

/// The app rewrites the file every minute while it runs.
private let stale = 180

private func read() -> Playing? {
    guard let file = shared()?.appendingPathComponent("playing.json"),
        let data = try? Data(contentsOf: file),
        data.count < 8192,
        let playing = try? JSONDecoder().decode(Playing.self, from: data),
        Int(Date.now.timeIntervalSince1970) - playing.at < stale
    else {
        return nil
    }
    return playing
}

struct MediaButton: AppIntent {
    static let title: LocalizedStringResource = "Control Zuujis playback"
    static let isDiscoverable = false

    @Parameter(title: "App") var app: String
    @Parameter(title: "Action") var action: String

    init() {}

    init(app: String, action: String) {
        self.app = app
        self.action = action
    }

    func perform() async throws -> some IntentResult {
        let command: [String: Any] = [
            "app": app, "action": action, "at": Int(Date.now.timeIntervalSince1970),
        ]
        if let file = shared()?.appendingPathComponent("command.json") {
            try JSONSerialization.data(withJSONObject: command).write(to: file, options: .atomic)
            // The app looks once a second; give it time to act before the widget is drawn again.
            try await Task.sleep(for: .seconds(3))
        }
        return .result()
    }
}

enum MediaApp: String {
    case radio
    case player

    var name: String { self == .radio ? "Zuujis Radio" : "Zuujis Player" }
    var symbol: String { self == .radio ? "antenna.radiowaves.left.and.right" : "music.note" }

    var colors: [Color] {
        self == .radio
            ? [Color(red: 0.45, green: 0.16, blue: 0.40), Color(red: 0.19, green: 0.07, blue: 0.24)]
            : [Color(red: 0.14, green: 0.27, blue: 0.55), Color(red: 0.07, green: 0.09, blue: 0.24)]
    }
}

struct MediaEntry: TimelineEntry {
    let date: Date
    /// The app is running.
    let open: Bool
    let track: Track?
}

struct MediaProvider: TimelineProvider {
    let app: MediaApp

    private var sample: MediaEntry {
        let track =
            app == .radio
            ? Track(title: "Jazz FM", subtitle: "Miles Davis - So What", playing: true)
            : Track(title: "So What", subtitle: "Miles Davis · Kind of Blue", playing: true)
        return MediaEntry(date: .now, open: true, track: track)
    }

    private func current() -> MediaEntry {
        let playing = read()
        let track = app == .radio ? playing?.radio : playing?.player
        return MediaEntry(date: .now, open: playing != nil, track: track)
    }

    func placeholder(in context: Context) -> MediaEntry {
        sample
    }

    func getSnapshot(in context: Context, completion: @escaping @Sendable (MediaEntry) -> Void) {
        completion(context.isPreview ? sample : current())
    }

    func getTimeline(in context: Context, completion: @escaping @Sendable (Timeline<MediaEntry>) -> Void) {
        let entry = current()
        // The app asks for a redraw when the song changes. In case that fails, the widget also looks again
        // by itself. While music plays, macOS does not count these against its daily allowance.
        let wait: TimeInterval = entry.track?.playing == true ? 15 : 2 * 60
        completion(Timeline(entries: [entry], policy: .after(entry.date.addingTimeInterval(wait))))
    }
}

struct MediaFace: View {
    let app: MediaApp
    let entry: MediaEntry

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Label(app.name, systemImage: app.symbol)
                .font(.caption2).fontWeight(.semibold).opacity(0.75).lineLimit(1)
            Spacer(minLength: 0)
            if let track = entry.track {
                Text(track.title).font(.headline).lineLimit(2)
                Text(track.subtitle).font(.caption).opacity(0.8).lineLimit(1)
                HStack(spacing: 18) {
                    if app == .player {
                        button("backward.fill", "prev", "Previous")
                    }
                    button(
                        track.playing ? "pause.fill" : "play.fill", "toggle",
                        track.playing ? "Pause" : "Play")
                    if app == .player {
                        button("forward.fill", "next", "Next")
                    }
                }
                .frame(maxWidth: .infinity)
                .padding(.top, 4)
            } else {
                Text(entry.open ? "Nothing playing" : "Zuujis is closed").font(.headline)
                Text(entry.open ? "Click to choose something" : "Click to open it")
                    .font(.caption).opacity(0.8)
            }
        }
        .foregroundStyle(.white)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    private func button(_ symbol: String, _ action: String, _ label: String) -> some View {
        Button(intent: MediaButton(app: app.rawValue, action: action)) {
            Image(systemName: symbol).font(.title3).frame(width: 30, height: 26)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }
}

@MainActor
private func media(_ app: MediaApp, _ description: String) -> some WidgetConfiguration {
    StaticConfiguration(kind: "com.zuujis.desktop.\(app.rawValue)", provider: MediaProvider(app: app)) { entry in
        MediaFace(app: app, entry: entry)
            .containerBackground(for: .widget) {
                LinearGradient(colors: app.colors, startPoint: .top, endPoint: .bottom)
            }
    }
    .configurationDisplayName(app.name)
    .description(description)
    .supportedFamilies([.systemSmall, .systemMedium])
}

struct RadioWidget: Widget {
    var body: some WidgetConfiguration {
        media(.radio, "The station and song playing in Zuujis Radio.")
    }
}

struct PlayerWidget: Widget {
    var body: some WidgetConfiguration {
        media(.player, "The track playing in Zuujis Player.")
    }
}
