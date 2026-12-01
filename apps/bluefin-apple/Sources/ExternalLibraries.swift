import Foundation
import SwiftUI

struct ExternalLibraryDescriptor: Codable, Hashable, Sendable {
    let kind: String
    let url: String
    var title: String? = nil
    var fields: [String: Any] {
        var result: [String: Any] = ["kind": kind, "url": url]
        if let title { result["title"] = title }
        return result
    }
}
struct SavedExternalLibrary: Codable, Hashable, Sendable, Identifiable {
    let id: String
    let descriptor: ExternalLibraryDescriptor
}
struct ExternalLibraryInspection: Decodable, Sendable {
    let schema: Int
    let descriptor: ExternalLibraryDescriptor
    let source: FreeLibrarySource
}
enum ExternalLibraryPreferences {
    static let key = "bluefin.freeLibraries.externalSources"
    static func decode(_ raw: String) -> [SavedExternalLibrary] {
        guard let data = raw.data(using: .utf8), data.count <= 262_144,
              let entries = try? JSONDecoder().decode([SavedExternalLibrary].self, from: data),
              entries.count <= 64, Set(entries.map(\.id)).count == entries.count else { return [] }
        return entries
    }
    static func saved(in preferences: UserDefaults = .standard) -> [SavedExternalLibrary] {
        decode(preferences.string(forKey: key) ?? "[]")
    }
    static func adding(_ entry: SavedExternalLibrary, to raw: String) throws -> String {
        guard let data = raw.data(using: .utf8), data.count <= 262_144,
              (try? JSONDecoder().decode([SavedExternalLibrary].self, from: data)) != nil else {
            throw BluefinError.message("Saved source settings could not be read. They have been preserved.")
        }
        var entries = decode(raw)
        guard !entries.contains(where: { $0.id == entry.id }) else {
            throw BluefinError.message("This source is already in your libraries.")
        }
        guard entries.count < 64 else { throw BluefinError.message("Remove a source before adding another.") }
        entries.append(entry)
        let encoded = try JSONEncoder().encode(entries)
        guard encoded.count <= 262_144, let result = String(data: encoded, encoding: .utf8) else {
            throw BluefinError.message("The source could not be saved.")
        }
        return result
    }
    static func removing(_ id: String, from raw: String) -> String {
        let entries = decode(raw).filter { $0.id != id }
        return (try? JSONEncoder().encode(entries)).flatMap { String(data: $0, encoding: .utf8) } ?? raw
    }
}

struct AddExternalLibraryView: View {
    @Environment(\.dismiss) private var dismiss
    @AppStorage(ExternalLibraryPreferences.key) private var saved = "[]"
    @AppStorage("publicCatalogCountry") private var country = PublicCatalogRegion.initial
    @State private var kind: String
    @State private var address = ""
    @State private var name = ""
    @State private var adding = false
    @State private var failure: String?
    @State private var task: Task<Void, Never>?
    init(kind: String = "rss") { _kind = State(initialValue: kind) }
    private let kinds = [("rss", "Podcast or media feed"), ("opds", "Book catalog"),
                         ("m3u", "Live TV playlist (M3U)"),
                         ("peertube", "PeerTube"), ("catalog", "Public media catalog"),
                         ("website", "Library or website"), ("youtube", "YouTube")]
    var body: some View {
        BluefinForm {
            Section {
                Picker("Source type", selection: $kind) {
                    ForEach(kinds, id: \.0) { entry in Text(entry.1).tag(entry.0) }
                }
                TextField(kind == "youtube" ? "YouTube link or ID" : "Public HTTPS address", text: $address)
                    .autocorrectionDisabled()
                    .accessibilityIdentifier("externalLibraryURL")
                TextField("Name (optional)", text: $name)
                    .accessibilityIdentifier("externalLibraryName")
            } footer: {
                Text("Add a public feed, book catalog, live TV playlist, or YouTube video, playlist, or channel. Private libraries connect through Your servers.")
            }
            Section {
                Button(adding ? "Adding source…" : "Add source") {
                    task?.cancel(); adding = true; failure = nil
                    task = Task {
                        defer { adding = false }
                        do {
                            var input = address.trimmingCharacters(in: .whitespacesAndNewlines)
                            if kind == "youtube", !input.hasPrefix("https://") {
                                if let source = try? await YouTubePublicSource.parse(input) {
                                    input = source.watchUrl.absoluteString
                                } else {
                                    try Task.checkCancellation()
                                    input = try await YouTubePublicSelection.parse(input).watchUrl.absoluteString
                                }
                            }
                            let draft = ExternalLibraryDescriptor(kind: kind, url: input,
                                title: name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : name.trimmingCharacters(in: .whitespacesAndNewlines))
                            let result: ExternalLibraryInspection = try await FreeLibraryAPI.request("externalSourceInspect",
                                fields: ["source": draft.fields, "country": PublicCatalogRegion.codes.contains(country) ? country : "unselected"])
                            try Task.checkCancellation()
                            guard result.schema == 1, result.source.id.hasPrefix("custom-") else {
                                throw BluefinError.message("This public source could not be added.")
                            }
                            saved = try ExternalLibraryPreferences.adding(.init(id: result.source.id, descriptor: result.descriptor), to: saved)
                            dismiss()
                        } catch { if !Task.isCancelled { failure = error.localizedDescription } }
                    }
                }.disabled(adding || address.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityIdentifier("addExternalLibrary")
                if let failure { Text(failure).foregroundStyle(BluefinStyle.secondaryText) }
            }
        }
        .navigationTitle("Add a source").bluefinBackNavigation()
        .onDisappear { task?.cancel(); task = nil }
    }
}
