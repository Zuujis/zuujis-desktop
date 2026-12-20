import Foundation

struct DomainID {
    let generation: UUID
    let connection: String

    var raw: String {
        generation.uuidString + "." + Data(connection.utf8).base64EncodedString()
            .replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "+", with: "-")
    }

    init(_ generation: UUID, _ connection: String) {
        self.generation = generation
        self.connection = connection
    }

    init(_ raw: String) throws {
        let pieces = raw.split(separator: ".", maxSplits: 1)
        guard pieces.count == 2, let uuid = UUID(uuidString: String(pieces[0])) else { throw Fault.not_found }
        let text = pieces[1].replacingOccurrences(of: "_", with: "/").replacingOccurrences(of: "-", with: "+")
        guard let data = Data(base64Encoded: text), let id = String(data: data, encoding: .utf8), !id.isEmpty else { throw Fault.not_found }
        self.init(uuid, id)
        try check(self.raw == raw, .not_found)
    }
}

extension Group {
    func catalog(_ generation: UUID) -> URL {
        dir.appendingPathComponent(generation.uuidString + ".json")
    }
}
