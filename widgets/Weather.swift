// The Weather widget. It asks weather.zuujis.com the same public question the site's own tiles ask,
// and holds no account or secret.
// It shows the weather where this Mac is, rounded to about a kilometre, once the app's
// "Use My Location for Widgets" has been allowed.

import CoreLocation
import SwiftUI
import WidgetKit

private let page = URL(string: "https://weather.zuujis.com/")!

struct Hour: Decodable {
    let time: String
    let temp: String
    let icon: String
}

struct Now: Decodable {
    let temp: String
    let max: String
    let min: String
    let text: String
    /// The site's picture for these conditions, as a path such as `/assets/icons/sun.svg`.
    var icon: String? = nil
    var hours: [Hour]? = nil
}

/// The name of one of the site's pictures, from its path or as it is.
private func picture(_ icon: String?) -> String {
    let file = icon?.split(separator: "/").last ?? ""
    return String(file.prefix(while: { $0 != "." && $0 != "?" }))
}

/// The system symbol that stands for one of the site's pictures.
private func symbol(_ icon: String?) -> String {
    switch picture(icon) {
    case "sun": return "sun.max.fill"
    case "moon": return "moon.stars.fill"
    case "partly-day": return "cloud.sun.fill"
    case "partly-night": return "cloud.moon.fill"
    case "fog": return "cloud.fog.fill"
    case "drizzle": return "cloud.drizzle.fill"
    case "rain": return "cloud.rain.fill"
    case "showers": return "cloud.heavyrain.fill"
    case "snow": return "cloud.snow.fill"
    case "thunder": return "cloud.bolt.rain.fill"
    default: return "cloud.fill"
    }
}

struct Entry: TimelineEntry {
    let date: Date
    let place: String
    let now: Now?
    var located = true
}

/// Where this Mac is, or nothing when the widget may not know.
@MainActor
private final class Locator: NSObject, @preconcurrency CLLocationManagerDelegate {
    private let manager = CLLocationManager()
    private var waiting: CheckedContinuation<CLLocation?, Never>?

    func find() async -> CLLocation? {
        manager.delegate = self
        // A new manager can learn a moment late that it is allowed, so give it up to two seconds.
        for _ in 0..<20 where !manager.isAuthorizedForWidgetUpdates {
            try? await Task.sleep(for: .milliseconds(100))
        }
        guard manager.isAuthorizedForWidgetUpdates else {
            return nil
        }
        manager.desiredAccuracy = kCLLocationAccuracyKilometer
        return await withCheckedContinuation { continuation in
            waiting = continuation
            manager.requestLocation()
            Task {
                try? await Task.sleep(for: .seconds(10))
                finish(manager.location)
            }
        }
    }

    private func finish(_ location: CLLocation?) {
        waiting?.resume(returning: location)
        waiting = nil
    }

    func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
        finish(locations.last)
    }

    func locationManager(_ manager: CLLocationManager, didFailWithError error: any Error) {
        finish(manager.location)
    }
}

private func fetch(_ location: CLLocation) async -> Now? {
    // Two decimal places is about a kilometre, which is enough for the weather.
    let query = String(
        format: "lat=%.2f&lon=%.2f", location.coordinate.latitude, location.coordinate.longitude)
    guard let source = URL(string: "https://weather.zuujis.com/api/now?\(query)") else {
        return nil
    }
    var request = URLRequest(url: source)
    request.timeoutInterval = 10
    guard let (data, response) = try? await URLSession.shared.data(for: request),
        (response as? HTTPURLResponse)?.statusCode == 200,
        data.count < 4096
    else {
        return nil
    }
    return try? JSONDecoder().decode(Now.self, from: data)
}

@MainActor
private func current() async -> Entry {
    guard let location = await Locator().find() else {
        return Entry(date: .now, place: "Weather", now: nil, located: false)
    }
    let marks = try? await CLGeocoder().reverseGeocodeLocation(location)
    let place = marks?.first?.locality ?? "Here"
    return Entry(date: .now, place: place, now: await fetch(location))
}

struct Provider: TimelineProvider {
    private let sample = Now(
        temp: "60°", max: "64°", min: "52°", text: "Partly cloudy", icon: "partly-day",
        hours: [
            Hour(time: "10 am", temp: "61°", icon: "partly-day"),
            Hour(time: "11 am", temp: "62°", icon: "sun"),
            Hour(time: "12 pm", temp: "64°", icon: "sun"),
            Hour(time: "1 pm", temp: "64°", icon: "cloud"),
            Hour(time: "2 pm", temp: "63°", icon: "rain"),
            Hour(time: "3 pm", temp: "61°", icon: "rain"),
        ])

    func placeholder(in context: Context) -> Entry {
        Entry(date: .now, place: "London", now: sample)
    }

    func getSnapshot(in context: Context, completion: @escaping @Sendable (Entry) -> Void) {
        if context.isPreview {
            completion(Entry(date: .now, place: "London", now: sample))
            return
        }
        Task {
            completion(await current())
        }
    }

    func getTimeline(in context: Context, completion: @escaping @Sendable (Timeline<Entry>) -> Void) {
        Task {
            let entry = await current()
            // The system decides when it really runs; this is the earliest time wanted.
            let next = entry.date.addingTimeInterval(entry.now == nil ? 5 * 60 : 30 * 60)
            completion(Timeline(entries: [entry], policy: .after(next)))
        }
    }
}

/// A sky that follows the weather and the time of day, dark enough for white text.
struct Sky: View {
    let date: Date
    let icon: String?

    var body: some View {
        LinearGradient(colors: colors, startPoint: .top, endPoint: .bottom)
    }

    private var colors: [Color] {
        let kind = picture(icon)
        let night =
            kind == "moon" || kind == "partly-night"
            || !(7..<19).contains(Calendar.current.component(.hour, from: date))
        switch kind {
        case "thunder":
            return night ? shade(0x0E0C18, 0x2C2640) : shade(0x2B2840, 0x575270)
        case "rain", "showers", "drizzle":
            return night ? shade(0x0D131C, 0x283546) : shade(0x34475C, 0x60768C)
        case "snow":
            return night ? shade(0x232C40, 0x515F7A) : shade(0x5C7290, 0x8A9FB9)
        case "fog":
            return night ? shade(0x1E222A, 0x454B56) : shade(0x646E79, 0x929BA4)
        case "cloud":
            return night ? shade(0x141A26, 0x37404F) : shade(0x4A5B70, 0x7D8D9F)
        case "partly-day", "partly-night":
            return night ? shade(0x10172B, 0x343C5A) : shade(0x35618F, 0x7896B5)
        default:
            return night ? shade(0x0A1030, 0x363A66) : shade(0x1F5CA8, 0x5C97D0)
        }
    }

    private func shade(_ top: Int, _ bottom: Int) -> [Color] {
        [top, bottom].map { value in
            Color(
                red: Double(value >> 16 & 0xFF) / 255, green: Double(value >> 8 & 0xFF) / 255,
                blue: Double(value & 0xFF) / 255)
        }
    }
}

struct WeatherFace: View {
    let entry: Entry
    let wide: Bool

    var body: some View {
        Group {
            if let now = entry.now {
                if wide {
                    medium(now)
                } else {
                    small(now)
                }
            } else {
                VStack(alignment: .leading, spacing: 6) {
                    Text(entry.place).font(.headline)
                    Text(
                        entry.located
                            ? "Not available right now"
                            : "Choose Use My Location for Widgets in the Zuujis menu"
                    )
                    .font(.caption)
                }
            }
        }
        .foregroundStyle(.white)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    private func small(_ now: Now) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            heading(now)
            Spacer(minLength: 0)
            glyph(now.icon).font(.title3)
            Text(now.text).font(.caption).fontWeight(.medium).lineLimit(1)
            Text("H:\(now.max) L:\(now.min)").font(.caption).fontWeight(.medium)
        }
    }

    private func medium(_ now: Now) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .top) {
                heading(now)
                Spacer(minLength: 8)
                VStack(alignment: .trailing, spacing: 1) {
                    glyph(now.icon).font(.title3)
                    Text(now.text).font(.caption).fontWeight(.medium).lineLimit(1)
                    Text("H:\(now.max) L:\(now.min)").font(.caption).fontWeight(.medium)
                }
            }
            Spacer(minLength: 0)
            HStack(spacing: 0) {
                ForEach(Array((now.hours ?? []).prefix(6).enumerated()), id: \.offset) { _, hour in
                    VStack(spacing: 5) {
                        Text(hour.time.uppercased()).font(.caption2).fontWeight(.semibold).opacity(0.7)
                        glyph(hour.icon).font(.callout).frame(height: 18)
                        Text(hour.temp).font(.callout).fontWeight(.semibold)
                    }
                    .lineLimit(1)
                    .frame(maxWidth: .infinity)
                }
            }
        }
    }

    private func heading(_ now: Now) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 3) {
                Text(entry.place).font(.subheadline).fontWeight(.semibold).lineLimit(1)
                Image(systemName: "location.fill").font(.system(size: 8))
            }
            Text(now.temp).font(.system(size: 40, weight: .light))
        }
    }

    private func glyph(_ icon: String?) -> some View {
        Image(systemName: symbol(icon)).symbolRenderingMode(.multicolor)
    }
}

struct WeatherView: View {
    @Environment(\.widgetFamily) private var family
    let entry: Entry

    var body: some View {
        WeatherFace(entry: entry, wide: family == .systemMedium)
            .containerBackground(for: .widget) {
                Sky(date: entry.date, icon: entry.now?.icon)
            }
            .widgetURL(page)
    }
}

struct WeatherWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "com.zuujis.desktop.weather", provider: Provider()) { entry in
            WeatherView(entry: entry)
        }
        .configurationDisplayName("Zuujis Weather")
        .description("The weather where you are.")
        .supportedFamilies([.systemSmall, .systemMedium])
    }
}

@main
struct ZuujisWidgets: WidgetBundle {
    var body: some Widget {
        WeatherWidget()
        RadioWidget()
        PlayerWidget()
    }
}
