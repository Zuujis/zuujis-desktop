// Adds, removes or reports on the two test folders, then quits. Adding also hands the extension a random
// marker through the app group, as the real app would hand over a sign-in.

import FileProvider

let domains = [("r2", "Zuujis R2 Test"), ("s3", "Zuujis S3 Test")].map {
    NSFileProviderDomain(identifier: NSFileProviderDomainIdentifier($0.0), displayName: $0.1)
}
let group = Bundle.main.object(forInfoDictionaryKey: "ZuujisGroup") as? String ?? ""
let handoff = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)?.appending(path: "handoff")
let remove = CommandLine.arguments.contains("remove")
var left = domains.count
var failed = false
let finished = { (error: (any Error)?) in
    DispatchQueue.main.async {
        print(error.map { "failed: \($0)" } ?? (remove ? "removed" : "added"))
        failed = failed || error != nil
        left -= 1
        if left == 0 { exit(failed ? 1 : 0) }
    }
}
if CommandLine.arguments.contains("status") {
    NSFileProviderManager.getDomainsWithCompletionHandler { domains, error in
        for domain in domains {
            print("\(domain.displayName): turned on = \(domain.userEnabled), hidden = \(domain.isHidden)")
        }
        exit(error == nil ? 0 : 1)
    }
} else if remove {
    if let handoff { try? FileManager.default.removeItem(at: handoff) }
    domains.forEach { NSFileProviderManager.remove($0, completionHandler: finished) }
} else {
    do {
        guard let handoff else { throw CocoaError(.fileNoSuchFile) }
        try FileManager.default.createDirectory(at: handoff.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(UUID().uuidString.utf8).write(to: handoff, options: .atomic)
        print("handoff written")
    } catch {
        print("handoff failed: \(error)")
    }
    domains.forEach { NSFileProviderManager.add($0, completionHandler: finished) }
}
dispatchMain()
