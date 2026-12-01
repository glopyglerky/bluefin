import SwiftUI

struct SportsSettingsView: View {
    @ObservedObject var sports: SportsStore
    @StateObject private var following = SportsDiscoveryFollowingStore()
    @EnvironmentObject private var store: LibraryStore
    @State private var preferences: SportsPreferences?
    @State private var revision: String?
    @State private var saving = false
    @State private var failure: String?
    @State private var reloadRequired = false
    @State private var draftAccount: String?
    @State private var followingLoadContext: UUID?
    @State private var saveTicket = UUID()
    @State private var saveTask: Task<Void, Never>?
    @State private var visible = false
    @State private var league = SportsScoreLeague.nhl
    @State private var teamQuery = ""
    @State private var directory: [SportsScoreTeam] = []
    @State private var directoryLoading = false
    @State private var directoryFailed = false
    @State private var directoryRetry = 0
    @AppStorage(SportsPreferences.deviceFollowingKey) private var deviceFollowing = Data()
    #if os(iOS) && !targetEnvironment(macCatalyst)
    @AppStorage("bluefin.sports.automaticLiveActivities") private var followedLiveActivities = false
    @AppStorage("bluefin.sports.followedPushToStart") private var followedPushToStart = false
    #endif
    @State private var savedOnDevice = false
    private var directoryKey: String { "\(store.accountContext)|\(league.rawValue)|\(directoryRetry)" }
    private var scoreTeams: [SportsScoreTeam] {
        let query = teamQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        return directory.filter {
            query.isEmpty || $0.name.localizedStandardContains(query)
                || $0.abbreviation?.localizedStandardContains(query) == true
        }
    }
    private var account: String? { store.session.map(OfflineLibrary.identity) }
    private var teams: [SportsOption.Competitor] {
        let entries = sports.feed?.games.flatMap { $0.event?.competitors ?? [] } ?? []
        var seen = Set<String>()
        return entries.filter { seen.insert($0.id).inserted }.sorted { $0.name < $1.name }
    }
    var body: some View {
        BluefinForm {
            #if os(iOS) && !targetEnvironment(macCatalyst)
            Section {
                Toggle("Live Activities for followed teams", isOn: $followedLiveActivities)
                    .accessibilityIdentifier("followedTeamLiveActivities")
                if #available(iOS 18, *) {
                    Toggle("Start games in the background", isOn: $followedPushToStart)
                        .disabled(!followedLiveActivities)
                        .accessibilityIdentifier("followedTeamBackgroundStarts")
                }
            } footer: {
                Text("Background starts share followed team IDs with the score service. Availability depends on the service and your device’s Live Activity settings.")
            }
            #endif
            if let preferences, draftAccount == account {
                Group {
                if revision == nil {
                    Section {
                        Text(savedOnDevice ? "Following saved on this device." : "Follow teams and leagues on this device.")
                            .foregroundStyle(.secondary)
                    }
                }
                if revision != nil {
                Section {
                    Toggle("Include native Home", isOn: boolean(\.native_home))
                    Toggle("Home games", isOn: boolean(\.home))
                    Toggle("Away games", isOn: boolean(\.away))
                } footer: { Text("These choices change your sports presentation. They do not grant access to media or providers.") }
                Section {
                    Toggle("All teams", isOn: boolean(\.all_teams))
                    ForEach(teams) { team in
                        Toggle(team.name, isOn: membership(\.teams, id: team.id)).disabled(preferences.all_teams)
                    }
                    let named = Set(teams.map(\.id))
                    ForEach(preferences.teams.subtracting(named).filter { !$0.hasPrefix("espn:") }.sorted(), id: \.self) { id in
                        Toggle("Saved team · \(id)", isOn: membership(\.teams, id: id)).disabled(preferences.all_teams)
                    }
                } header: { Text("Favorite teams") } footer: {
                    Text("Teams in verified events are listed here. Saved favorites are kept. Channel guide listings are not filtered by favorites.")
                }
                }
                Section("Leagues") {
                    ForEach(SportsScoreLeague.allCases) { item in
                        followRow(item.title, choice: membership(\.leagues, id: item.preferenceKey))
                    }
                    let known = Set(SportsScoreLeague.allCases.map(\.preferenceKey))
                    ForEach(preferences.leagues.subtracting(known).sorted(), id: \.self) { id in
                        Toggle("Saved league · \(id)", isOn: membership(\.leagues, id: id))
                    }
                }
                Section("Teams by league") {
                    Picker("League", selection: $league) {
                        ForEach(SportsScoreLeague.allCases) { Text($0.title).tag($0) }
                    }
                    TextField("Find a team", text: $teamQuery)
                    ForEach(scoreTeams) { team in
                        followRow(team.displayName, choice: membership(\.teams, id: team.preferenceKey(league: league.rawValue))) {
                            HStack(spacing: 10) {
                                SportsScoreLogo(team: team).frame(width: 28, height: 28).accessibilityHidden(true)
                                Text(team.displayName)
                            }
                        }
                    }
                    if directoryLoading { ProgressView("Loading teams") }
                    else if directoryFailed { Button("Retry team list") { directoryRetry += 1 } }
                    else if scoreTeams.isEmpty { Text("No teams found for this league.").foregroundStyle(.secondary) }
                }
                if revision != nil {
                Section("Other selections") {
                    LabeledContentCompat("Sports", value: "\(preferences.sports.count)")
                    LabeledContentCompat("Conferences", value: preferences.all_conferences ? "All" : "\(preferences.conferences.count) selected")
                    LabeledContentCompat("Players", value: preferences.all_players ? "All" : "\(preferences.players.count) selected")
                    Text("Existing sport, conference, player and recording choices are preserved.").font(.footnote).foregroundStyle(.secondary)
                }
                }
                Button(saving ? "Saving…" : "Save Following") { save() }
                    .disabled(saving || sports.loading || reloadRequired || !following.canChange || (!preferences.home && !preferences.away))
                if !preferences.home && !preferences.away { Text("Select home games, away games, or both.") }
                }.disabled(reloadRequired || !following.canChange)
            } else if sports.loading { ProgressView("Loading preferences") }
            else { Text("Reload following to load your saved choices.") }
            if let failure { Text(failure).foregroundStyle(.secondary).accessibilityLabel("Preferences error. \(failure)") }
            Button(store.session == nil ? "Reload following" : "Reload server preferences") {
                Task { await reloadFollowing() }
            }.disabled(saving || sports.loading)

        }.navigationTitle("Following")
        .bluefinScreenSurface()
        .disabled(saving)
        .task(id: directoryKey) {
            let requested = directoryKey
            let selection = league
            directory = []
            directoryFailed = false
            directoryLoading = true
            defer { if directoryKey == requested { directoryLoading = false } }
            do {
                let result: [SportsScoreTeam]
                if store.session == nil {
                    result = try await PublicSportsScoreboard.teams(selection)
                } else {
                    do {
                        let standings: SportsScoreStandings = try await store.authenticated("sportsStandings",
                            fields: ["league": selection.rawValue])
                        let teams = standings.followedTeamChoices(for: selection)
                        result = teams.isEmpty ? try await PublicSportsScoreboard.teams(selection) : teams
                    } catch is CancellationError { throw CancellationError() }
                    catch {
                        try Task.checkCancellation()
                        result = try await PublicSportsScoreboard.teams(selection)
                    }
                }
                try Task.checkCancellation()
                guard requested == directoryKey else { return }
                directory = result
            } catch is CancellationError {
            } catch {
                if requested == directoryKey { directoryFailed = true }
            }
        }
        .onAppear { visible = true }
        .task(id: store.accountContext) {
            if following.preferences == nil || !following.isBound(sports: sports, session: store.session, context: store.accountContext) {
                await reloadFollowing()
            }
        }
        .onChange(of: store.accountContext) { _ in
            if !following.isBound(sports: sports, session: store.session, context: store.accountContext) {
                invalidateDraft()
            }
        }
        .onChange(of: sports.accountGeneration) { _ in
            if following.preferences != nil,
               !following.isBound(sports: sports, session: store.session, context: store.accountContext) {
                invalidateDraft()
            }
        }
        .onChange(of: sports.saved?.etag) { _ in
            if following.preferences == nil, followingLoadContext == store.accountContext {
                Task { await reloadFollowing() }
            }
        }
        .onChange(of: deviceFollowing) { data in
            following.markDeviceChange(data, signedIn: store.session != nil)
            if following.reloadRequired {
                reloadRequired = true; failure = following.failure
            }
        }
        .onDisappear {
            visible = false; saveTask?.cancel(); saveTask = nil
            saveTicket = UUID(); saving = false
        }
    }
    private func invalidateDraft() {
        saveTask?.cancel(); saveTask = nil; saveTicket = UUID()
        followingLoadContext = nil; following.invalidate()
        preferences = nil; revision = nil; failure = nil; reloadRequired = false
        draftAccount = nil; saving = false
    }
    private func reloadFollowing() async {
        let context = store.accountContext
        let session = store.session
        followingLoadContext = context
        await sports.connect(session)
        guard !Task.isCancelled, store.accountContext == context else { return }
        followingLoadContext = context
        if session == nil || sports.saved != nil || !sports.loading {
            following.capture(sports: sports, session: session, context: context)
            loadDraft()
        }
    }
    private func loadDraft() {
        preferences = following.preferences
        revision = store.session == nil ? nil : sports.saved?.etag
        draftAccount = account
        reloadRequired = following.reloadRequired; failure = following.failure
        savedOnDevice = false
    }
    private func save() {
        guard let updated = preferences, draftAccount == account, following.canChange,
              visible, !reloadRequired, !saving else { return }
        let context = store.accountContext
        let session = store.session
        let ticket = UUID(); saveTicket = ticket
        saving = true; failure = nil
        saveTask = Task {
            defer { if saveTicket == ticket { saving = false; saveTask = nil } }
            let accepted = await following.saveDraft(updated, sports: sports, session: session,
                context: context, current: { visible && store.accountContext == context && saveTicket == ticket })
            guard !Task.isCancelled, store.accountContext == context, saveTicket == ticket else { return }
            failure = following.failure; reloadRequired = following.reloadRequired
            if accepted {
                preferences = following.preferences
                revision = session == nil ? nil : sports.saved?.etag
                savedOnDevice = session == nil
            }
        }
    }
    private func followRow(_ title: String, choice: Binding<Bool>) -> some View {
        followRow(title, choice: choice) { Text(title) }
    }
    private func followRow<Content: View>(_ title: String, choice: Binding<Bool>,
                                         @ViewBuilder content: () -> Content) -> some View {
        Button {
            choice.wrappedValue.toggle()
            savedOnDevice = false
        } label: {
            HStack(spacing: 12) {
                Image(systemName: choice.wrappedValue ? "star.fill" : "star")
                    .frame(width: 26)
                content()
                Spacer(minLength: 0)
            }
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(title)
        .accessibilityValue(choice.wrappedValue ? "Following" : "Not following")
    }
    private func boolean(_ key: WritableKeyPath<SportsPreferences, Bool>) -> Binding<Bool> {
        Binding(get: { preferences?[keyPath: key] ?? false }, set: {
            guard following.canChange, !reloadRequired, draftAccount == account else { return }
            preferences?[keyPath: key] = $0
        })
    }
    private func membership(_ key: WritableKeyPath<SportsPreferences, Set<String>>, id: String) -> Binding<Bool> {
        SportsSettingsMembership.binding(preferences: $preferences, failure: $failure, key: key, id: id,
            canChange: { following.canChange && !reloadRequired && draftAccount == account })
    }
}

/// The existing editor and discovery editor must agree before either has migrated a draft.
enum SportsSettingsMembership {
    static func binding(preferences: Binding<SportsPreferences?>, failure: Binding<String?>,
                        key: WritableKeyPath<SportsPreferences, Set<String>>, id: String,
                        canChange: @escaping () -> Bool = { true }) -> Binding<Bool> {
        Binding(get: {
            guard let current = preferences.wrappedValue else { return false }
            if key == \SportsPreferences.teams, let target = SportsDiscoveryFollowing.legacyTarget(id) {
                return SportsDiscoveryFollowing.targets(current).contains(target)
            }
            return current[keyPath: key].contains(id)
        }, set: { selected in
            guard canChange(), var next = preferences.wrappedValue else { return }
            do {
                if key == \SportsPreferences.teams, let target = SportsDiscoveryFollowing.legacyTarget(id) {
                    next = try SportsDiscoveryFollowing.changed(next, target: target, selected: selected)
                } else if selected { next[keyPath: key].insert(id) }
                else { next[keyPath: key].remove(id) }
                preferences.wrappedValue = next
            } catch {
                failure.wrappedValue = error.localizedDescription
            }
        })
    }
}
