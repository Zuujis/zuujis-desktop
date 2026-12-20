import Foundation
import CryptoKit

struct Storage {
    let api: API
    let connection: Connection
    let base: String
    let cache: URL

    init(api: API, connection: Connection, cache: URL) throws {
        self.api = api
        self.connection = connection
        base = try "connections/" + segment(connection.id) + "/"
        self.cache = cache
        try files.createDirectory(at: cache, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
    }

    func item(_ path: String) throws -> Remote {
        try check(validPath(path))
        if path.isEmpty { return .directory("", connection.name) }
        if !connection.permits(path) {
            _ = try connection.virtualChildren(path)
            guard path.hasSuffix("/"), let name = path.split(separator: "/").last else { throw Fault.not_found }
            return .directory(path, String(name))
        }
        let value: Remote = try api.call(base + "item?" + queryString(["path": path]))
        return try checked(value, path)
    }

    func checked(_ value: Remote, _ path: String) throws -> Remote {
        try value.validate()
        try check(value.path.utf8.elementsEqual(path.utf8) && connection.permits(path))
        return value
    }

    func page(_ folder: String, _ cursor: String?) throws -> Page {
        try check(validPath(folder) && (folder.isEmpty || folder.hasSuffix("/")))
        if !connection.permits(folder) {
            try check(cursor == nil, .invalidPage)
            return try Page(items: connection.virtualChildren(folder), cursor: nil)
        }
        var query = ["folder": folder, "limit": "500"]
        query["cursor"] = cursor
        let page: Page = try api.call(base + "items?" + queryString(query))
        let items = page.items.filter {
            (try? $0.validate()) != nil && parent($0.path).utf8.elementsEqual(folder.utf8) && connection.permits($0.path)
        }
        try check(page.cursor == nil || page.cursor != cursor, .invalidPage)
        return Page(items: items, cursor: page.cursor)
    }

    func child(_ folder: String, _ name: String, directory: Bool) throws -> String {
        try check(nameOK(name) && (folder.isEmpty || folder.hasSuffix("/")))
        let path = folder + name + (directory ? "/" : "")
        try check(connection.permits(folder) && connection.mutable(path), .forbidden)
        return path
    }

    func createFolder(_ path: String) throws -> Remote {
        try check(connection.mutable(path) && path.hasSuffix("/"), .forbidden)
        return try checked(api.call(base + "folders", ["path": path]), path)
    }

    func batch(_ path: String, to target: String?, version: String?, recursive: Bool = false) throws {
        try check(connection.mutable(path), .forbidden)
        let folder = path.hasSuffix("/")
        var body: [String: Any] = [:]
        if let target {
            try check(connection.mutable(target) && target.hasSuffix("/") == folder, .forbidden)
            try check(!folder || !target.utf8.starts(with: path.utf8))
            body["from"] = path
            body["to"] = target
        } else {
            body["path"] = path
            if folder { body["recursive"] = recursive }
        }
        if !folder {
            guard let version, !version.isEmpty else { throw Fault.changed }
            body["version"] = version
        }
        let fingerprint = try JSONSerialization.data(withJSONObject: body, options: .sortedKeys)
        let journal = cache.appendingPathComponent(digest(fingerprint) + ".batch")
        try locked(cache.appendingPathComponent("batch.lock")) {
            if files.fileExists(atPath: journal.path) {
                body["next"] = try String(contentsOf: journal, encoding: .utf8)
            }
            repeat {
                let result: Batch = try api.call(base + (target == nil ? "delete" : "move"), body)
                guard let next = result.next else { break }
                try check(body["next"] as? String != next)
                try privateWrite(Data(next.utf8), to: journal)
                body["next"] = next
            } while true
            if files.fileExists(atPath: journal.path) { try files.removeItem(at: journal) }
        }
    }

    func upload(_ path: String, source: URL, replaces: String?) throws -> Remote {
        try check(connection.mutable(path) && !path.hasSuffix("/"), .forbidden)
        let values = try source.resourceValues(forKeys: [.fileSizeKey, .isRegularFileKey, .isSymbolicLinkKey])
        guard values.isRegularFile == true, values.isSymbolicLink != true, let size = values.fileSize else { throw Fault.unsupported }
        let body: [String: Any] = ["path": path, "size": size, "replaces": replaces as Any? ?? NSNull()]
        if size > 100 * 1024 * 1024 {
            try check(connection.can.upload_in_parts, .unsupported)
            try check(Int64(size) <= 5 << 40, .too_large)
            return try multipart(path, source, Int64(size), body)
        }
        let signed: Step = try api.call(base + "upload", body)
        do {
            _ = try api.step(signed.request, method: "PUT", upload: source)
        } catch Fault.changed where replaces == nil {
            throw Fault.exists
        }
        return try item(path)
    }

    func saveBoth(_ path: String, source: URL, version: String, failOnConflict: Bool) throws -> Remote {
        do {
            return try upload(path, source: source, replaces: version)
        } catch let error as Fault where !failOnConflict && (error == .changed || error == .exists) {
            let original = (path as NSString).lastPathComponent as NSString
            let suffix = " (conflict " + UUID().uuidString + ")"
            let ext = original.pathExtension
            let tail = suffix + (ext.utf8.count <= 32 && !ext.isEmpty ? "." + ext : "")
            var stem = original.deletingPathExtension
            while stem.utf8.count + tail.utf8.count > min(255, 1024 - parent(path).utf8.count), !stem.isEmpty { stem.removeLast() }
            let copy = try child(parent(path), stem + tail, directory: false)
            return try upload(copy, source: source, replaces: nil)
        }
    }
}

func digest(_ data: Data) -> String {
    SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
}
