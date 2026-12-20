import Foundation

struct Reply {
    let data: Data
    let response: HTTPURLResponse
    var status: Int { response.statusCode }
}

protocol Transport {
    func send(_ request: URLRequest, upload: URL?, download: URL?) throws -> Reply
}

final class HTTP: NSObject, URLSessionTaskDelegate, Transport, @unchecked Sendable {
    static let shared = HTTP()
    private lazy var session: URLSession = {
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.urlCredentialStorage = nil
        config.urlCache = nil
        config.httpShouldSetCookies = false
        config.timeoutIntervalForResource = 1800
        return URLSession(configuration: config, delegate: self, delegateQueue: nil)
    }()
    private override init() {
        super.init()
        _ = session
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }

    func send(_ request: URLRequest, upload: URL? = nil, download: URL? = nil) throws -> Reply {
        let done = DispatchSemaphore(value: 0)
        final class Box: @unchecked Sendable { var result: Result<Reply, Error> = .failure(Fault.unavailable) }
        let box = Box()
        let finish: @Sendable (Data?, URLResponse?, Error?) -> Void = { data, response, error in
            defer { done.signal() }
            if error == nil, let http = response as? HTTPURLResponse {
                box.result = .success(Reply(data: data ?? Data(), response: http))
            }
        }
        if let download {
            session.downloadTask(with: request) { location, response, error in
                do {
                    if let location, let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) {
                        try FileManager.default.moveItem(at: location, to: download)
                    }
                    finish(nil, response, error)
                } catch {
                    finish(nil, nil, error)
                }
            }.resume()
        } else if let upload {
            session.uploadTask(with: request, fromFile: upload, completionHandler: finish).resume()
        } else {
            session.dataTask(with: request, completionHandler: finish).resume()
        }
        done.wait()
        return try box.result.get()
    }
}

let hub = "https://zuujis.com"
let clientID = "zuujis-finder"

func queryString(_ fields: [String: String]) -> String {
    func encode(_ s: String) -> String {
        s.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? ""
    }
    return fields.sorted { $0.key < $1.key }.map { encode($0.key) + "=" + encode($0.value) }.joined(separator: "&")
}

func hubRequest(_ path: String, _ method: String) throws -> URLRequest {
    guard let url = URL(string: hub + path), url.scheme == "https", url.host == "zuujis.com", url.port == nil,
          url.user == nil, url.password == nil, path.hasPrefix("/") else { throw Fault.invalid }
    var request = URLRequest(url: url)
    request.httpMethod = method
    #if arch(arm64)
    let arch = "arm64"
    #else
    let arch = "x86_64"
    #endif
    let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "1"
    request.setValue("ZuujisFinder/\(version) (macOS; \(arch))", forHTTPHeaderField: "User-Agent")
    return request
}

func oauth(_ endpoint: String, _ fields: [String: String], _ transport: Transport) throws -> Data {
    var request = try hubRequest("/oauth/" + endpoint, "POST")
    request.httpBody = Data(queryString(fields).utf8)
    request.setValue("application/x-www-form-urlencoded", forHTTPHeaderField: "Content-Type")
    let reply = try transport.send(request, upload: nil, download: nil)
    if reply.status == 200 { return reply.data }
    struct Failure: Decodable { let error: String }
    if (try? JSONDecoder().decode(Failure.self, from: reply.data).error) == "invalid_grant" { throw Fault.invalid_grant }
    throw Fault.unavailable
}

struct API {
    let transport: Transport
    let access: (String?) throws -> String

    func call<T: Decodable>(_ path: String, _ body: [String: Any]? = nil, method: String? = nil) throws -> T {
        var request = try hubRequest("/api/v1/storage/" + path, method ?? (body == nil ? "GET" : "POST"))
        if let body {
            request.httpBody = try JSONSerialization.data(withJSONObject: body)
            try check((request.httpBody?.count ?? 0) <= 65536, .too_large)
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        var token = try access(nil)
        for attempt in 0...1 {
            request.setValue("Bearer " + token, forHTTPHeaderField: "Authorization")
            let reply = try transport.send(request, upload: nil, download: nil)
            if (200..<300).contains(reply.status) {
                return try JSONDecoder().decode(T.self, from: reply.status == 204 ? Data("{}".utf8) : reply.data)
            }
            if reply.status == 401 && attempt == 0 {
                token = try access(token)
                continue
            }
                let json = try? JSONSerialization.jsonObject(with: reply.data) as? [String: Any]
                let error = json?["error"] as? [String: Any]
                throw Fault(rawValue: error?["code"] as? String ?? "") ?? .unavailable
        }
        throw Fault.unauthorized
    }

    func step(_ signed: Signed, method: String, upload: URL? = nil, download: URL? = nil, range: String? = nil) throws -> Reply {
        let url = signed.url
        try check(signed.method == method && url.scheme == "https" && url.host?.isEmpty == false && url.user == nil && url.password == nil)
        guard let expires = timestamp(signed.expires_at), expires > Date() else { throw Fault.expired }
        var request = URLRequest(url: url)
        request.httpMethod = method
        for (key, value) in signed.headers {
            try check(!["authorization", "cookie", "proxy-authorization", "host"].contains(key.lowercased()))
            try check(key.rangeOfCharacter(from: .controlCharacters) == nil && value.rangeOfCharacter(from: .controlCharacters) == nil)
            request.setValue(value, forHTTPHeaderField: key)
        }
        if let range { request.setValue(range, forHTTPHeaderField: "Range") }
        let reply = try transport.send(request, upload: upload, download: download)
        if reply.status == 412 { throw Fault.changed }
        if reply.status == 403 && Date() >= expires { throw Fault.expired }
        try check((200..<300).contains(reply.status), .unavailable)
        return reply
    }
}
