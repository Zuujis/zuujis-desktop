import Foundation
import CryptoKit

private let chunk = 1024 * 1024

private func copyBytes(_ source: FileHandle, to dest: FileHandle, count: Int64) throws {
    var left = count
    while left > 0 {
        let bytes = try source.read(upToCount: Int(min(left, Int64(chunk)))) ?? Data()
        try check(!bytes.isEmpty)
        try dest.write(contentsOf: bytes)
        left -= Int64(bytes.count)
    }
}

private struct Received: Decodable {
    let upload: String
    let path: String
    let size: Int64
    let part_size: Int64
    let parts: Int
    let received: [Int]
}

extension Storage {
    func multipart(_ path: String, _ source: URL, _ size: Int64, _ body: [String: Any]) throws -> Remote {
        let input = try FileHandle(forReadingFrom: source)
        defer { try? input.close() }
        // A restarted Finder request can supply a different temporary file or newly edited bytes.
        var hash = SHA256()
        hash.update(data: try JSONSerialization.data(withJSONObject: body, options: .sortedKeys))
        while let data = try input.read(upToCount: chunk), !data.isEmpty { hash.update(data: data) }
        let key = hash.finalize().map { String(format: "%02x", $0) }.joined()
        let journal = cache.appendingPathComponent(key + ".upload")
        return try locked(cache.appendingPathComponent("multipart.lock")) {
            var session: Upload?
            var received = Set<Int>()
            if files.fileExists(atPath: journal.path) {
                let id = try String(contentsOf: journal, encoding: .utf8)
                do {
                    let status: Received = try api.call(base + "uploads/" + segment(id))
                    try check(status.upload == id && status.path == path && status.size == size)
                    session = Upload(upload: id, part_size: status.part_size, parts: status.parts)
                    received = Set(status.received)
                } catch Fault.not_found {
                    try files.removeItem(at: journal)
                }
            }
            if session == nil {
                let new: Upload = try api.call(base + "uploads", body)
                try privateWrite(Data(new.upload.utf8), to: journal)
                session = new
            }
            guard let session else { throw Fault.invalid }
            let endpoint = try base + "uploads/" + segment(session.upload)
            do {
                try check(session.part_size > 0 && session.parts == (size - 1) / session.part_size + 1)
                for number in 1...session.parts where !received.contains(number) {
                    let offset = Int64(number - 1) * session.part_size
                    let length = min(session.part_size, size - offset)
                    let tmp = files.temporaryDirectory.appendingPathComponent(UUID().uuidString)
                    defer { try? files.removeItem(at: tmp) }
                    try check(files.createFile(atPath: tmp.path, contents: nil, attributes: [.posixPermissions: 0o600]))
                    let output = try FileHandle(forWritingTo: tmp)
                    defer { try? output.close() }
                    try input.seek(toOffset: UInt64(offset))
                    try copyBytes(input, to: output, count: length)
                    let parts: Parts = try api.call(endpoint + "/parts", ["numbers": [number]])
                    guard parts.parts.count == 1, let part = parts.parts.first, part.number == number, part.size == length else { throw Fault.invalid }
                    _ = try api.step(part.request, method: "PUT", upload: tmp)
                }
                let result = try checked(api.call(endpoint + "/finish", [:]), path)
                try files.removeItem(at: journal)
                return result
            } catch let fault as Fault where [.invalid, .changed, .exists, .unsupported, .too_large].contains(fault) {
                let _: Batch? = try? api.call(endpoint, method: "DELETE")
                try files.removeItem(at: journal)
                throw fault
            }
        }
    }

    func download(_ path: String, version: Data?, output: URL) throws -> Remote {
        try check(connection.permits(path) && !path.isEmpty && !path.hasSuffix("/"), .forbidden)
        let get = { () throws -> Download in
            let result: Download = try api.call(base + "download", ["path": path])
            _ = try checked(result.item, path)
            if let version { try check(version == Data((result.item.version ?? "").utf8), .changed) }
            return result
        }
        let first = try get()
        guard let size = first.item.size, let tag = first.item.version else { throw Fault.invalid }
        let key = digest(try JSONEncoder().encode([path, tag]))
        let partial = cache.appendingPathComponent(key + ".partial")
        return try locked(cache.appendingPathComponent("download.lock")) {
            if !files.fileExists(atPath: partial.path) {
                try check(files.createFile(atPath: partial.path, contents: nil, attributes: [.posixPermissions: 0o600]))
            }
            let out = try FileHandle(forWritingTo: partial)
            defer { try? out.close() }
            var offset = Int64(try out.seekToEnd())
            try check(offset <= size)
            var step = first.request
            while offset < size || size == 0 {
                let end = min(offset + (32 << 20), size) - 1
                let range = offset > 0 || end + 1 < size ? "bytes=\(offset)-\(end)" : nil
                let tmp = files.temporaryDirectory.appendingPathComponent(UUID().uuidString)
                defer { try? files.removeItem(at: tmp) }
                let reply = try api.step(step, method: "GET", download: tmp, range: range)
                let length = Int64(try tmp.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? -1)
                if reply.status == 200 {
                    try check(length == size)
                    try out.truncate(atOffset: 0)
                    offset = 0
                } else {
                    try check(reply.status == 206 && length == end - offset + 1)
                    try check(reply.response.value(forHTTPHeaderField: "Content-Range") == "bytes \(offset)-\(end)/\(size)")
                }
                let input = try FileHandle(forReadingFrom: tmp)
                defer { try? input.close() }
                do {
                    try copyBytes(input, to: out, count: length)
                } catch {
                    try out.truncate(atOffset: UInt64(offset))
                    throw error
                }
                offset += length
                if offset == size { break }
                let next = try get()
                try check(next.item.version == tag && next.item.size == size, .changed)
                step = next.request
            }
            try files.moveItem(at: partial, to: output)
            return first.item
        }
    }
}
