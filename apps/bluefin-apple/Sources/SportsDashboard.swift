import SwiftUI

/// Standalone destination for the parent's Sports tab or shortcut.
struct SportsGuideDashboard: View {
    @ObservedObject var sports: SportsStore
    @EnvironmentObject private var store: LibraryStore
    @State private var day = Date()
    @State private var dayOnly = false
    @State private var favoritesOnly = false
    @State private var league = ""
    @State private var zoneID = TimeZone.autoupdatingCurrent.identifier
    private var zone: TimeZone { TimeZone(identifier: zoneID) ?? .autoupdatingCurrent }
    private var games: [SportsOption] {
        SportsSchedule.sorted(sports.feed?.games ?? []).filter { option in
            (league.isEmpty || option.event?.league_name == league) &&
            (!favoritesOnly || sports.saved.map { option.matchesFavorites($0.preferences) } == true) &&
            (!dayOnly || option.scheduleDate.map { SportsSchedule.sameDay($0, as: day, timeZone: zone) } == true)
        }
    }
    private var leagues: [String] { Set(sports.feed?.games.compactMap { $0.event?.league_name } ?? []).sorted() }
    var body: some View {
        List {
            NavigationLink(destination: filters) {
                Label("Schedule filters", systemImage: "slider.horizontal.3")
            }
            scheduleResults
            SportsProviderSection(providers: sports.feed?.providers ?? [])
            Section {
                NavigationLink("Favorites and preferences", destination: SportsSettingsView(sports: sports).bluefinBackNavigation())
            }
        }
        .environment(\.timeZone, zone)
        .navigationTitle("Sports")
        .task(id: store.session.map(OfflineLibrary.identity)) { await sports.connect(store.session) }
        .bluefinRefresh { await sports.connect(store.session) }
        .onChange(of: sports.accountGeneration) { _ in favoritesOnly = false; league = ""; dayOnly = false; zoneID = TimeZone.autoupdatingCurrent.identifier }
    }

    private var filters: some View {
        Form {
            Section {
                Toggle("Favorites only", isOn: $favoritesOnly)
                Picker("League", selection: $league) {
                    Text("All leagues").tag("")
                    ForEach(leagues, id: \.self) { Text($0).tag($0) }
                }
                scheduleControls
            } footer: {
                Text("Dates use \(zone.identifier). All dates shows every game returned by the server, including games without a start time.")
            }
        }
        .navigationTitle("Schedule filters")
        .bluefinBackNavigation()
    }
    private var scheduleControls: some View {
        Group {
                Toggle("Choose a day", isOn: $dayOnly)
                if dayOnly {
                    HStack {
                        Button { moveDay(-1) } label: { Label("Previous day", systemImage: "chevron.left") }.labelStyle(.iconOnly).frame(minWidth: 44, minHeight: 44)
                        Spacer()
                        Text(day, style: .date).font(.headline).environment(\.timeZone, zone)
                            .accessibilityLabel("Selected day").accessibilityValue(Text(day, style: .date))
                        Spacer()
                        Button { moveDay(1) } label: { Label("Next day", systemImage: "chevron.right") }.labelStyle(.iconOnly).frame(minWidth: 44, minHeight: 44)
                    }
                    Button("Today") { day = Date() }
                }
                Picker("Schedule time zone", selection: $zoneID) {
                    ForEach(TimeZone.knownTimeZoneIdentifiers, id: \.self) { Text($0.replacingOccurrences(of: "_", with: " ")).tag($0) }
                }
        }
    }
    private var scheduleResults: some View {
        Group {
            if sports.loading { ProgressView("Refreshing scores") }
            if let failure = sports.failure {
                Section {
                    Label(failure, systemImage: "wifi.exclamationmark")
                    if sports.feed != nil { Text("Showing the last received scores. They may have changed.").font(.footnote) }
                    Button("Try again") { Task { await sports.connect(store.session) } }
                }
            }
            if let updated = sports.lastUpdated {
                Text("Updated \(SportsSchedule.label(updated, timeZone: zone))").font(.caption).foregroundStyle(.secondary)
            }
            ForEach(SportsGameStatus.allCases) { status in
                let entries = games.filter { $0.status == status }
                if !entries.isEmpty {
                    Section(status.label) { ForEach(entries) { SportsBroadcastRow(option: $0) } }
                }
            }
            if games.isEmpty && !sports.loading {
                Section {
                    Text("No matching games in the current schedule.")
                    Text("Try all dates or all leagues. Your favorites are kept.").font(.footnote).foregroundStyle(.secondary)
                }
            }
            if let feed = sports.feed, !feed.local_broadcasts.isEmpty {
                Section {
                    Text("Channel guide listings can include sports coverage without a verified game identity.").font(.footnote).foregroundStyle(.secondary)
                    ForEach(SportsSchedule.sorted(feed.local_broadcasts)) { SportsBroadcastRow(option: $0) }
                } header: { Text("Sports on your channels") }
            }
        }
    }
    private func moveDay(_ amount: Int) {
        day = SportsSchedule.calendar(timeZone: zone).date(byAdding: .day, value: amount, to: day) ?? day
    }
}

struct SportsProviderSection: View {
    var providers: [SportsFeed.Provider]
    var body: some View {
        let destinations = providers.compactMap { provider -> ProviderDestination? in
            guard provider.kind == "STARTING_POINT", provider.action == "CHECK_ACCESS" else { return nil }
            return ProviderDestination.validated(name: provider.name, rawURL: provider.url)
        }
        if !destinations.isEmpty {
            Section("Provider shortcuts") {
                ForEach(destinations) { destination in
                    ProviderHandoffButton(destination: destination, label: "Check \(destination.name) access")
                }
            }
        }
    }
}

struct SportsWatchSheet: View {
    let option: SportsOption
    @Environment(\.dismiss) private var dismiss
    @Environment(\.bluefinShowHome) private var showHome
    @EnvironmentObject private var store: LibraryStore
    @State private var listingChanged = false
    @State private var accountContext: UUID?

    private var currentAccount: Bool {
        accountContext == store.accountContext && store.session != nil && !store.signingOut && !store.preview
    }

    private var broadcasterDestinations: [ProviderDestination] {
        let names = option.event?.broadcasters ?? []
        return ProviderDestination.common.filter { destination in
            names.contains { $0.caseInsensitiveCompare(destination.name) == .orderedSame }
        }
    }

    var body: some View {
        NavigationView {
            List {
                Section {
                    Text(option.displayTitle).font(.headline)
                    Text(option.broadcastLabel)
                    if let names = option.event?.broadcasters, !names.isEmpty {
                        Label(names.joined(separator: ", "), systemImage: "tv")
                    }
                }
                if currentAccount, option.canOpenChannel, let id = option.channel_id {
                    let channel = MediaItem(Id: id, Name: option.channel_name ?? "Live channel", Type: "TvChannel")
                    Section("Your live TV") {
                        Text(channel.title).font(.headline)
                        if !listingChanged && option.isAiring(on: Date()) {
                            Button {
                                guard currentAccount, let context = accountContext,
                                      option.isAiring(on: Date()) else { listingChanged = true; return }
                                dismiss()
                                Task {
                                    guard context == store.accountContext, !store.signingOut,
                                          store.session != nil, !store.preview else { return }
                                    await store.play(channel)
                                }
                            } label: { Label("Watch channel", systemImage: "play.fill") }
                                .disabled(store.startingPlayback)
                        }
                        if listingChanged { Text("Check the channel schedule for the current program.").foregroundStyle(.secondary) }
                        NavigationLink("View channel schedule", destination: LiveChannelView(channel: channel))
                        if option.playback_verified != true {
                            Text("Guide listing. Confirm this game's coverage on the channel.")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
                if !broadcasterDestinations.isEmpty {
                    Section {
                        ForEach(broadcasterDestinations) { destination in
                            ProviderHandoffButton(destination: destination, label: "Open \(destination.name)")
                        }
                    } header: {
                        Text("Broadcaster apps")
                    } footer: {
                        Text("Check the provider for this game and your subscription access.")
                    }
                }
                SportsProviderSection(providers: store.sports.feed?.providers ?? [])
            }.navigationTitle("Where to watch")
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
                    if let showHome {
                        ToolbarItem(placement: .cancellationAction) {
                            Button("Home") { dismiss(); showHome() }.accessibilityIdentifier("bluefinHome")
                        }
                    }
                }
        }.navigationViewStyle(.stack)
            .onAppear { accountContext = store.accountContext }
            .onChange(of: store.accountContext) { _ in dismiss() }
            .onChange(of: store.signingOut) { signingOut in if signingOut { dismiss() } }
    }
}

struct SportsGameCoverage: View {
    let game: SportsScoreEvent
    @ObservedObject var sports: SportsStore
    var coverage: SportsCoverageEvidence? = nil
    @EnvironmentObject private var store: LibraryStore
    @State private var account: UUID?
    @State private var selected: SportsOption?

    private var connected: Bool {
        account == store.accountContext && store.session != nil && !store.signingOut && !store.preview
    }

    var body: some View {
        List {
            Section {
                Text(game.name).font(.headline)
                if let time = game.dateValue {
                    Text(time, format: .dateTime.weekday(.wide).hour().minute())
                        .foregroundStyle(BluefinStyle.secondaryText)
                }
            }
            Section {
                if connected {
                    let listings = SportsSchedule.guideCandidates(for: game, from: sports.feed?.local_broadcasts ?? [])
                    if sports.loading { ProgressView("Checking your channel guide") }
                    ForEach(listings) { listing in
                        Button { selected = listing } label: {
                            VStack(alignment: .leading, spacing: 4) {
                                Text(listing.channel_name ?? "Live channel").font(.headline)
                                Text(listing.displayTitle).font(.subheadline).foregroundStyle(BluefinStyle.secondaryText)
                            }
                        }
                    }
                    if listings.isEmpty && !sports.loading {
                        Text("No matching listing in your connected guide.").foregroundStyle(BluefinStyle.secondaryText)
                    }
                } else {
                    NavigationLink("Connect a TV source", destination: LibrarySourcePicker().bluefinBackNavigation())
                }
            } header: {
                Text("Your Live TV")
            } footer: {
                Text("Listings match the teams and scheduled time. Check the channel for game carriage in your region.")
            }
            if let evidence = coverage, evidence.matches(game) {
                coverageSection(evidence, medium: "television", title: "Television")
                coverageSection(evidence, medium: "online", title: "Online")
                coverageSection(evidence, medium: "radio", title: "Radio and commentary")
                coverageSection(evidence, medium: "unknown", title: "Other broadcaster listings")
                Section {
                    if let time = SportsScoreDate.parse(evidence.observedAt) {
                        Text("ESPN · \(time.formatted(date: .abbreviated, time: .shortened))")
                            .font(.caption).foregroundStyle(BluefinStyle.secondaryText)
                    }
                    Text("Provider listings do not establish regional access or subscription entitlement. Source links open information about this game.")
                        .font(.caption).foregroundStyle(BluefinStyle.secondaryText)
                }
            } else {
                Section("Broadcasters") {
                    if let names = game.broadcasts, !names.isEmpty {
                        Text(names.joined(separator: ", "))
                        Text("A broadcaster name alone does not confirm regional availability.")
                            .font(.caption).foregroundStyle(BluefinStyle.secondaryText)
                    } else {
                        Text("No broadcaster listing is available from this game’s feed.")
                            .foregroundStyle(BluefinStyle.secondaryText)
                    }
                }
                Section("Radio and commentary") {
                    Text("The source has not reported an event-specific radio option.")
                        .foregroundStyle(BluefinStyle.secondaryText)
                }
            }
        }
        .navigationTitle("Watch and listen")
        .bluefinScreenSurface()
        .task(id: store.accountContext) {
            selected = nil
            account = store.accountContext
            if connected { await sports.connect(store.session) }
        }
        .onChange(of: store.signingOut) { signingOut in if signingOut { selected = nil } }
        .sheet(item: $selected) { option in
            if connected { SportsWatchSheet(option: option) }
        }
    }

    @ViewBuilder private func coverageSection(_ evidence: SportsCoverageEvidence, medium: String, title: String) -> some View {
        let offers = evidence.listings(for: game, medium: medium)
        if !offers.isEmpty || medium == "radio" {
            Section(title) {
                ForEach(offers) { offer in
                    VStack(alignment: .leading, spacing: 5) {
                        Text(offer.broadcaster).font(.headline)
                        let details = [offer.market, offer.language,
                            offer.reportedCountry.map { "Reported region: \($0.uppercased())" }].compactMap { $0 }
                        if !details.isEmpty {
                            Text(details.joined(separator: " · "))
                                .font(.caption).foregroundStyle(BluefinStyle.secondaryText)
                        }
                        if let url = offer.sourceURL(for: game) {
                            Link("Open game source", destination: url)
                        }
                    }.accessibilityIdentifier("publicSportsCoverage-" + offer.id)
                }
                if offers.isEmpty {
                    Text("The source has not reported an event-specific radio option.")
                        .foregroundStyle(BluefinStyle.secondaryText)
                }
            }
        }
    }
}
