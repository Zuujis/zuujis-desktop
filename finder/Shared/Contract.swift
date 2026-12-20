import Foundation

enum Fault: String, Error {
    case invalid, forbidden, paused, unauthorized, exists, changed, not_found, unsupported, too_large
    case unavailable, rate_limited, expired, cancelled, invalid_grant, busy, usage, invalidPage
}

func check(_ condition: Bool, _ failure: Fault = .invalid) throws {
    guard condition else { throw failure }
}

func nameOK(_ name: String) -> Bool {
    !name.isEmpty && name != "." && name != ".." && name.utf8.count <= 255
        && !name.contains("/") && !name.contains(":") && name.rangeOfCharacter(from: .controlCharacters) == nil
}

func validPath(_ path: String) -> Bool {
    guard !path.isEmpty else { return true }
    let bare = path.hasSuffix("/") ? path.dropLast() : path[...]
    return !bare.isEmpty && path.utf8.count <= 1024 && bare.split(separator: "/", omittingEmptySubsequences: false).allSatisfy { nameOK(String($0)) }
}

func parent(_ path: String) -> String {
    let bare = path.hasSuffix("/") ? path.dropLast() : path[...]
    return bare.lastIndex(of: "/").map { String(bare[...$0]) } ?? ""
}

struct Remote: Codable, Equatable {
    let path: String
    let name: String
    let kind: String
    var size: Int64?
    var modified: String?
    var version: String?

    var folder: Bool { kind == "folder" }

    func validate() throws {
        try check(validPath(path) && nameOK(name))
        try check(path == parent(path) + name + (folder ? "/" : ""))
        try check(folder || (kind == "file" && version?.isEmpty == false && (size ?? -1) >= 0))
    }

    static func directory(_ path: String, _ name: String) -> Self {
        Self(path: path, name: name, kind: "folder")
    }
}

struct Connection: Codable {
    struct Capabilities: Codable {
        let write: Bool
        let upload_in_parts: Bool
    }
    let id: String
    let name: String
    let can: Capabilities
    let folders: [String]?

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        can = try c.decode(Capabilities.self, forKey: .can)
        try check(c.contains(.folders))
        folders = try c.decodeIfPresent([String].self, forKey: .folders)
        try check(nameOK(name) && !id.isEmpty && id != "." && id != "..")
        try check(folders?.allSatisfy { validPath($0) && $0.hasSuffix("/") } ?? true)
    }

    // A whole storage is `"folders": null`. Keep the key, so that the saved catalog reads back.
    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(name, forKey: .name)
        try c.encode(can, forKey: .can)
        try c.encode(folders, forKey: .folders)
    }

    private enum CodingKeys: String, CodingKey {
        case id, name, can, folders
    }

    func permits(_ path: String) -> Bool {
        validPath(path) && (folders?.contains { path.utf8.starts(with: $0.utf8) } ?? true)
    }

    // Show only the ancestors necessary to navigate to a selected folder.
    func virtualChildren(_ path: String) throws -> [Remote] {
        let suffixes = (folders ?? []).filter { $0.utf8.starts(with: path.utf8) }.compactMap {
            String(decoding: $0.utf8.dropFirst(path.utf8.count), as: UTF8.self).split(separator: "/").first.map(String.init)
        }
        try check(!suffixes.isEmpty || path.isEmpty, .not_found)
        return Set(suffixes).sorted().map { .directory(path + $0 + "/", $0) }
    }

    func mutable(_ path: String) -> Bool {
        can.write && !path.isEmpty && permits(path) && !(folders ?? []).contains { $0.utf8.starts(with: path.utf8) && path.hasSuffix("/") }
    }
}

struct Connections: Codable { let connections: [Connection] }
struct Page: Codable {
    let items: [Remote]
    let cursor: String?
}
struct Signed: Codable {
    let method: String
    let url: URL
    let headers: [String: String]
    let expires_at: String
}
struct Step: Decodable { let request: Signed }
struct Download: Decodable {
    let item: Remote
    let request: Signed
}
struct Upload: Decodable {
    let upload: String
    let part_size: Int64
    let parts: Int
}
struct Part: Decodable {
    let number: Int
    let size: Int64
    let request: Signed
}
struct Parts: Decodable { let parts: [Part] }
struct Batch: Decodable { let next: String? }

func segment(_ s: String) throws -> String {
    try check(!s.isEmpty && s != "." && s != "..")
    guard let encoded = s.addingPercentEncoding(withAllowedCharacters: .alphanumerics) else { throw Fault.invalid }
    return encoded
}

func timestamp(_ s: String) -> Date? {
    let parser = ISO8601DateFormatter()
    if let value = parser.date(from: s) { return value }
    parser.formatOptions.insert(.withFractionalSeconds)
    return parser.date(from: s)
}
