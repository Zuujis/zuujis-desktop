import FileProvider

var failures = 0

func expect(_ condition: Bool, _ what: String = "", line: Int = #line) {
    if !condition {
        failures += 1
        print("FAIL line \(line) \(what)")
    }
}

func expectFault(_ fault: Fault, line: Int = #line, _ work: () throws -> Void) {
    do {
        try work()
        expect(false, "expected \(fault)", line: line)
    } catch {
        expect(error as? Fault == fault, "expected \(fault), got \(error)", line: line)
    }
}

func decode<T: Decodable>(_ text: String) throws -> T {
    try JSONDecoder().decode(T.self, from: Data(text.utf8))
}

// The examples of docs/api/storage.md and signin.md in zuujis-libs.
let beach = #"{"path":"Photos/beach.jpg","name":"beach.jpg","kind":"file","size":482113,"modified":"2026-12-01T09:30:00Z","version":"v-example-1"}"#
let whole = #"{"id":"c1","name":"Holiday photos","can":{"write":true,"upload_in_parts":true},"folders":null}"#
let picked = #"{"id":"c2","name":"Work","can":{"write":true,"upload_in_parts":true},"folders":["Projects/Site/"]}"#

func signed(_ method: String, _ url: String = "https://storage.example/bucket/x?signature=example", headers: String = "{}") -> String {
    let expires = ISO8601DateFormatter().string(from: Date().addingTimeInterval(300))
    return #"{"method":"\#(method)","url":"\#(url)","headers":\#(headers),"expires_at":"\#(expires)"}"#
}

func file(_ path: String, _ size: Int, _ version: String = "v1") -> String {
    let name = path.split(separator: "/").last.map(String.init) ?? path
    return #"{"path":"\#(path)","name":"\#(name)","kind":"file","size":\#(size),"version":"\#(version)"}"#
}

let scratch = files.temporaryDirectory.appendingPathComponent("zuujis-finder-tests-" + UUID().uuidString)

func storage(_ fake: Fake, _ connection: String = whole) throws -> Storage {
    let api = API(transport: fake, access: { $0 == nil ? "zat_example" : "zat_second" })
    return try Storage(api: api, connection: decode(connection), cache: scratch.appendingPathComponent(UUID().uuidString))
}

func source(_ text: String) throws -> URL {
    let url = scratch.appendingPathComponent(UUID().uuidString)
    try Data(text.utf8).write(to: url)
    return url
}

func names() throws {
    for good in ["beach.jpg", "a b", "é", ".hidden"] { expect(nameOK(good), good) }
    for bad in ["", ".", "..", "a/b", "a:b", "a\nb", "a\u{0}", String(repeating: "a", count: 256)] { expect(!nameOK(bad), bad.debugDescription) }
    for good in ["", "Photos/", "Photos/2026/beach.jpg"] { expect(validPath(good), good) }
    for bad in ["/", "/a", "a//b", "../a", "a/../b", "a/./b", String(repeating: "a/", count: 600)] { expect(!validPath(bad), bad) }
    expect(parent("Photos/2026/beach.jpg") == "Photos/2026/")
    expect(parent("Photos/") == "")
    let good: Remote = try decode(beach)
    try good.validate()
    let wrong: Remote = try decode(beach.replacingOccurrences(of: #""name":"beach.jpg""#, with: #""name":"other.jpg""#))
    expectFault(.invalid) { try wrong.validate() }
    let unversioned: Remote = try decode(#"{"path":"a","name":"a","kind":"file","size":1}"#)
    expectFault(.invalid) { try unversioned.validate() }
    let id = DomainID(UUID(), "c/+=1")
    expect(try DomainID(id.raw).connection == "c/+=1")
    expectFault(.not_found) { _ = try DomainID("nonsense") }
}

func connections() throws {
    let list: Connections = try decode(#"{"connections":[\#(whole),\#(picked)]}"#)
    // The saved catalog must read back, with a whole storage and with picked folders.
    let again = try JSONDecoder().decode(Connections.self, from: JSONEncoder().encode(list))
    expect(again.connections.count == 2 && again.connections[0].folders == nil && again.connections[1].folders == ["Projects/Site/"])
    let all = again.connections[0]
    expect(all.permits("anything/here") && all.mutable("a") && !all.mutable(""))
    let some = again.connections[1]
    expect(some.permits("Projects/Site/a") && !some.permits("Projects/other") && !some.permits("Projects/"))
    expect(!some.mutable("Projects/Site/") && !some.mutable("Projects/") && some.mutable("Projects/Site/a") && some.mutable("Projects/Site/sub/"))
    expect(try some.virtualChildren("").map(\.path) == ["Projects/"])
    expect(try some.virtualChildren("Projects/").map(\.path) == ["Projects/Site/"])
    expectFault(.not_found) { _ = try some.virtualChildren("Other/") }
    expectFault(.invalid) { let _: Connection = try decode(#"{"id":"c","name":"x","can":{"write":true,"upload_in_parts":true}}"#) }
}

func paging() throws {
    let other = beach.replacingOccurrences(of: "Photos/", with: "Elsewhere/")
    let fake = Fake([.json(#"{"items":[\#(beach),\#(other)],"cursor":"n1"}"#), .json(#"{"items":[],"cursor":"n1"}"#)])
    let s = try storage(fake)
    let first = try s.page("Photos/", nil)
    expect(first.items.map(\.path) == ["Photos/beach.jpg"] && first.cursor == "n1")
    expectFault(.invalidPage) { _ = try s.page("Photos/", "n1") }
    expect(fake.sent[0].url.host == "zuujis.com" && fake.sent[0].url.path == "/api/v1/storage/connections/c1/items")
    expect(fake.sent[0].headers["Authorization"] == "Bearer zat_example")
    // Above a picked folder nothing is asked of the server.
    let none = Fake()
    expect(try storage(none, picked).page("", nil).items.map(\.path) == ["Projects/"])
    expect(none.sent.isEmpty)
    expect(timestamp("2026-12-01T09:30:00Z") != nil && timestamp("2026-12-01T09:30:00.123Z") != nil)
}

func apiAndSteps() throws {
    let fake = Fake([.error(401, "unauthorized"), .json(beach)])
    let item = try storage(fake).item("Photos/beach.jpg")
    expect(item.version == "v-example-1")
    expect(fake.sent.map { $0.headers["Authorization"] } == ["Bearer zat_example", "Bearer zat_second"])
    for (status, code, fault) in [(403, "paused", Fault.paused), (404, "not_found", .not_found), (500, "???", .unavailable)] {
        let failing = try storage(Fake([.error(status, code)]))
        expectFault(fault) { _ = try failing.item("a") }
    }
    let none = Fake()
    let s = try storage(none)
    let auth: Signed = try decode(signed("GET", headers: #"{"Authorization":"x"}"#))
    expectFault(.invalid) { _ = try s.api.step(auth, method: "GET") }
    let plain: Signed = try decode(signed("GET", "http://storage.example/x"))
    expectFault(.invalid) { _ = try s.api.step(plain, method: "GET") }
    let old: Signed = try decode(#"{"method":"GET","url":"https://storage.example/x","headers":{},"expires_at":"2026-01-01T00:00:00Z"}"#)
    expectFault(.expired) { _ = try s.api.step(old, method: "GET") }
    expect(none.sent.isEmpty, "a refused step is never sent")
    let step: Signed = try decode(signed("PUT", headers: #"{"If-None-Match":"*"}"#))
    let storageFake = Fake([.init()])
    _ = try storage(storageFake).api.step(step, method: "PUT", upload: source("x"))
    expect(storageFake.sent[0].headers["Authorization"] == nil && storageFake.sent[0].headers["If-None-Match"] == "*")
}

func uploadsAndConflicts() throws {
    let step = #"{"request":\#(signed("PUT"))}"#
    let fine = Fake([.json(step), .init(), .json(file("a.txt", 2))])
    let item = try storage(fine).upload("a.txt", source: source("hi"), replaces: nil)
    expect(item.version == "v1" && fine.sent[0].body["replaces"] is NSNull && fine.sent[1].upload == Data("hi".utf8))

    let taken = try storage(Fake([.json(step), .init(status: 412)]))
    expectFault(.exists) { _ = try taken.upload("a.txt", source: source("hi"), replaces: nil) }

    let changed = try storage(Fake([.error(409, "changed")]))
    expectFault(.changed) { _ = try changed.saveBoth("n/a.txt", source: source("hi"), version: "v0", failOnConflict: true) }

    // Saving over a file that changed elsewhere keeps both.
    let both = Fake([.error(409, "changed"), .json(step), .init()])
    let s = try storage(both)
    _ = try? s.saveBoth("n/a.txt", source: source("hi"), version: "v0", failOnConflict: false)
    let copy = both.sent[1].body["path"] as? String ?? ""
    expect(copy.hasPrefix("n/a (conflict ") && copy.hasSuffix(").txt") && both.sent[1].body["replaces"] is NSNull, copy)
}

func batches() throws {
    let fake = Fake([.json(#"{"deleted":200,"next":"d1"}"#), .error(502, "unavailable")])
    let s = try storage(fake)
    expectFault(.unavailable) { try s.batch("Old/", to: nil, version: nil, recursive: true) }
    // A retry goes on from where it stopped.
    fake.answers = [.json(#"{"deleted":3,"next":null}"#)]
    try s.batch("Old/", to: nil, version: nil, recursive: true)
    expect(fake.sent.last?.body["next"] as? String == "d1" && fake.sent.last?.body["recursive"] as? Bool == true)
    expectFault(.changed) { try s.batch("a", to: nil, version: nil) }
    expectFault(.invalid) { try s.batch("A/", to: "A/B/", version: nil) }
    let limited = try storage(Fake(), picked)
    expectFault(.forbidden) { try limited.batch("Projects/Site/", to: nil, version: nil, recursive: true) }
}

func parts() throws {
    func part(_ number: Int, _ size: Int) -> Answer {
        .json(#"{"parts":[{"number":\#(number),"size":\#(size),"request":\#(signed("PUT"))}]}"#)
    }
    let start = Answer.json(#"{"upload":"u1","part_size":4,"parts":3,"expires_at":"2026-12-08T09:30:00Z"}"#)
    let fake = Fake([start, part(1, 4), .init(), part(2, 4), .init(status: 500)])
    let s = try storage(fake)
    let data = try source("abcdefghij")
    let body: [String: Any] = ["path": "big", "size": 10, "replaces": NSNull()]
    expectFault(.unavailable) { _ = try s.multipart("big", data, 10, body) }
    // Resume: ask what arrived and send only the rest.
    let status = #"{"upload":"u1","path":"big","size":10,"part_size":4,"parts":3,"received":[1],"expires_at":"2026-12-08T09:30:00Z"}"#
    fake.answers = [.json(status), part(2, 4), .init(), part(3, 2), .init(), .json(file("big", 10))]
    fake.sent = []
    _ = try s.multipart("big", data, 10, body)
    expect(fake.sent.compactMap(\.upload) == [Data("efgh".utf8), Data("ij".utf8)])
    expect(fake.sent.last?.url.path.hasSuffix("/uploads/u1/finish") == true)
}

func downloads() throws {
    let answer = Answer.json(#"{"item":\#(file("a", 6)),"request":\#(signed("GET"))}"#)
    let fake = Fake([answer, .init(body: Data("abcdef".utf8))])
    let s = try storage(fake)
    let out = scratch.appendingPathComponent(UUID().uuidString)
    _ = try s.download("a", version: Data("v1".utf8), output: out)
    expect(try Data(contentsOf: out) == Data("abcdef".utf8) && fake.sent[1].headers["Range"] == nil)

    let stale = try storage(Fake([answer]))
    expectFault(.changed) { _ = try stale.download("a", version: Data("v0".utf8), output: out) }

    // A partial file is continued with a range.
    let key = digest(try JSONEncoder().encode(["a", "v1"]))
    let next = Fake([answer, .init(status: 206, body: Data("def".utf8), headers: ["Content-Range": "bytes 3-5/6"])])
    let resumed = try storage(next)
    try Data("abc".utf8).write(to: resumed.cache.appendingPathComponent(key + ".partial"))
    let second = scratch.appendingPathComponent(UUID().uuidString)
    _ = try resumed.download("a", version: nil, output: second)
    expect(try Data(contentsOf: second) == Data("abcdef".utf8) && next.sent[1].headers["Range"] == "bytes=3-5")
}

func refresh() throws {
    func pair(_ access: String, _ scope: String = "storage:read storage:write") -> String {
        #"{"access_token":"\#(access)","token_type":"Bearer","expires_in":900,"refresh_token":"zrt_\#(access)","scope":"\#(scope)"}"#
    }
    let login = try Login(Data(pair("one").utf8))
    var saved: [Login] = []
    let idle = Fake()
    expect(try fresh(login, rejected: nil, transport: idle, save: { saved.append($0) }).tokens.access_token == "one")
    expect(idle.sent.isEmpty && saved.isEmpty)
    let fake = Fake([.json(pair("two"))])
    let next = try fresh(login, rejected: "one", transport: fake, save: { saved.append($0) })
    expect(next.tokens.access_token == "two" && saved.count == 1 && next.generation == login.generation)
    expect(fake.sent[0].url.absoluteString == "https://zuujis.com/oauth/token")
    let ended = Fake([.json(#"{"error":"invalid_grant"}"#, 400)])
    expectFault(.invalid_grant) { _ = try fresh(login, rejected: "one", transport: ended, save: { _ in }) }
    // A token that could not be saved is not used.
    expectFault(.unavailable) {
        _ = try fresh(login, rejected: "one", transport: Fake([.json(pair("three"))]), save: { _ in throw Fault.unavailable })
    }
    expectFault(.forbidden) { _ = try Login(Data(pair("four", "storage:read").utf8)) }
}

func items() throws {
    let limited: Connection = try decode(picked)
    let root = Item(.directory("Projects/", "Projects"), limited)
    expect(root.capabilities == [.allowsReading, .allowsContentEnumerating])
    expect(Item(.directory("Projects/Site/", "Site"), limited).capabilities.contains(.allowsAddingSubItems))
    expect(try remotePath(identifier("Projects/Site/")) == "Projects/Site/")
    expect(try remotePath(.rootContainer) == "")
    expectFault(.not_found) { _ = try remotePath(NSFileProviderItemIdentifier("path:../x")) }
    expect((mapped(Fault.unauthorized) as NSError).code == NSFileProviderError.notAuthenticated.rawValue)
    expect((mapped(Fault.changed) as NSError).domain == NSFileProviderErrorDomain)
}

@main
struct Tests {
    static func main() throws {
        try files.createDirectory(at: scratch, withIntermediateDirectories: true)
        defer { try? files.removeItem(at: scratch) }
        let all: [(String, () throws -> Void)] = [
            ("names", names), ("connections", connections), ("paging", paging), ("api and signed steps", apiAndSteps),
            ("uploads and conflicts", uploadsAndConflicts), ("batches", batches), ("parts", parts), ("downloads", downloads),
            ("refresh", refresh), ("finder items", items)
        ]
        for (name, test) in all {
            let before = failures
            do {
                try test()
            } catch {
                failures += 1
                print("FAIL \(name): threw \(error)")
            }
            print((failures == before ? "ok   " : "FAIL ") + name)
        }
        if failures > 0 {
            try? files.removeItem(at: scratch)
            exit(1)
        }
    }
}
