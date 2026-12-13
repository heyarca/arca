#if os(macOS)
import CryptoKit
import Darwin
import Foundation

extension MacHandoffArchive {
    private enum ReadError: Error { case missing }

    struct Writer {
        let directory: URL
        let makeID: () -> UUID
        private(set) var members: [Member] = []
        private var total: Int64 = 0

        init(directory: URL, makeID: @escaping () -> UUID) {
            self.directory = directory
            self.makeID = makeID
        }

        mutating func add(data: Data, kind: Member.Kind, name: String) throws -> UUID {
            let id = makeID()
            let member = Member(id: id.uuidString, size: Int64(data.count), sha256: hex(SHA256.hash(data: data)),
                                kind: kind, name: displayName(name))
            guard member.size <= member.sizeLimit, total + member.size <= Limits.total,
                  members.count < Limits.itemCount else { throw Failure.archiveTooLarge }
            try data.write(to: directory.appendingPathComponent(id.uuidString), options: .withoutOverwriting)
            members.append(member)
            total += member.size
            return id
        }

        mutating func add(path: [String], under root: URL, kind: Member.Kind, name: String) throws -> UUID? {
            let input: FileHandle
            do { input = try openFile(path, under: root) }
            catch ReadError.missing { return nil }
            defer { try? input.close() }
            let id = makeID()
            guard members.count < Limits.itemCount else { throw Failure.archiveTooLarge }
            let result = try copy(input, to: directory.appendingPathComponent(id.uuidString),
                                  limit: min(Limits.asset, Limits.total - total))
            members.append(Member(id: id.uuidString, size: result.size, sha256: result.sha256,
                                  kind: kind, name: displayName(name)))
            total += result.size
            return id
        }
    }

    static func displayName(_ name: String) -> String {
        let disallowed = CharacterSet.controlCharacters.union(CharacterSet(charactersIn: "/\\:"))
        let cleaned = name.components(separatedBy: disallowed).joined(separator: "_")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleaned.isEmpty, cleaned != ".", cleaned != ".." else { return "Imported file" }
        return String(decoding: cleaned.utf16.prefix(512), as: UTF16.self)
    }

    static func pathParts(_ path: String) throws -> [String] {
        let parts = path.components(separatedBy: "/")
        guard !path.contains("\\"), !path.contains(":"), !path.utf8.contains(0),
              parts.allSatisfy({ !$0.isEmpty && $0 != "." && $0 != ".." && !$0.hasPrefix(".") }) else {
            throw Failure.unsafePath
        }
        return parts
    }

    static func vaultPath(_ path: String, in vault: URL) throws -> [String]? {
        let prefix = vault.path.hasSuffix("/") ? vault.path : vault.path + "/"
        guard path.hasPrefix(prefix) else { return nil }
        return try pathParts(String(path.dropFirst(prefix.count)))
    }

    static func withNewDirectory(_ destination: URL, operation: (URL) throws -> Void) throws {
        guard destination.isFileURL else { throw Failure.unsafePath }
        let name = destination.lastPathComponent
        guard try pathParts(name).count == 1 else { throw Failure.unsafePath }
        let parent = destination.deletingLastPathComponent().resolvingSymlinksInPath()
        let final = parent.appendingPathComponent(name, isDirectory: true)
        var info = stat()
        guard lstat(final.path, &info) != 0 else { throw Failure.destinationExists }
        guard errno == ENOENT else { throw ioError() }
        let staging = parent.appendingPathComponent(".arca-handoff-\(UUID().uuidString)", isDirectory: true)
        guard mkdir(staging.path, 0o700) == 0 else { throw ioError() }
        var published = false
        defer { if !published { try? FileManager.default.removeItem(at: staging) } }
        try operation(staging)
        guard renamex_np(staging.path, final.path, UInt32(RENAME_EXCL)) == 0 else {
            if errno == EEXIST || errno == ENOTEMPTY { throw Failure.destinationExists }
            throw ioError()
        }
        published = true
    }

    static func requiredData(_ path: [String], under root: URL, limit: Int64) throws -> Data {
        let handle = try requiredFile(path, under: root)
        defer { try? handle.close() }
        guard try status(handle.fileDescriptor).st_size <= limit else { throw Failure.archiveTooLarge }
        let data = try handle.read(upToCount: Int(limit + 1)) ?? Data()
        guard data.count <= limit else { throw Failure.archiveTooLarge }
        return data
    }

    static func verifiedData(_ member: Member, under root: URL) throws -> Data {
        let data = try requiredData([member.id], under: root, limit: member.size)
        guard data.count == member.size, hex(SHA256.hash(data: data)) == member.sha256 else {
            throw Failure.invalidArchive
        }
        return data
    }

    static func verifiedCopy(_ member: Member, under root: URL, to destination: URL) throws {
        let input = try requiredFile([member.id], under: root)
        defer { try? input.close() }
        guard try status(input.fileDescriptor).st_size == member.size else { throw Failure.invalidArchive }
        let result = try copy(input, to: destination, limit: member.size)
        guard result.size == member.size, result.sha256 == member.sha256 else { throw Failure.invalidArchive }
    }

    private static func requiredFile(_ path: [String], under root: URL) throws -> FileHandle {
        do { return try openFile(path, under: root) }
        catch ReadError.missing { throw Failure.invalidArchive }
    }

    /// Open each component relative to its directory descriptor. A file cannot
    /// redirect the read to another account through a symlink or a path race.
    private static func openFile(_ path: [String], under root: URL) throws -> FileHandle {
        guard root.isFileURL else { throw Failure.unsafePath }
        let directoryFlags = O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC
        var directory = open(root.path, directoryFlags)
        guard directory >= 0 else { throw ioError(allowMissing: true) }
        defer { _ = close(directory) }
        for part in path.dropLast() {
            let next = openat(directory, part, directoryFlags)
            guard next >= 0 else { throw ioError(allowMissing: true) }
            _ = close(directory)
            directory = next
        }
        let fd = openat(directory, path.last!, O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK)
        guard fd >= 0 else { throw ioError(allowMissing: true) }
        do {
            let info = try status(fd)
            guard info.st_mode & S_IFMT == S_IFREG else { throw Failure.unsafePath }
            return FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        } catch {
            _ = close(fd)
            throw error
        }
    }

    private static func status(_ fd: Int32) throws -> stat {
        var info = stat()
        guard fstat(fd, &info) == 0 else { throw ioError() }
        return info
    }

    private static func copy(_ input: FileHandle, to destination: URL, limit: Int64) throws -> (size: Int64, sha256: String) {
        defer { try? input.close() }
        let before = try status(input.fileDescriptor)
        guard before.st_size <= limit else { throw Failure.archiveTooLarge }
        let fd = open(destination.path, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0o600)
        guard fd >= 0 else { throw ioError() }
        let output = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        defer { try? output.close() }
        var hash = SHA256()
        var size: Int64 = 0
        while let data = try input.read(upToCount: 1_048_576), !data.isEmpty {
            size += Int64(data.count)
            guard size <= limit else { throw Failure.archiveTooLarge }
            try output.write(contentsOf: data)
            hash.update(data: data)
        }
        let after = try status(input.fileDescriptor)
        guard before.st_size == size, after.st_size == size,
              before.st_mtimespec.tv_sec == after.st_mtimespec.tv_sec,
              before.st_mtimespec.tv_nsec == after.st_mtimespec.tv_nsec else { throw Failure.incompleteSnapshot }
        try output.close()
        return (size, hex(hash.finalize()))
    }

    private static func hex(_ digest: SHA256.Digest) -> String {
        digest.map { String(format: "%02x", $0) }.joined()
    }

    private static func ioError(allowMissing: Bool = false) -> Error {
        let code = errno
        if allowMissing && code == ENOENT { return ReadError.missing }
        if code == ENOTDIR || code == ELOOP { return Failure.unsafePath }
        return NSError(domain: NSPOSIXErrorDomain, code: Int(code))
    }
}
#endif
