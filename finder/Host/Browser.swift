import AppKit
import CryptoKit
import Security

private func base64url(_ data: Data) -> String {
    data.base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
}

private func nonce() throws -> String {
    var bytes = [UInt8](repeating: 0, count: 32)
    try check(SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes) == errSecSuccess, .unavailable)
    return base64url(Data(bytes))
}

private func readable(_ fd: Int32, until deadline: TimeInterval) -> Bool {
    var descriptor = pollfd(fd: fd, events: Int16(POLLIN), revents: 0)
    let left = deadline - ProcessInfo.processInfo.systemUptime
    return left > 0 && poll(&descriptor, 1, Int32(left * 1000)) > 0
}

private func callback(_ client: Int32, port: UInt16, state: String, deadline: TimeInterval) throws -> String? {
    var data = Data()
    var bytes = [UInt8](repeating: 0, count: 2048)
    while data.count < 8192 && readable(client, until: deadline) {
        let n = recv(client, &bytes, bytes.count, 0)
        guard n > 0 else { return nil }
        data.append(contentsOf: bytes.prefix(n))
        if data.range(of: Data("\r\n\r\n".utf8)) != nil { break }
    }
    let lines = String(decoding: data, as: UTF8.self).components(separatedBy: "\r\n")
    let fields = lines.first?.split(separator: " ") ?? []
    guard data.range(of: Data("\r\n\r\n".utf8)) != nil, fields.count == 3, fields[0] == "GET",
          lines.filter({ $0.lowercased().hasPrefix("host:") }).map({ $0.lowercased() }) == ["host: 127.0.0.1:\(port)"],
          let url = URLComponents(string: String(fields[1])), url.path == "/callback", url.scheme == nil, url.host == nil else { return nil }
    let params = Dictionary(grouping: url.queryItems ?? [], by: \.name)
    guard params["state"]?.count == 1, params["state"]?.first?.value == state else { return nil }
    let message = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nReturn to Zuujis."
    _ = message.withCString { Darwin.send(client, $0, message.utf8.count, 0) }
    if params["error"] != nil { throw Fault.cancelled }
    guard params["code"]?.count == 1, let code = params["code"]?.first?.value, !code.isEmpty else { throw Fault.invalid }
    return code
}

func browserLogin() throws -> Login {
    let verifier = try nonce()
    let state = try nonce()
    let listener = socket(AF_INET, SOCK_STREAM, 0)
    try check(listener >= 0, .unavailable)
    defer { close(listener) }
    var address = sockaddr_in()
    address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
    address.sin_family = sa_family_t(AF_INET)
    address.sin_addr.s_addr = inet_addr("127.0.0.1")
    var length = socklen_t(address.sin_len)
    let bound = withUnsafeMutablePointer(to: &address) { ptr in
        ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) {
            bind(listener, $0, length) == 0 && getsockname(listener, $0, &length) == 0
        }
    }
    try check(bound && listen(listener, 4) == 0, .unavailable)
    let port = UInt16(bigEndian: address.sin_port)
    let redirect = "http://127.0.0.1:\(port)/callback"
    let query = ["response_type": "code", "client_id": clientID, "code_challenge_method": "S256", "state": state,
                 "code_challenge": base64url(Data(SHA256.hash(data: Data(verifier.utf8)))), "redirect_uri": redirect,
                 "scope": "storage:read storage:write"]
    guard let url = URL(string: hub + "/oauth/authorize?" + queryString(query)), NSWorkspace.shared.open(url) else { throw Fault.unavailable }
    let deadline = ProcessInfo.processInfo.systemUptime + 300
    while readable(listener, until: deadline) {
        let client = accept(listener, nil, nil)
        guard client >= 0 else { continue }
        defer { close(client) }
        var yes: Int32 = 1
        _ = setsockopt(client, SOL_SOCKET, SO_NOSIGPIPE, &yes, socklen_t(MemoryLayout<Int32>.size))
        if let code = try callback(client, port: port, state: state, deadline: min(deadline, ProcessInfo.processInfo.systemUptime + 2)) {
            let fields = ["grant_type": "authorization_code", "code": code, "redirect_uri": redirect, "client_id": clientID, "code_verifier": verifier]
            return try Login(oauth("token", fields, HTTP.shared))
        }
    }
    throw Fault.cancelled
}
