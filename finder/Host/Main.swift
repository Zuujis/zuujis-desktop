import FileProvider

private struct Response: Encodable {
    var ok = true
    var signedIn: Bool?
    var connections: [Connection]?
    var domains: [Line]?
    var preserved: [String] = []
    var error: String?
}

private struct Line: Encodable {
    let connection: String
    let name: String
    let enabled: Bool
}

private func run(_ args: [String], group: Group, response: inout Response) async throws {
    let login = try locked(group.mutex) { try group.current() }
    let domains = try await NSFileProviderManager.domains().filter { (try? DomainID($0.identifier.rawValue)) != nil }
    switch args {
    case ["sign-in"]:
        try check(login == nil, .busy)
        // Lines left by a sign-in that ended cannot work with a new one. Keep what was never uploaded.
        for domain in domains {
            if let url = try await NSFileProviderManager.remove(domain, mode: .preserveDirtyUserData) { response.preserved.append(url.path) }
        }
        let new = try browserLogin()
        do {
            let api = API(transport: HTTP.shared, access: { _ in new.tokens.access_token })
            let catalog: Connections = try api.call("connections")
            try locked(group.mutex) {
                try privateWrite(JSONEncoder().encode(catalog), to: group.catalog(new.generation))
                try privateWrite(JSONEncoder().encode(new), to: group.handoff)
            }
            response.signedIn = true
            response.connections = catalog.connections
        } catch {
            _ = try? oauth("revoke", ["token": new.tokens.refresh_token], HTTP.shared)
            throw error
        }
    case ["state"], ["refresh"]:
        response.signedIn = login != nil
        response.domains = try domains.map {
            try Line(connection: DomainID($0.identifier.rawValue).connection, name: $0.displayName, enabled: $0.userEnabled)
        }
        if let login {
            let file = group.catalog(login.generation)
            if args == ["refresh"] {
                let api = API(transport: HTTP.shared, access: { try group.access(login.generation, rejected: $0) })
                let catalog: Connections = try api.call("connections")
                try privateWrite(JSONEncoder().encode(catalog), to: file)
            }
            response.connections = try JSONDecoder().decode(Connections.self, from: Data(contentsOf: file)).connections
        }
    case ["sign-out"]:
        for domain in domains {
            if let url = try await NSFileProviderManager.remove(domain, mode: .preserveDirtyUserData) { response.preserved.append(url.path) }
        }
        try locked(group.mutex) {
            if let active = try group.current() {
                _ = try oauth("revoke", ["token": active.tokens.refresh_token], HTTP.shared)
                try group.clear()
                try? files.removeItem(at: group.catalog(active.generation))
            }
        }
        response.signedIn = false
    default:
        guard args.count == 2 else { throw Fault.usage }
        if args[0] == "remove" {
            for domain in domains where (try? DomainID(domain.identifier.rawValue).connection) == args[1] {
                if let url = try await NSFileProviderManager.remove(domain, mode: .preserveDirtyUserData) { response.preserved.append(url.path) }
            }
            return
        }
        try check(args[0] == "add", .usage)
        guard let login else { throw Fault.unauthorized }
        let catalog = try JSONDecoder().decode(Connections.self, from: Data(contentsOf: group.catalog(login.generation)))
        guard let found = catalog.connections.first(where: { $0.id == args[1] }) else { throw Fault.not_found }
        let id = NSFileProviderDomainIdentifier(DomainID(login.generation, found.id).raw)
        if domains.contains(where: { $0.identifier == id && $0.displayName == found.name }) { return }
        try await NSFileProviderManager.add(NSFileProviderDomain(identifier: id, displayName: found.name))
    }
}

@main
struct Main {
    static func main() async {
        umask(0o077)
        var response = Response()
        do {
            let group = try Group(provider: false)
            let fd = open(group.dir.appendingPathComponent("helper.lock").path, O_RDWR | O_CREAT | O_NOFOLLOW, 0o600)
            guard fd >= 0 else { throw Fault.unavailable }
            defer { close(fd) }
            try check(flock(fd, LOCK_EX | LOCK_NB) == 0, .busy)
            try await run(Array(CommandLine.arguments.dropFirst()), group: group, response: &response)
        } catch {
            response.ok = false
            response.error = (error as? Fault)?.rawValue ?? "unavailable"
        }
        if let data = try? JSONEncoder().encode(response) {
            FileHandle.standardOutput.write(data + Data([10]))
        }
        exit(response.ok ? 0 : 1)
    }
}
