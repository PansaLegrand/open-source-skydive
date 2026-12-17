// Invoked only by explicit local development setup. Key material comes from
// OpenSSL over a pipe. No key is saved in the repo or installed app.
import Foundation
import Security

func check(_ code: OSStatus) {
    if code != errSecSuccess {
        fputs("Signing identity import failed (Keychain error \(code)).\n", stderr)
        exit(1)
    }
}

guard CommandLine.arguments.count == 2 else { exit(1) }
var login: SecKeychain?
check(SecKeychainOpen(CommandLine.arguments[1], &login))
var signer: SecTrustedApplication?
check(SecTrustedApplicationCreateFromPath("/usr/bin/codesign", &signer))
guard let login, let signer else { exit(1) }
var access: SecAccess?
check(SecAccessCreate("Open Source Skydive Local Preview" as CFString, [signer] as CFArray, &access))
guard let access else { exit(1) }

let data = FileHandle.standardInput.readDataToEndOfFile()
guard !data.isEmpty, data.count < 65536 else { exit(1) }
let usage = [kSecAttrCanSign] as CFArray
let attributes = [kSecAttrIsPermanent, kSecAttrIsSensitive] as CFArray
var parameters = SecItemImportExportKeyParameters()
parameters.version = UInt32(SEC_KEY_IMPORT_EXPORT_PARAMS_VERSION)
parameters.accessRef = Unmanaged.passUnretained(access)
parameters.keyUsage = Unmanaged.passUnretained(usage)
parameters.keyAttributes = Unmanaged.passUnretained(attributes)
var format = SecExternalFormat.formatPEMSequence
var type = SecExternalItemType.itemTypeAggregate
withExtendedLifetime((access, usage, attributes)) {
    check(SecItemImport(data as CFData, nil, &format, &type, [], &parameters, login, nil))
}
