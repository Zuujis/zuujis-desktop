import FileProvider
import UniformTypeIdentifiers

func identifier(_ path: String) -> NSFileProviderItemIdentifier {
    path.isEmpty ? .rootContainer : NSFileProviderItemIdentifier("path:" + path)
}

func remotePath(_ id: NSFileProviderItemIdentifier) throws -> String {
    if id == .rootContainer { return "" }
    try check(id.rawValue.hasPrefix("path:"), .not_found)
    let path = String(id.rawValue.dropFirst(5))
    try check(validPath(path) && !path.isEmpty, .not_found)
    return path
}

final class Item: NSObject, NSFileProviderItem {
    let remote: Remote
    let connection: Connection
    init(_ remote: Remote, _ connection: Connection) {
        self.remote = remote
        self.connection = connection
    }
    var itemIdentifier: NSFileProviderItemIdentifier { identifier(remote.path) }
    var parentItemIdentifier: NSFileProviderItemIdentifier { identifier(parent(remote.path)) }
    var filename: String { remote.name }
    var contentType: UTType {
        remote.folder ? .folder : UTType(filenameExtension: (filename as NSString).pathExtension) ?? .data
    }
    var documentSize: NSNumber? { remote.size.map(NSNumber.init(value:)) }
    var contentModificationDate: Date? { remote.modified.flatMap(timestamp) }
    var itemVersion: NSFileProviderItemVersion {
        NSFileProviderItemVersion(contentVersion: Data((remote.version ?? "").utf8), metadataVersion: Data(remote.path.utf8))
    }
    var capabilities: NSFileProviderItemCapabilities {
        var caps: NSFileProviderItemCapabilities = [.allowsReading]
        if remote.folder {
            caps.insert(.allowsContentEnumerating)
            if connection.can.write && connection.permits(remote.path) { caps.insert(.allowsAddingSubItems) }
        }
        if connection.mutable(remote.path) {
            caps.formUnion([.allowsRenaming, .allowsReparenting, .allowsDeleting])
            if !remote.folder { caps.insert(.allowsWriting) }
        }
        return caps
    }
}

func mapped(_ error: Error) -> Error {
    if (error as NSError).domain == NSFileProviderErrorDomain { return error }
    switch error as? Fault {
    case .unauthorized, .invalid_grant: return NSFileProviderError(.notAuthenticated)
    case .not_found: return NSFileProviderError(.noSuchItem)
    case .exists: return NSFileProviderError(.filenameCollision)
    case .invalidPage: return NSFileProviderError(.pageExpired)
    case .changed: return NSFileProviderError(.versionNoLongerAvailable)
    case .too_large: return CocoaError(.fileWriteOutOfSpace)
    case .cancelled: return CocoaError(.userCancelled)
    case .unavailable, .rate_limited, .expired: return NSFileProviderError(.serverUnreachable)
    default: return NSFileProviderError(.cannotSynchronize)
    }
}
