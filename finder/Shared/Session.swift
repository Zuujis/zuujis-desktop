import Foundation
import Security

let files = FileManager.default

func locked<T>(_ url: URL, _ action: () throws -> T) throws -> T {
    let fd = open(url.path, O_RDWR | O_CREAT | O_NOFOLLOW | O_CLOEXEC, 0o600)
    guard fd >= 0 else { throw Fault.unavailable }
    defer { close(fd) }
    while flock(fd, LOCK_EX) != 0 {
        if errno != EINTR { throw Fault.unavailable }
    }
    return try action()
}

func privateWrite(_ data: Data, to target: URL) throws {
    let temp = target.deletingLastPathComponent().appendingPathComponent(UUID().uuidString)
    guard files.createFile(atPath: temp.path, contents: nil, attributes: [.posixPermissions: 0o600]) else { throw Fault.unavailable }
    defer { try? files.removeItem(at: temp) }
    let handle = try FileHandle(forWritingTo: temp)
    defer { try? handle.close() }
    try handle.write(contentsOf: data)
    try handle.synchronize()
    try check(rename(temp.path, target.path) == 0, .unavailable)
}

struct Tokens: Codable {
    let access_token: String
    let token_type: String
    let expires_in: Int
    let refresh_token: String
    let scope: String

    func validated() throws -> Self {
        try check(token_type.lowercased() == "bearer" && expires_in > 0 && !access_token.isEmpty && !refresh_token.isEmpty, .unauthorized)
        try check(Set(scope.split(separator: " ")) == ["storage:read", "storage:write"], .forbidden)
        return self
    }
}

struct Login: Codable {
    let tokens: Tokens
    let expires: Date
    let generation: UUID

    init(_ data: Data, generation: UUID = UUID()) throws {
        tokens = try JSONDecoder().decode(Tokens.self, from: data).validated()
        expires = Date().addingTimeInterval(Double(tokens.expires_in))
        self.generation = generation
    }
}

func fresh(_ login: Login, rejected: String?, transport: Transport, save: (Login) throws -> Void) throws -> Login {
    if login.expires.timeIntervalSinceNow > 30 && login.tokens.access_token != rejected { return login }
    let body = ["grant_type": "refresh_token", "client_id": clientID, "refresh_token": login.tokens.refresh_token]
    let next = try Login(oauth("token", body, transport), generation: login.generation)
    try save(next)
    return next
}

struct Group {
    let dir: URL
    let isProvider: Bool

    init(provider: Bool) throws {
        guard let group = Bundle.main.object(forInfoDictionaryKey: "ZuujisGroup") as? String,
              let root = files.containerURL(forSecurityApplicationGroupIdentifier: group) else { throw Fault.unavailable }
        dir = root.appendingPathComponent("Finder-v1", isDirectory: true)
        try files.createDirectory(at: dir, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        isProvider = provider
    }

    var handoff: URL { dir.appendingPathComponent("handoff") }
    var mutex: URL { dir.appendingPathComponent("credentials.lock") }
    private let query: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: "com.zuujis.desktop.finder.oauth",
        kSecAttrAccount as String: "finder-v1",
        kSecUseDataProtectionKeychain as String: false
    ]

    func stored() throws -> Login? {
        var result: CFTypeRef?
        var q = query
        q[kSecReturnData as String] = true
        let status = SecItemCopyMatching(q as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = result as? Data else { throw Fault.unavailable }
        return try JSONDecoder().decode(Login.self, from: data)
    }

    private func save(_ login: Login) throws {
        let values = [kSecValueData as String: try JSONEncoder().encode(login)]
        let status = SecItemUpdate(query as CFDictionary, values as CFDictionary)
        if status != errSecItemNotFound {
            try check(status == errSecSuccess, .unavailable)
            return
        }
        // Limit legacy login-keychain access to the provider and its containing host helper.
        var q = query.merging(values) { $1 }
        let host = Bundle.main.bundleURL.deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        guard let executable = Bundle(url: host)?.executableURL else { throw Fault.unavailable }
        var providerTrust: SecTrustedApplication?
        var hostTrust: SecTrustedApplication?
        try check(SecTrustedApplicationCreateFromPath(nil, &providerTrust) == errSecSuccess, .unavailable)
        try check(SecTrustedApplicationCreateFromPath(executable.path, &hostTrust) == errSecSuccess, .unavailable)
        guard let providerTrust, let hostTrust else { throw Fault.unavailable }
        var acl: SecAccess?
        try check(SecAccessCreate("Zuujis Finder" as CFString, [providerTrust, hostTrust] as CFArray, &acl) == errSecSuccess, .unavailable)
        q[kSecAttrAccess as String] = acl
        try check(SecItemAdd(q as CFDictionary, nil) == errSecSuccess, .unavailable)
    }

    // Call only under mutex. Leave the handoff intact on a failed keychain write.
    func current() throws -> Login? {
        if files.fileExists(atPath: handoff.path) {
            let login = try JSONDecoder().decode(Login.self, from: Data(contentsOf: handoff))
            if isProvider {
                try save(login)
                try files.removeItem(at: handoff)
            }
            return login
        }
        return try stored()
    }

    func clear() throws {
        let status = SecItemDelete(query as CFDictionary)
        try check(status == errSecSuccess || status == errSecItemNotFound, .unavailable)
        if files.fileExists(atPath: handoff.path) { try files.removeItem(at: handoff) }
    }

    func access(_ generation: UUID, rejected: String?) throws -> String {
        try locked(mutex) {
            guard let login = try current(), login.generation == generation else { throw Fault.unauthorized }
            if !isProvider {
                try check(login.expires > Date() && rejected == nil, .unauthorized)
                return login.tokens.access_token
            }
            do {
                return try fresh(login, rejected: rejected, transport: HTTP.shared, save: save).tokens.access_token
            } catch Fault.invalid_grant {
                try clear()
                throw Fault.unauthorized
            }
        }
    }
}
