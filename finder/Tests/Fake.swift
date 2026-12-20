import Foundation

struct Sent {
    let method: String
    let url: URL
    let headers: [String: String]
    let body: [String: Any]
    let upload: Data?
}

struct Answer {
    var status = 200
    var body = Data()
    var headers: [String: String] = [:]

    static func json(_ text: String, _ status: Int = 200) -> Answer {
        Answer(status: status, body: Data(text.utf8))
    }

    static func error(_ status: Int, _ code: String) -> Answer {
        json(#"{"error":{"code":"\#(code)","message":"example"}}"#, status)
    }
}

// Answers requests in order and keeps what was sent.
final class Fake: Transport {
    var sent: [Sent] = []
    var answers: [Answer]

    init(_ answers: [Answer] = []) {
        self.answers = answers
    }

    func send(_ request: URLRequest, upload: URL?, download: URL?) throws -> Reply {
        guard let url = request.url, !answers.isEmpty else { throw Fault.unavailable }
        let body = request.httpBody.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] } ?? [:]
        sent.append(Sent(method: request.httpMethod ?? "", url: url, headers: request.allHTTPHeaderFields ?? [:], body: body,
                         upload: try upload.map { try Data(contentsOf: $0) }))
        let answer = answers.removeFirst()
        let response = HTTPURLResponse(url: url, statusCode: answer.status, httpVersion: nil, headerFields: answer.headers)!
        if let download, (200..<300).contains(answer.status) {
            try answer.body.write(to: download)
            return Reply(data: Data(), response: response)
        }
        return Reply(data: answer.body, response: response)
    }
}
