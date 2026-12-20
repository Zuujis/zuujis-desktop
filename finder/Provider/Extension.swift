import FileProvider
import UniformTypeIdentifiers

final class Extension: NSObject, NSFileProviderReplicatedExtension {
    let domain: NSFileProviderDomain
    let manager: NSFileProviderManager?
    private var timer: DispatchSourceTimer?

    required init(domain: NSFileProviderDomain) {
        self.domain = domain
        manager = NSFileProviderManager(for: domain)
        super.init()
        let timer = DispatchSource.makeTimerSource(queue: .global(qos: .utility))
        timer.schedule(deadline: .now() + 300, repeating: 300)
        timer.setEventHandler { [weak self] in self?.signal() }
        timer.resume()
        self.timer = timer
        DispatchQueue.global().async {
            guard let group = try? Group(provider: true) else { return }
            _ = try? locked(group.mutex) { try group.current() }
        }
    }

    func signal() {
        manager?.signalEnumerator(for: .workingSet) { _ in }
    }

    func invalidate() {
        timer?.cancel()
    }

    func storage() throws -> Storage {
        let id = try DomainID(domain.identifier.rawValue)
        let group = try Group(provider: true)
        let api = API(transport: HTTP.shared, access: { try group.access(id.generation, rejected: $0) })
        let catalog: Connections = try api.call("connections")
        try privateWrite(JSONEncoder().encode(catalog), to: group.catalog(id.generation))
        guard let connection = catalog.connections.first(where: { $0.id == id.connection }) else { throw Fault.not_found }
        let cache = group.dir.appendingPathComponent(id.generation.uuidString).appendingPathComponent(digest(Data(id.connection.utf8)))
        return try Storage(api: api, connection: connection, cache: cache)
    }

    private func perform<T>(_ work: @escaping (Storage) throws -> T, done: @escaping (T?, Error?) -> Void) -> Progress {
        let progress = Progress(totalUnitCount: 1)
        DispatchQueue.global(qos: .utility).async {
            do {
                try check(!progress.isCancelled, .cancelled)
                let result = try work(self.storage())
                progress.completedUnitCount = 1
                done(result, nil)
            } catch {
                done(nil, mapped(error))
            }
        }
        return progress
    }

    func item(for id: NSFileProviderItemIdentifier, request: NSFileProviderRequest,
              completionHandler: @escaping (NSFileProviderItem?, Error?) -> Void) -> Progress {
        perform({ try Item($0.item(remotePath(id)), $0.connection) }, done: completionHandler)
    }

    func fetchContents(for id: NSFileProviderItemIdentifier, version: NSFileProviderItemVersion?, request: NSFileProviderRequest,
                       completionHandler: @escaping (URL?, NSFileProviderItem?, Error?) -> Void) -> Progress {
        perform({ storage -> (URL, Item) in
            guard let temp = try self.manager?.temporaryDirectoryURL() else { throw Fault.unavailable }
            let url = temp.appendingPathComponent(UUID().uuidString)
            let value = try storage.download(remotePath(id), version: version?.contentVersion, output: url)
            return (url, Item(value, storage.connection))
        }, done: { completionHandler($0?.0, $0?.1, $1) })
    }

    func createItem(basedOn itemTemplate: NSFileProviderItem, fields: NSFileProviderItemFields, contents url: URL?,
                    options: NSFileProviderCreateItemOptions, request: NSFileProviderRequest,
                    completionHandler: @escaping (NSFileProviderItem?, NSFileProviderItemFields, Bool, Error?) -> Void) -> Progress {
        perform({ storage in
            let folder = itemTemplate.contentType == .folder
            let path = try storage.child(remotePath(itemTemplate.parentItemIdentifier), itemTemplate.filename, directory: folder)
            let value: Remote
            do {
                if folder {
                    value = try storage.createFolder(path)
                } else {
                    try check(itemTemplate.contentType != .symbolicLink, .unsupported)
                    let empty = files.temporaryDirectory.appendingPathComponent(UUID().uuidString)
                    if url == nil { try privateWrite(Data(), to: empty) }
                    defer { if url == nil { try? files.removeItem(at: empty) } }
                    value = try storage.upload(path, source: url ?? empty, replaces: nil)
                }
            } catch Fault.exists {
                let existing = try Item(storage.item(path), storage.connection)
                if folder && existing.remote.folder && options.contains(.mayAlreadyExist) { return existing }
                throw NSError.fileProviderErrorForCollision(with: existing)
            }
            self.signal()
            return Item(value, storage.connection)
        }, done: { completionHandler($0, [], false, $1) })
    }

    func modifyItem(_ template: NSFileProviderItem, baseVersion: NSFileProviderItemVersion, changedFields: NSFileProviderItemFields,
                    contents newContents: URL?, options: NSFileProviderModifyItemOptions, request: NSFileProviderRequest,
                    completionHandler: @escaping (NSFileProviderItem?, NSFileProviderItemFields, Bool, Error?) -> Void) -> Progress {
        perform({ storage -> (Item, NSFileProviderItemFields) in
            let path = try remotePath(template.itemIdentifier)
            let version = String(data: baseVersion.contentVersion, encoding: .utf8)
            let structural = changedFields.intersection([.filename, .parentItemIdentifier])
            if changedFields.contains(.contents) {
                guard let newContents, let version, !version.isEmpty else { throw Fault.changed }
                var fail = false
                if #available(macOS 26, *) { fail = options.contains(.failOnConflict) }
                let result = try storage.saveBoth(path, source: newContents, version: version, failOnConflict: fail)
                self.signal()
                return (Item(result, storage.connection), structural)
            }
            if !structural.isEmpty {
                let target = try storage.child(remotePath(template.parentItemIdentifier), template.filename, directory: path.hasSuffix("/"))
                if target != path {
                    do {
                        try storage.batch(path, to: target, version: version)
                    } catch Fault.exists {
                        throw try NSError.fileProviderErrorForCollision(with: Item(storage.item(target), storage.connection))
                    }
                }
                self.signal()
                return try (Item(storage.item(target), storage.connection), [])
            }
            return try (Item(storage.item(path), storage.connection), [])
        }, done: { completionHandler($0?.0, $0?.1 ?? [], false, $1) })
    }

    func deleteItem(identifier: NSFileProviderItemIdentifier, baseVersion: NSFileProviderItemVersion, options: NSFileProviderDeleteItemOptions,
                    request: NSFileProviderRequest, completionHandler: @escaping (Error?) -> Void) -> Progress {
        perform({ storage in
            let path = try remotePath(identifier)
            do {
                try storage.batch(path, to: nil, version: String(data: baseVersion.contentVersion, encoding: .utf8), recursive: options.contains(.recursive))
            } catch Fault.not_found {
                return
            } catch Fault.changed {
                throw try NSError.fileProviderErrorForRejectedDeletion(of: Item(storage.item(path), storage.connection))
            }
            self.signal()
        }, done: { _, error in completionHandler(error) })
    }

    func enumerator(for container: NSFileProviderItemIdentifier, request: NSFileProviderRequest) throws -> NSFileProviderEnumerator {
        if container != .workingSet { _ = try remotePath(container) }
        return Listing(provider: self, container: container)
    }
}
