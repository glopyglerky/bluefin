import Foundation
import Combine
import SwiftUI

enum SportsDiscoveryFollowingError: LocalizedError, Equatable {
    case invalid, limit, deviceBudget, accountBudget, conflict, storage
    var errorDescription: String? {
        switch self {
        case .invalid: return "These saved choices could not be read safely. Reload following before changing them."
        case .limit: return "You can save up to 256 teams, athletes, and rosters. Remove a choice before adding another."
        case .deviceBudget: return "These choices exceed this device's storage limit. Remove a choice before adding another."
        case .accountBudget: return "These choices exceed the account preference limit. Remove a choice before adding another."
        case .conflict: return "Following changed while this page was open. Reload to keep the latest choices."
        case .storage: return "Following could not be saved on this device. Your previous choice is still shown."
        }
    }
}

struct SportsDiscoveryFollowChoice: Identifiable {
    let target: SportsFollowTarget
    let name: String
    let competitionName: String
    var id: String { target.sortKey }
}

/// Display names never replace the provider identity used by following or navigation.
enum SportsDiscoveryFollowing {
    static let maximumTargets = 256
    static let deviceByteLimit = 32_768
    static let accountByteLimit = 60_000
    static let nameKey = "bluefin.sports.discoveryFollowingNames.v1"

    static func legacyTarget(_ value: String) -> SportsFollowTarget? {
        let parts = value.split(separator: ":", omittingEmptySubsequences: false)
        let leagues = ["nhl": "espn:hockey:nhl", "nfl": "espn:football:nfl",
            "nba": "espn:basketball:nba", "mlb": "espn:baseball:mlb", "wnba": "espn:basketball:wnba",
            "epl": "espn:soccer:eng.1", "mls": "espn:soccer:usa.1"]
        guard parts.count == 3, parts[0] == "espn", let competition = leagues[String(parts[1])],
              SportsDiscoveryValidation.numericID(String(parts[2])) else { return nil }
        return SportsFollowTarget(competitionId: competition, participantKind: "team", participantId: String(parts[2]))
    }

    static func targets(_ preferences: SportsPreferences) -> Set<SportsFollowTarget> {
        Set((preferences.followTargets ?? []).filter(\.valid)).union(preferences.teams.compactMap(legacyTarget))
    }

    static func validate(_ preferences: SportsPreferences) throws {
        let sets = [preferences.sports, preferences.leagues, preferences.conferences, preferences.teams, preferences.players]
        guard preferences.schema == 1, preferences.home || preferences.away,
              sets.allSatisfy({ $0.count <= maximumTargets && $0.allSatisfy { !$0.isEmpty && $0.utf8.count <= 128 } }),
              (preferences.followTargets ?? []).allSatisfy(\.valid) else {
            throw SportsDiscoveryFollowingError.invalid
        }
        let otherTeams = preferences.teams.filter { legacyTarget($0) == nil }.count
        guard targets(preferences).count + otherTeams <= maximumTargets else {
            throw SportsDiscoveryFollowingError.limit
        }
    }

    static func encoded(_ preferences: SportsPreferences, onDevice: Bool) throws -> Data {
        try validate(preferences)
        let data = try JSONEncoder().encode(preferences)
        guard data.count <= (onDevice ? deviceByteLimit : accountByteLimit) else {
            throw (onDevice ? SportsDiscoveryFollowingError.deviceBudget : SportsDiscoveryFollowingError.accountBudget)
        }
        return data
    }

    static func decodedDevice(_ data: Data) throws -> SportsPreferences {
        if data.isEmpty { return SportsPreferences.emptyDeviceFollowing }
        guard data.count <= deviceByteLimit,
              let value = try? JSONDecoder().decode(SportsPreferences.self, from: data) else {
            throw SportsDiscoveryFollowingError.invalid
        }
        try validate(value)
        return value
    }

    static func changed(_ preferences: SportsPreferences, target: SportsFollowTarget?, selected: Bool) throws -> SportsPreferences {
        guard target?.valid ?? true else { throw SportsDiscoveryFollowingError.invalid }
        var next = preferences
        var typed = next.followTargets ?? []
        // A legacy team has one authoritative key. Keeping a duplicate typed
        // record would undo an Unfollow made in the existing seven-league UI.
        for value in typed {
            if let key = value.legacyTeamKey {
                next.teams.insert(key)
            }
        }
        typed = typed.filter { $0.legacyTeamKey == nil }
        if let target {
            if let key = target.legacyTeamKey {
                if selected { next.teams.insert(key) } else { next.teams.remove(key) }
            } else if selected { typed.insert(target) } else { typed.remove(target) }
        } else {
            typed = []
            next.teams = next.teams.filter { legacyTarget($0) == nil }
        }
        next.followTargets = typed // An explicit empty array clears typed choices on the server.
        try validate(next)
        return next
    }

    static func choices(competitionId: String, competitionName: String,
                        participant: SportsDiscoveryParticipant) -> [SportsDiscoveryFollowChoice] {
        guard SportsDiscoveryValidation.competition(competitionId), participant.valid else { return [] }
        var result = [SportsDiscoveryFollowChoice(target: SportsFollowTarget(competitionId: competitionId,
            participantKind: participant.kind, participantId: participant.id),
            name: participant.name, competitionName: competitionName)]
        if participant.kind == "roster" {
            for member in participant.members {
                guard let id = member.id, SportsDiscoveryValidation.identifier(id) else { continue }
                let target = SportsFollowTarget(competitionId: competitionId, participantKind: "athlete", participantId: id)
                if !result.contains(where: { $0.target == target }) {
                    result.append(SportsDiscoveryFollowChoice(target: target, name: member.name, competitionName: competitionName))
                }
            }
        }
        return result
    }

    static func request(for target: SportsFollowTarget, date: String) throws -> SportsDiscoveryRequest {
        guard target.valid, SportsDiscoveryValidation.date(date) else { throw SportsDiscoveryFollowingError.invalid }
        return SportsDiscoveryRequest(operation: .competition, competitionId: target.competitionId, date: date)
    }
}

struct SportsDiscoveryFollowingStorage {
    var read: () throws -> Data
    var write: (Data) throws -> Void
    var readNames: () -> Data
    var writeNames: (Data) -> Void

    static let live = defaults(.standard)

    static func defaults(_ defaults: UserDefaults) -> SportsDiscoveryFollowingStorage {
        SportsDiscoveryFollowingStorage(read: {
            guard let stored = defaults.object(forKey: SportsPreferences.deviceFollowingKey) else { return Data() }
            guard let data = stored as? Data else { throw SportsDiscoveryFollowingError.invalid }
            return data
        }, write: { defaults.set($0, forKey: SportsPreferences.deviceFollowingKey) },
        readNames: { defaults.data(forKey: SportsDiscoveryFollowing.nameKey) ?? Data() },
        writeNames: { defaults.set($0, forKey: SportsDiscoveryFollowing.nameKey) })
    }
}

@MainActor final class SportsDiscoveryFollowingStore: ObservableObject {
    @Published private(set) var preferences: SportsPreferences?
    @Published private(set) var saving = false
    @Published private(set) var failure: String?
    @Published private(set) var reloadRequired = false
    @Published private(set) var names: [String: Name] = [:]
    struct Name: Codable {
        let target: SportsFollowTarget
        let participant: String
        let competition: String
        var valid: Bool {
            target.valid && SportsDiscoveryValidation.text(participant, limit: 256)
                && SportsDiscoveryValidation.text(competition, limit: 256)
        }
    }
    private let storage: SportsDiscoveryFollowingStorage
    private var context: UUID?
    private var account: String?
    private var accountGeneration: UUID?
    private var etag: String?
    private var deviceSnapshot = Data()
    private var generation = UUID()

    init(storage: SportsDiscoveryFollowingStorage = .live) {
        self.storage = storage
        let data = storage.readNames()
        if data.count <= 65_536, let decoded = try? JSONDecoder().decode([String: Name].self, from: data),
           decoded.count <= 256 {
            names = decoded.filter { $0.key == $0.value.target.sortKey && $0.value.valid }
        }
    }

    var targets: [SportsFollowTarget] {
        preferences.map { SportsDiscoveryFollowing.targets($0).sorted { $0.sortKey < $1.sortKey } } ?? []
    }
    var exceedsAutomaticActivityLimit: Bool { targets.count > 48 }
    var canChange: Bool { preferences != nil && !saving && !reloadRequired }
    func contains(_ target: SportsFollowTarget) -> Bool { targets.contains(target) }

    func isBound(sports: SportsStore, session: AccountSession?, context: UUID) -> Bool {
        self.context == context && account == session.map(OfflineLibrary.identity)
            && accountGeneration == sports.accountGeneration
    }

    func invalidate() {
        generation = UUID(); context = nil; account = nil; accountGeneration = nil; etag = nil
        preferences = nil; saving = false; failure = nil; reloadRequired = false; deviceSnapshot = Data()
    }

    /// Captures a draft revision; background refreshes cannot promote it.
    func capture(sports: SportsStore, session: AccountSession?, context: UUID) {
        guard !saving else { return }
        let identity = session.map(OfflineLibrary.identity)
        if self.context != context || account != identity { invalidate() }
        do {
            let next: SportsPreferences
            let revision: String?
            if session != nil {
                guard let saved = sports.saved, saved.etag == "\"\(saved.version)\"" else {
                    throw SportsPreferenceError.revisionRequired
                }
                next = saved.preferences; revision = saved.etag
                _ = try SportsDiscoveryFollowing.encoded(next, onDevice: false)
            } else {
                deviceSnapshot = try storage.read()
                next = try SportsDiscoveryFollowing.decodedDevice(deviceSnapshot); revision = nil
            }
            self.context = context; account = identity; accountGeneration = sports.accountGeneration
            etag = revision; preferences = next; failure = nil; reloadRequired = false; generation = UUID()
        } catch {
            failure = error.localizedDescription; reloadRequired = true
        }
    }

    func markDeviceChange(_ data: Data, signedIn: Bool) {
        guard !signedIn, preferences != nil, !saving, data != deviceSnapshot else { return }
        reloadRequired = true; failure = SportsDiscoveryFollowingError.conflict.localizedDescription
    }

    func change(_ choice: SportsDiscoveryFollowChoice?, selected: Bool, sports: SportsStore,
                session: AccountSession?, context: UUID, current: @escaping () -> Bool) async {
        _ = await persist({ try SportsDiscoveryFollowing.changed($0, target: choice?.target, selected: selected) },
            choice: choice, selected: selected, sports: sports, session: session, context: context, current: current)
    }

    /// The legacy editor keeps an editable draft but saves through the same captured revision.
    @discardableResult
    func saveDraft(_ draft: SportsPreferences, sports: SportsStore, session: AccountSession?,
                   context: UUID, current: @escaping () -> Bool) async -> Bool {
        await persist({ _ in draft }, choice: nil, selected: false, sports: sports,
            session: session, context: context, current: current)
    }

    private func persist(_ proposed: (SportsPreferences) throws -> SportsPreferences,
                         choice: SportsDiscoveryFollowChoice?, selected: Bool, sports: SportsStore,
                         session: AccountSession?, context: UUID, current: @escaping () -> Bool) async -> Bool {
        guard let previous = preferences, canChange, self.context == context,
              account == session.map(OfflineLibrary.identity), current(), !Task.isCancelled else { return false }
        let ticket = generation
        let sourceGeneration = accountGeneration
        saving = true; failure = nil
        defer { if generation == ticket { saving = false } }
        do {
            let next = try proposed(previous)
            let data = try SportsDiscoveryFollowing.encoded(next, onDevice: session == nil)
            guard sourceGeneration == sports.accountGeneration else { throw SportsDiscoveryFollowingError.conflict }
            if let session {
                guard let etag else { throw SportsDiscoveryFollowingError.conflict }
                try await sports.save(next, session: session, expectedETag: etag)
                try Task.checkCancellation()
                guard generation == ticket, current(), sourceGeneration == sports.accountGeneration,
                      let saved = sports.saved else { return false }
                _ = try SportsDiscoveryFollowing.encoded(saved.preferences, onDevice: false)
                guard saved.preferences == next else { throw SportsDiscoveryFollowingError.conflict }
                preferences = saved.preferences; self.etag = saved.etag
            } else {
                let before = deviceSnapshot
                guard try storage.read() == before else { throw SportsDiscoveryFollowingError.conflict }
                do {
                    try storage.write(data)
                    guard try storage.read() == data else { throw SportsDiscoveryFollowingError.storage }
                } catch {
                    // A failing writer may already have changed its in-memory value.
                    // Restore only our exact attempted bytes, never another editor's data.
                    if (try? storage.read()) == data, data != before { try? storage.write(before) }
                    throw error
                }
                guard generation == ticket, current(), sourceGeneration == sports.accountGeneration else { return false }
                preferences = next; deviceSnapshot = data
            }
            if let choice, selected, contains(choice.target) { remember(choice) }
            return true
        } catch is CancellationError {
        } catch {
            guard generation == ticket, current() else { return false }
            failure = error.localizedDescription
            reloadRequired = error is SportsPreferenceError
                || (error as? SportsDiscoveryFollowingError) == .conflict
                || (session == nil && (try? storage.read()) != deviceSnapshot)
        }
        return false
    }

    func choice(for target: SportsFollowTarget) -> SportsDiscoveryFollowChoice {
        let label = names[target.sortKey]
        return SportsDiscoveryFollowChoice(target: target,
            name: label?.participant ?? "Saved \(target.participantKind) · \(target.participantId)",
            competitionName: label?.competition ?? target.competitionId)
    }

    private func remember(_ choice: SportsDiscoveryFollowChoice) {
        let label = Name(target: choice.target, participant: choice.name, competition: choice.competitionName)
        guard label.valid else { return }
        var next = names
        next[choice.id] = label
        let followed = Set(targets.map(\.sortKey))
        next = next.filter { followed.contains($0.key) }
        while next.count > 256 || ((try? JSONEncoder().encode(next).count) ?? Int.max) > 65_536 {
            guard let key = next.keys.sorted().first(where: { $0 != choice.id }) else { break }
            next.removeValue(forKey: key)
        }
        if let data = try? JSONEncoder().encode(next), data.count <= 65_536 {
            names = next; storage.writeNames(data)
        }
    }
}

struct SportsDiscoveryFollowButton: View {
    let choice: SportsDiscoveryFollowChoice
    @ObservedObject var following: SportsDiscoveryFollowingStore
    @ObservedObject var sports: SportsStore
    @EnvironmentObject private var library: LibraryStore

    var body: some View {
        let selected = following.contains(choice.target)
        Button {
            let context = library.accountContext
            let session = library.session
            Task { await following.change(choice, selected: !selected, sports: sports, session: session,
                context: context, current: { library.accountContext == context }) }
        } label: {
            Label((selected ? "Unfollow " : "Follow ") + choice.name, systemImage: selected ? "star.fill" : "star")
                .frame(maxWidth: .infinity, alignment: .leading)
        }.buttonStyle(.bordered).disabled(!following.canChange || library.preview || sports.loading || sports.saving)
            .accessibilityIdentifier("sportsFollow-" + choice.target.sortKey)
            .accessibilityValue(selected ? "Following" : "Not following")
    }
}

struct SportsDiscoveryFollowingView: View {
    @ObservedObject var following: SportsDiscoveryFollowingStore
    @ObservedObject var sports: SportsStore
    let initialDate: String
    let reload: () async -> Void
    let openCompetition: (SportsDiscoveryFollowChoice, String) -> Void
    @EnvironmentObject private var library: LibraryStore
    @Environment(\.dismiss) private var dismiss
    @State private var date = ""
    @State private var confirmClear = false

    var body: some View {
        Form {
            Section {
                Text(library.session == nil ? "Saved on this device." : "Saved with your connected library account.")
                Text("Following uses the exact competition and participant. It does not grant access to a broadcast.")
                    .font(.caption).foregroundStyle(.secondary)
                if following.exceedsAutomaticActivityLimit {
                    Text("More than 48 selections are saved. Automatic Live Activity enrollment is disabled until 48 or fewer remain. Your saved choices and browsing are kept.")
                        .font(.callout)
                }
            }
            Section("Open events for a date") {
                TextField("YYYY-MM-DD", text: $date)
                    .accessibilityLabel("Following event date in year month day format")
                if !SportsDiscoveryValidation.date(date) { Text("Enter a valid date in YYYY-MM-DD format.").font(.caption) }
            }
            Section("Teams, athletes, and rosters") {
                if following.preferences == nil {
                    Text(sports.loading ? "Loading following…" : "Reload to load your following.")
                } else if following.targets.isEmpty {
                    Text("Open a contest in Explore sports to follow its participants.")
                }
                ForEach(following.targets, id: \.sortKey) { target in
                    let choice = following.choice(for: target)
                    VStack(alignment: .leading, spacing: 9) {
                        Text(choice.name).font(.headline)
                        Text(choice.competitionName + " · " + target.participantKind)
                            .font(.caption).foregroundStyle(.secondary)
                        Button("Open this competition") {
                            guard (try? SportsDiscoveryFollowing.request(for: target, date: date)) != nil else { return }
                            openCompetition(choice, date); dismiss()
                        }.disabled(!SportsDiscoveryValidation.date(date))
                            .accessibilityIdentifier("sportsFollowingOpen-" + target.sortKey)
                        SportsDiscoveryFollowButton(choice: choice, following: following, sports: sports)
                    }.padding(.vertical, 6)
                }
            }
            if let failure = following.failure {
                Section { Text(failure).accessibilityLabel("Following error. " + failure) }
            }
            Section {
                Button("Reload following") { Task { await reload() } }
                    .disabled(following.saving || sports.loading || sports.saving)
                if !following.targets.isEmpty {
                    Button("Clear discovered following") { confirmClear = true }
                        .disabled(!following.canChange || library.preview || sports.loading || sports.saving)
                }
            }
        }
        .navigationTitle("Following")
        .bluefinScreenSurface()
        .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        .onAppear { if date.isEmpty { date = initialDate } }
        .onChange(of: library.accountContext) { _ in dismiss() }
        .confirmationDialog("Clear discovered following?", isPresented: $confirmClear, titleVisibility: .visible) {
            Button("Clear following") {
                let context = library.accountContext
                let session = library.session
                Task { await following.change(nil, selected: false, sports: sports, session: session,
                    context: context, current: { library.accountContext == context }) }
            }
        } message: {
            Text("This removes discovered teams, athletes, and rosters. Other sports settings and guide choices are kept.")
        }
    }
}
