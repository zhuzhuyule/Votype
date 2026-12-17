import Contacts
import Foundation

struct ContactsResult: Encodable {
    let ok: Bool
    let names: [String]
    let error: String?
}

@main
struct VotypeContactsMain {
    static func emit(_ result: ContactsResult) -> Never {
        let encoder = JSONEncoder()
        if let data = try? encoder.encode(result),
           let json = String(data: data, encoding: .utf8) {
            print(json)
        } else {
            print("{\"ok\":false,\"names\":[],\"error\":\"json_encode_failed\"}")
        }
        exit(result.ok ? 0 : 1)
    }

    static func sanitizeName(_ raw: String) -> String? {
        let cleaned = raw
            .replacingOccurrences(of: "\n", with: " ")
            .replacingOccurrences(of: "\r", with: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard cleaned.count >= 2, cleaned.count <= 32 else { return nil }
        // Exclude pure phone numbers / emails / digits
        if cleaned.contains("@") { return nil }
        let hasLetter = cleaned.unicodeScalars.contains { scalar in
            CharacterSet.letters.contains(scalar)
        }
        guard hasLetter else { return nil }
        return cleaned
    }

    static func main() {
        let args = CommandLine.arguments
        if args.contains("--self-check") {
            let status = CNContactStore.authorizationStatus(for: .contacts)
            let statusStr: String
            switch status {
            case .authorized: statusStr = "authorized"
            case .denied: statusStr = "denied"
            case .restricted: statusStr = "restricted"
            case .notDetermined: statusStr = "not_determined"
            default: statusStr = "unknown"
            }
            print("{\"ok\":true,\"helper\":\"VotypeContacts\",\"authorization\":\"\(statusStr)\"}")
            exit(0)
        }

        let store = CNContactStore()
        let sema = DispatchSemaphore(value: 0)
        var granted = false
        var accessErr: Error?

        let currentStatus = CNContactStore.authorizationStatus(for: .contacts)
        if currentStatus == .authorized {
            granted = true
        } else if currentStatus == .denied || currentStatus == .restricted {
            emit(ContactsResult(
                ok: false,
                names: [],
                error: "通讯录访问权限未开启，请在「系统设置 → 隐私与安全性 → 通讯录」中允许 Votype 访问"
            ))
        } else {
            store.requestAccess(for: .contacts) { ok, err in
                granted = ok
                accessErr = err
                sema.signal()
            }
            _ = sema.wait(timeout: .now() + 20)
        }

        guard granted else {
            let msg = accessErr?.localizedDescription ?? "未获得通讯录读取授权"
            emit(ContactsResult(ok: false, names: [], error: msg))
        }

        let keys: [CNKeyDescriptor] = [
            CNContactFormatter.descriptorForRequiredKeys(for: .fullName),
            CNContactGivenNameKey as CNKeyDescriptor,
            CNContactFamilyNameKey as CNKeyDescriptor,
            CNContactMiddleNameKey as CNKeyDescriptor,
            CNContactNicknameKey as CNKeyDescriptor,
        ]
        let req = CNContactFetchRequest(keysToFetch: keys)
        var seen = Set<String>()
        var names: [String] = []

        do {
            try store.enumerateContacts(with: req) { contact, _ in
                if let formatted = CNContactFormatter.string(from: contact, style: .fullName),
                   let clean = sanitizeName(formatted),
                   seen.insert(clean.lowercased()).inserted {
                    names.append(clean)
                }
                if let nick = sanitizeName(contact.nickname),
                   seen.insert(nick.lowercased()).inserted {
                    names.append(nick)
                }
            }
        } catch {
            emit(ContactsResult(ok: false, names: [], error: "读取通讯录失败：\(error.localizedDescription)"))
        }

        names.sort()
        emit(ContactsResult(ok: true, names: names, error: nil))
    }
}
