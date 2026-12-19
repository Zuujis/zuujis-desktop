// The sandbox checks: the network, a value handed over by the app, and keeping it in the keychain.
// The value is a random marker, not a secret. Only its first characters are logged.

import Foundation
import Security
import os

private let log = Logger(subsystem: "com.zuujis.filestest", category: "probe")
private let service = "com.zuujis.filestest"

func probe(domain: String) {
    let group = Bundle.main.object(forInfoDictionaryKey: "ZuujisGroup") as? String ?? ""
    network(domain)
    let handed = handedOver(group, domain)
    keychain(domain, "data protection", [kSecUseDataProtectionKeychain as String: true], handed)
    keychain(domain, "app group", [kSecUseDataProtectionKeychain as String: true, kSecAttrAccessGroup as String: group], handed)
    keychain(domain, "login keychain", [:], handed)
}

private func network(_ domain: String) {
    let url = URL(string: "https://zuujis.com/up")!
    URLSession(configuration: .ephemeral).dataTask(with: url) { _, response, error in
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        let code = (error as NSError?)?.code ?? 0
        log.notice("\(domain, privacy: .public): network status \(status) error \(code)")
    }.resume()
}

private func handedOver(_ group: String, _ domain: String) -> String? {
    let folder = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)
    let text = folder.flatMap { try? String(contentsOf: $0.appending(path: "handoff"), encoding: .utf8) }
    log.notice("\(domain, privacy: .public): handoff from app \(text.map { String($0.prefix(6)) } ?? "not readable", privacy: .public)")
    return text
}

private func keychain(_ domain: String, _ kind: String, _ extra: [String: Any], _ value: String?) {
    var query: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: service,
        kSecAttrAccount as String: "\(domain) \(kind)",
    ]
    query.merge(extra) { _, new in new }
    var found: CFTypeRef?
    let read = SecItemCopyMatching(query.merging([kSecReturnData as String: true]) { $1 } as CFDictionary, &found)
    if read == errSecSuccess, let data = found as? Data {
        let start = String(decoding: data.prefix(6), as: UTF8.self)
        log.notice("\(domain, privacy: .public): \(kind, privacy: .public) kept \(start, privacy: .public)")
        return
    }
    guard let value else {
        log.notice("\(domain, privacy: .public): \(kind, privacy: .public) read \(read)")
        return
    }
    let add = SecItemAdd(query.merging([kSecValueData as String: Data(value.utf8)]) { $1 } as CFDictionary, nil)
    log.notice("\(domain, privacy: .public): \(kind, privacy: .public) read \(read) add \(add)")
}
