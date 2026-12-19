// A throwaway test of Finder integration: one folder, no server. Files dropped in are "uploaded" by
// copying them into the extension's own storage.

import FileProvider
import UniformTypeIdentifiers
import os

private let log = Logger(subsystem: "com.zuujis.filestest", category: "extension")

private let store: URL = {
    let folder = URL.applicationSupportDirectory.appending(path: "uploads", directoryHint: .isDirectory)
    try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    let hello = folder.appending(path: "Hello from Zuujis.txt")
    if !FileManager.default.fileExists(atPath: hello.path) {
        try? Data("This file came from the Zuujis test extension.\n".utf8).write(to: hello)
    }
    return folder
}()

final class Item: NSObject, NSFileProviderItem {
    let itemIdentifier: NSFileProviderItemIdentifier
    let parentItemIdentifier = NSFileProviderItemIdentifier.rootContainer
    let filename: String
    let contentType: UTType
    let documentSize: NSNumber?
    let itemVersion: NSFileProviderItemVersion

    init(name: String) {
        let root = name.isEmpty
        let url = root ? store : store.appending(path: name)
        let values = try? url.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey])
        itemIdentifier = root ? .rootContainer : NSFileProviderItemIdentifier(name)
        filename = root ? "Zuujis Test" : name
        contentType = root ? .folder : UTType(filenameExtension: url.pathExtension) ?? .data
        documentSize = values?.fileSize.map { NSNumber(value: $0) }
        let stamp = Data("\(values?.contentModificationDate?.timeIntervalSince1970 ?? 0)".utf8)
        itemVersion = NSFileProviderItemVersion(contentVersion: stamp, metadataVersion: stamp)
    }

    var capabilities: NSFileProviderItemCapabilities {
        contentType == .folder
            ? [.allowsReading, .allowsContentEnumerating, .allowsAddingSubItems]
            : [.allowsReading, .allowsWriting, .allowsDeleting]
    }
}

final class Listing: NSObject, NSFileProviderEnumerator {
    func invalidate() {}

    func enumerateItems(for observer: any NSFileProviderEnumerationObserver, startingAt page: NSFileProviderPage) {
        let names = (try? FileManager.default.contentsOfDirectory(atPath: store.path)) ?? []
        observer.didEnumerate(names.map { Item(name: $0) })
        observer.finishEnumerating(upTo: nil)
    }

    func enumerateChanges(for observer: any NSFileProviderChangeObserver, from anchor: NSFileProviderSyncAnchor) {
        observer.finishEnumeratingChanges(upTo: anchor, moreComing: false)
    }

    func currentSyncAnchor(completionHandler: @escaping (NSFileProviderSyncAnchor?) -> Void) {
        completionHandler(NSFileProviderSyncAnchor(Data("1".utf8)))
    }
}

final class Extension: NSObject, NSFileProviderReplicatedExtension {
    required init(domain: NSFileProviderDomain) {
        super.init()
        log.notice("started \(domain.identifier.rawValue, privacy: .public)")
        probe(domain: domain.identifier.rawValue)
    }

    func invalidate() {}

    func item(
        for identifier: NSFileProviderItemIdentifier, request: NSFileProviderRequest,
        completionHandler: @escaping (NSFileProviderItem?, (any Error)?) -> Void
    ) -> Progress {
        let name = identifier == .rootContainer ? "" : identifier.rawValue
        if name.isEmpty || FileManager.default.fileExists(atPath: store.appending(path: name).path) {
            completionHandler(Item(name: name), nil)
        } else {
            completionHandler(nil, NSFileProviderError(.noSuchItem))
        }
        return Progress()
    }

    func fetchContents(
        for itemIdentifier: NSFileProviderItemIdentifier, version requestedVersion: NSFileProviderItemVersion?,
        request: NSFileProviderRequest,
        completionHandler: @escaping (URL?, NSFileProviderItem?, (any Error)?) -> Void
    ) -> Progress {
        let name = itemIdentifier.rawValue
        do {
            // The system takes the file it is given, so hand it a copy.
            let copy = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
            try FileManager.default.copyItem(at: store.appending(path: name), to: copy)
            log.notice("downloaded \(name, privacy: .public)")
            completionHandler(copy, Item(name: name), nil)
        } catch {
            completionHandler(nil, nil, error)
        }
        return Progress()
    }

    func createItem(
        basedOn itemTemplate: NSFileProviderItem, fields: NSFileProviderItemFields, contents url: URL?,
        options: NSFileProviderCreateItemOptions, request: NSFileProviderRequest,
        completionHandler: @escaping (NSFileProviderItem?, NSFileProviderItemFields, Bool, (any Error)?) -> Void
    ) -> Progress {
        save(itemTemplate.filename, from: url) { item, error in
            completionHandler(item, [], false, error)
        }
        return Progress()
    }

    func modifyItem(
        _ item: NSFileProviderItem, baseVersion version: NSFileProviderItemVersion,
        changedFields: NSFileProviderItemFields, contents newContents: URL?,
        options: NSFileProviderModifyItemOptions, request: NSFileProviderRequest,
        completionHandler: @escaping (NSFileProviderItem?, NSFileProviderItemFields, Bool, (any Error)?) -> Void
    ) -> Progress {
        let name = item.itemIdentifier.rawValue
        if newContents == nil {
            completionHandler(Item(name: name), [], false, nil)
        } else {
            save(name, from: newContents) { item, error in
                completionHandler(item, [], false, error)
            }
        }
        return Progress()
    }

    func deleteItem(
        identifier: NSFileProviderItemIdentifier, baseVersion version: NSFileProviderItemVersion,
        options: NSFileProviderDeleteItemOptions, request: NSFileProviderRequest,
        completionHandler: @escaping ((any Error)?) -> Void
    ) -> Progress {
        try? FileManager.default.removeItem(at: store.appending(path: identifier.rawValue))
        completionHandler(nil)
        return Progress()
    }

    func enumerator(
        for containerItemIdentifier: NSFileProviderItemIdentifier, request: NSFileProviderRequest
    ) throws -> any NSFileProviderEnumerator {
        Listing()
    }

    /// Plain files only, which is enough for this test.
    private func save(_ name: String, from source: URL?, done: (NSFileProviderItem?, (any Error)?) -> Void) {
        guard let source, !name.contains("/"), name != ".", name != ".." else {
            done(nil, CocoaError(.featureUnsupported))
            return
        }
        do {
            let target = store.appending(path: name)
            try? FileManager.default.removeItem(at: target)
            try FileManager.default.copyItem(at: source, to: target)
            log.notice("uploaded \(name, privacy: .public)")
            done(Item(name: name), nil)
        } catch {
            done(nil, error)
        }
    }
}
