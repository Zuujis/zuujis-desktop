import FileProvider

private struct Position: Codable {
    let folder: String
    let cursor: String?
}

final class Listing: NSObject, NSFileProviderEnumerator {
    let provider: Extension
    let container: NSFileProviderItemIdentifier
    private let queue = DispatchQueue(label: "com.zuujis.desktop.finder.enumeration")
    private let lifetime = Progress(totalUnitCount: 1)

    init(provider: Extension, container: NSFileProviderItemIdentifier) {
        self.provider = provider
        self.container = container
    }

    func invalidate() {
        lifetime.cancel()
    }

    private func folders(_ storage: Storage) throws -> [String] {
        let registry = storage.cache.appendingPathComponent("folders.json")
        return try locked(storage.cache.appendingPathComponent("folders.lock")) {
            var known: Set<String> = [""]
            if files.fileExists(atPath: registry.path) {
                known = try JSONDecoder().decode(Set<String>.self, from: Data(contentsOf: registry))
            }
            if container == .workingSet { return known.sorted() }
            let path = try remotePath(container)
            if known.insert(path).inserted { try privateWrite(JSONEncoder().encode(known), to: registry) }
            return [path]
        }
    }

    private func page(_ storage: Storage, _ folder: String, _ cursor: String?) throws -> Page {
        try check(!lifetime.isCancelled, .cancelled)
        do {
            return try storage.page(folder, cursor)
        } catch Fault.not_found where container == .workingSet {
            return Page(items: [], cursor: nil)
        } catch Fault.forbidden where container == .workingSet {
            return Page(items: [], cursor: nil)
        }
    }

    func enumerateItems(for observer: NSFileProviderEnumerationObserver, startingAt token: NSFileProviderPage) {
        queue.async { [self] in
            do {
                let storage = try provider.storage()
                let paths = try folders(storage)
                let initial = [NSFileProviderPage.initialPageSortedByName, NSFileProviderPage.initialPageSortedByDate]
                let first = initial.contains(token.rawValue as NSData)
                let pos = first ? nil : try JSONDecoder().decode(Position.self, from: token.rawValue)
                guard let folder = pos?.folder ?? paths.first, let index = paths.firstIndex(of: folder) else { throw Fault.invalidPage }
                let result = try page(storage, folder, pos?.cursor)
                observer.didEnumerate(result.items.map { Item($0, storage.connection) })
                var next: Position?
                if let cursor = result.cursor {
                    next = Position(folder: folder, cursor: cursor)
                } else if index + 1 < paths.count {
                    next = Position(folder: paths[index + 1], cursor: nil)
                }
                let data = try next.map { NSFileProviderPage(try JSONEncoder().encode($0)) }
                observer.finishEnumerating(upTo: data)
            } catch {
                observer.finishEnumeratingWithError(mapped(error))
            }
        }
    }

    private func snapshot(_ storage: Storage) throws -> [String: Remote] {
        var result: [String: Remote] = [:]
        for folder in try folders(storage) {
            var cursor: String?
            var seen = Set<String>()
            repeat {
                let values = try page(storage, folder, cursor)
                for item in values.items { result[item.path] = item }
                cursor = values.cursor
                if let cursor { try check(seen.insert(cursor).inserted, .invalidPage) }
            } while cursor != nil
        }
        return result
    }

    private func location(_ storage: Storage, anchor: Data) throws -> URL {
        guard let hash = String(data: anchor, encoding: .utf8), hash.count == 64, hash.allSatisfy({ $0.isHexDigit }) else { throw Fault.invalidPage }
        return storage.cache.appendingPathComponent(digest(Data(container.rawValue.utf8)) + "-" + hash + ".snapshot")
    }

    private func anchor(_ storage: Storage, _ snapshot: [String: Remote]) throws -> NSFileProviderSyncAnchor {
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        let data = try encoder.encode(snapshot)
        let key = Data(digest(data).utf8)
        let url = try location(storage, anchor: key)
        if !files.fileExists(atPath: url.path) { try privateWrite(data, to: url) }
        return NSFileProviderSyncAnchor(key)
    }

    func currentSyncAnchor(completionHandler: @escaping (NSFileProviderSyncAnchor?) -> Void) {
        queue.async { [self] in
            do {
                let storage = try provider.storage()
                completionHandler(try anchor(storage, snapshot(storage)))
            } catch {
                completionHandler(nil)
            }
        }
    }

    func enumerateChanges(for observer: NSFileProviderChangeObserver, from old: NSFileProviderSyncAnchor) {
        queue.async { [self] in
            do {
                let storage = try provider.storage()
                let url = try location(storage, anchor: old.rawValue)
                guard let data = try? Data(contentsOf: url) else { throw Fault.invalidPage }
                let before = try JSONDecoder().decode([String: Remote].self, from: data)
                let after = try snapshot(storage)
                let next = try anchor(storage, after)
                observer.didDeleteItems(withIdentifiers: before.keys.filter { after[$0] == nil }.map(identifier))
                observer.didUpdate(after.values.filter { before[$0.path] != $0 }.map { Item($0, storage.connection) })
                observer.finishEnumeratingChanges(upTo: next, moreComing: false)
                if next != old { try? files.removeItem(at: url) }
            } catch {
                observer.finishEnumeratingWithError(mapped(error))
            }
        }
    }
}
