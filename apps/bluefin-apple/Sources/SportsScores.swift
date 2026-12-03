import SwiftUI

@MainActor final class SportsScoreStore: ObservableObject {
    @Published private(set) var board: SportsScoreboard?
    @Published private(set) var loading = false
    @Published private(set) var failure: String?
    private var key: String?
    private var request = UUID()

    func load(store: LibraryStore, league: SportsScoreLeague, date: Date) async {
        let context = store.accountContext
        let next = "\(context)|\(league.rawValue)|\(SportsScoreDate.key(date))"
        if key != next { board = nil; failure = nil; key = next }
        let current = UUID(); request = current; loading = true
        defer { if request == current { loading = false } }
        do {
            let value: SportsScoreboard
            if store.session == nil {
                value = try await PublicSportsScoreboard.load(league: league, date: date)
            } else {
                do {
                    value = try await store.authenticated("sportsScoreboard",
                        fields: ["league": league.rawValue, "date": SportsScoreDate.key(date)])
                } catch is CancellationError {
                    throw CancellationError()
                } catch {
                    try Task.checkCancellation()
                    guard store.accountContext == context else { return }
                    value = try await PublicSportsScoreboard.load(league: league, date: date)
                }
            }
            try Task.checkCancellation()
            guard request == current, store.accountContext == context else { return }
            guard value.schema == 1, value.provider == "ESPN", value.league == league.rawValue,
                  value.events.allSatisfy({ $0.league == league.rawValue }) else {
                throw BluefinError.message("The server returned a different sports schedule.")
            }
            board = value; failure = nil
        } catch is CancellationError {} catch {
            if request == current, store.accountContext == context, !Task.isCancelled {
                failure = "Scores could not be fetched for this league and date."
            }
        }
    }
}

private enum SportsDay: String, CaseIterable, Identifiable {
    case yesterday = "Yesterday", today = "Today", upcoming = "Upcoming"
    var id: String { rawValue }
}
private enum SportsDetailTab: String, CaseIterable, Identifiable {
    case stats = "Stats", plays = "Play-by-Play", players = "Players", standings = "Standings"
    var id: String { rawValue }
}

/// Scores are independent of live TV access. Only the existing guide can authorize playback.
struct SportsDashboard: View {
    @ObservedObject var sports: SportsStore
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.bluefinCategoryIsActive) private var active
    @StateObject private var scores = SportsScoreStore()
    @State private var league = SportsScoreLeague.nhl
    @State private var dayOffset = 0
    @State private var favoritesOnly = false
    @State private var selected: SportsScoreEvent?
    @AppStorage(SportsPreferences.deviceFollowingKey) private var deviceFollowing = Data()
    private var followed: SportsPreferences {
        sports.saved?.preferences ?? SportsPreferences.deviceFollowing(deviceFollowing)
    }
    private var date: Date { Calendar.autoupdatingCurrent.date(byAdding: .day, value: dayOffset, to: Date()) ?? Date() }
    private var selection: Binding<SportsDay> {
        Binding(get: { dayOffset < 0 ? .yesterday : dayOffset == 0 ? .today : .upcoming },
                set: { dayOffset = $0 == .yesterday ? -1 : $0 == .today ? 0 : 1 })
    }
    private var events: [SportsScoreEvent] {
        (scores.board?.events ?? []).filter { event in
            !favoritesOnly || event.isFollowed(in: followed)
        }
    }
    private var refreshKey: String {
        "\(store.accountContext)|\(league.rawValue)|\(SportsScoreDate.key(date))|\(active)|\(scenePhase == .active)"
    }
    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 20) {
                #if os(tvOS)
                HStack(spacing: BluefinTVLayout.controlSpacing) {
                    NavigationLink(destination: SportsDiscoveryView(sports: sports)) {
                        Label("All sports", systemImage: "sportscourt")
                    }
                    .bluefinActionStyle()
                    .accessibilityIdentifier("sportsExploreAll")
                    NavigationLink(destination: SportsSettingsView(sports: sports)) {
                        Label("Manage following", systemImage: "slider.horizontal.3")
                    }.bluefinActionStyle()
                    Spacer()
                }.focusSection()
                #else
                NavigationLink(destination: SportsDiscoveryView(sports: sports)) {
                    Label("Explore all sports and competitions", systemImage: "sportscourt")
                        .font(.headline).frame(maxWidth: .infinity, minHeight: 52)
                }.buttonStyle(.bordered).accessibilityIdentifier("sportsExploreAll")
                #endif
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 18) {
                        ForEach(SportsScoreLeague.allCases) { item in
                            Button { league = item } label: {
                                #if os(tvOS)
                                if league == item { Label(item.title, systemImage: "checkmark") }
                                else { Text(item.title) }
                                #else
                                Text(item.title).font(.subheadline.weight(.semibold)).padding(.horizontal, 18).padding(.vertical, 12)
                                    .background(league == item ? BluefinStyle.text.opacity(0.15) : .clear, in: Capsule())
                                #endif
                            }
                            #if os(tvOS)
                            .bluefinActionStyle(primary: league == item)
                            #else
                            .buttonStyle(.plain)
                            #endif
                            .accessibilityAddTraits(league == item ? .isSelected : [])
                        }
                    }
                    #if os(tvOS)
                    .padding(.vertical, 12)
                    .focusSection()
                    #endif
                }
                VStack(spacing: 0) {
                    VStack(spacing: 16) {
                        #if os(tvOS)
                        HStack(spacing: 12) {
                            ForEach(SportsDay.allCases) { day in
                                Button(day.rawValue) { selection.wrappedValue = day }
                                    .bluefinTVChoice(selected: selection.wrappedValue == day)
                            }
                        }
                        .accessibilityElement(children: .contain)
                        .accessibilityLabel("Schedule")
                        .focusSection()
                        #else
                        Picker("Schedule", selection: selection) {
                            ForEach(SportsDay.allCases) { Text($0.rawValue).tag($0) }
                        }.pickerStyle(.segmented)
                        #endif
                        HStack {
                            Button { dayOffset = max(-365, dayOffset - 1) } label: {
                                Image(systemName: "chevron.left").frame(width: 44, height: 44)
                            }.accessibilityLabel("Previous day")
                            Spacer()
                            Text(date, style: .date).font(.headline)
                            Spacer()
                            Button { dayOffset = min(365, dayOffset + 1) } label: {
                                Image(systemName: "chevron.right").frame(width: 44, height: 44)
                            }.accessibilityLabel("Next day")
                        }
                        #if os(tvOS)
                        .bluefinActionStyle()
                        #else
                        .buttonStyle(.plain)
                        #endif
                        HStack {
                            Button { favoritesOnly.toggle() } label: {
                                Label("Following", systemImage: favoritesOnly ? "star.fill" : "star").font(.headline)
                            }
                            #if os(tvOS)
                            .bluefinActionStyle(primary: favoritesOnly)
                            #else
                            .buttonStyle(.plain)
                            #endif
                            .accessibilityValue(favoritesOnly ? "Following teams and leagues" : "All games")
                            Spacer()
                            #if !os(tvOS)
                            NavigationLink(destination: SportsSettingsView(sports: sports)) {
                                Image(systemName: "slider.horizontal.3").frame(width: 44, height: 44)
                            }.accessibilityLabel("Manage following")
                            #endif
                        }
                    }.padding(.horizontal, 20).padding(.top, 20).padding(.bottom, 6)
                    ForEach(Array(events.enumerated()), id: \.element.id) { index, event in
                        if index > 0 { Divider().padding(.horizontal, 20) }
                        Button { selected = event } label: {
                            SportsScoreRow(event: event, preferences: followed)
                        }.modifier(MusicContentLinkStyle())
                            .accessibilityIdentifier("publicSportsEvent-" + event.league + "-" + event.id)
                    }
                    if scores.loading && scores.board == nil {
                        ProgressView("Loading scores").frame(maxWidth: .infinity).padding(24)
                    }
                    if let failure = scores.failure {
                        VStack(alignment: .leading, spacing: 12) {
                            Label("Scores could not refresh", systemImage: "wifi.exclamationmark").font(.headline)
                            Text(failure).font(.callout).foregroundStyle(.secondary)
                            Button("Try again") { Task { await scores.load(store: store, league: league, date: date) } }
                        }.padding(20).frame(maxWidth: .infinity, alignment: .leading)
                    } else if events.isEmpty && !scores.loading {
                        MusicEmptyState(title: favoritesOnly ? "No games from teams or leagues you follow" : "No games on this day",
                            message: favoritesOnly ? "Turn off Following or manage who you follow." : "Choose another league or date.")
                    }
                }
                .padding(.bottom, 8)
                .background(BluefinStyle.secondaryBackground, in: RoundedRectangle(cornerRadius: 30, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 30).strokeBorder(BluefinStyle.text.opacity(0.10), lineWidth: 0.5))
                if let board = scores.board {
                    HStack {
                        Text(board.stale || scores.failure != nil ? "Last available scores" : "ESPN")
                        Spacer()
                        if let updated = SportsScoreDate.parse(board.fetchedAt) { Text(updated, style: .time) }
                    }.font(.caption).foregroundStyle(.secondary)
                }
                NavigationLink(destination: SportsGuideDashboard(sports: sports)) {
                    Label("Sports on your live TV", systemImage: "tv").font(.headline)
                        .frame(maxWidth: .infinity, minHeight: 52)
                }.bluefinActionStyle()
            }
            #if os(tvOS)
            .padding(.horizontal, BluefinTVLayout.contentInset)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity)
            #else
            .padding(20).frame(maxWidth: 960).frame(maxWidth: .infinity)
            #endif
        }
        .background(BluefinBackground())
        #if !os(tvOS)
        .navigationTitle("Sports")
        #endif
        .modifier(MusicNavigationTitle(large: true))
        .sheet(item: $selected) { event in SportsEventView(event: event, sports: sports).environmentObject(store) }
        .task(id: store.accountContext) { await sports.connect(store.session) }
        .task(id: refreshKey) {
            guard active, scenePhase == .active, !store.preview else { return }
            repeat {
                await scores.load(store: store, league: league, date: date)
                do { try await Task.sleep(nanoseconds: 30_000_000_000) } catch { return }
            } while !Task.isCancelled
        }
        .bluefinRefresh { await scores.load(store: store, league: league, date: date) }
        .onChange(of: active) { if !$0 { selected = nil } }
        .onChange(of: store.accountContext) { _ in selected = nil; favoritesOnly = false }
    }
}

struct SportsScoreLogo: View {
    let team: SportsScoreTeam
    @EnvironmentObject private var store: LibraryStore
    @State private var image: UIImage?
    @State private var loadedKey: String?
    private var key: String { "\(store.accountContext)|\(team.logo ?? "")" }
    var body: some View {
        Group {
            if loadedKey == key, let image { Image(uiImage: image).resizable().scaledToFit() }
            else if let url = SportsLogoResource.publicURL(team.logo) {
                AsyncImage(url: url) { phase in
                    if let image = phase.image { image.resizable().scaledToFit() }
                    else { initials }
                }
            } else {
                initials
            }
        }
        .accessibilityHidden(true)
        .task(id: key) {
            image = nil; loadedKey = nil
            guard SportsLogoResource.hash(team.logo) != nil, let session = store.session else { return }
            let expected = key
            let result = await Artwork.nativeSportsLogo(resource: team.logo, session: session)
            guard !Task.isCancelled, key == expected else { return }
            image = result; loadedKey = expected
        }
    }
    private var initials: some View {
        Text(team.abbreviation ?? String(team.name.prefix(3))).font(.caption.bold())
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(BluefinStyle.text.opacity(0.08), in: Circle())
    }
}

private struct SportsScoreRow: View {
    let event: SportsScoreEvent
    let preferences: SportsPreferences?
    var body: some View {
        VStack(spacing: 14) {
            Text(event.league.uppercased()).font(.caption.bold()).foregroundStyle(.secondary)
            HStack(alignment: .center, spacing: 10) {
                team(event.away, trailing: false)
                VStack(spacing: 6) {
                    if event.isScheduled, let date = event.dateValue {
                        Text(date, style: .time).font(.headline.monospacedDigit()).lineLimit(1)
                    } else {
                        HStack(spacing: 8) {
                            Text(event.away.score ?? "—")
                            Text("·").foregroundStyle(.secondary)
                            Text(event.home.score ?? "—")
                        }.font(.title2.bold().monospacedDigit())
                    }
                    if event.isLive {
                        Label("Live", systemImage: "circle.fill").font(.caption2.bold()).foregroundStyle(BluefinStyle.accent)
                        if let clock = event.status.clock { Text(clock).font(.caption.monospacedDigit()) }
                    } else if !event.isScheduled {
                        Text(event.statusLabel).font(.caption).foregroundStyle(.secondary)
                    }
                }.frame(maxWidth: .infinity)
                team(event.home, trailing: true)
            }
        }.padding(.horizontal, 20).padding(.vertical, 22).frame(maxWidth: .infinity)
            .contentShape(Rectangle()).accessibilityElement(children: .combine)
    }
    private func team(_ team: SportsScoreTeam, trailing: Bool) -> some View {
        VStack(alignment: trailing ? .trailing : .leading, spacing: 10) {
            HStack(spacing: 7) {
                if trailing, let record = team.record {
                    Text(record).font(.caption.weight(.semibold)).foregroundStyle(.secondary).lineLimit(1)
                        .minimumScaleFactor(0.8)
                }
                SportsScoreLogo(team: team).frame(width: logoSize, height: logoSize)
                if !trailing, let record = team.record {
                    Text(record).font(.caption.weight(.semibold)).foregroundStyle(.secondary).lineLimit(1)
                        .minimumScaleFactor(0.8)
                }
            }.frame(maxWidth: .infinity, alignment: trailing ? .trailing : .leading)
            HStack(spacing: 4) {
                if !trailing && team.isFollowed(league: event.league, preferences: preferences) {
                    Image(systemName: "star.fill").font(.caption2)
                }
                Text(team.displayName).font(.subheadline.weight(.semibold)).lineLimit(2)
                if trailing && team.isFollowed(league: event.league, preferences: preferences) {
                    Image(systemName: "star.fill").font(.caption2)
                }
            }
            .frame(maxWidth: .infinity, alignment: trailing ? .trailing : .leading)
            .multilineTextAlignment(trailing ? .trailing : .leading)
        }.frame(maxWidth: .infinity)
    }
    private var logoSize: CGFloat {
        #if os(tvOS)
        64
        #else
        42
        #endif
    }
}

private struct SportsProviderGameState: View {
    let state: SportsGameProgression.State
    let event: SportsScoreEvent
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let team = state.possession(in: event) {
                Text("Possession: \(team.displayName)").font(.subheadline.weight(.semibold))
                    .id(team.id).transition(reduceMotion ? .identity : .opacity)
                    .accessibilityIdentifier("publicSportsPossession")
            }
            if let baseball = state.baseball, baseball.valid {
                HStack(spacing: 18) {
                    if baseball.onFirst != nil || baseball.onSecond != nil || baseball.onThird != nil {
                        ZStack {
                            Rectangle().stroke(BluefinStyle.accent.opacity(0.5), lineWidth: 1)
                                .frame(width: 34, height: 34).rotationEffect(.degrees(45))
                            base(baseball.onFirst, name: "First").offset(x: 24)
                            base(baseball.onSecond, name: "Second").offset(y: -24)
                            base(baseball.onThird, name: "Third").offset(x: -24)
                        }.frame(width: 64, height: 64)
                    }
                    if !baseball.countLabel.isEmpty {
                        Text(baseball.countLabel).font(.subheadline.monospacedDigit())
                            .fixedSize(horizontal: false, vertical: true)
                            .accessibilityIdentifier("publicSportsBaseballCount")
                    }
                }
                .animation(reduceMotion ? nil : .easeInOut(duration: 0.25), value: baseball)
            }
            ForEach(Array((state.metrics ?? []).prefix(3).enumerated()), id: \.offset) { _, metric in
                HStack {
                    Text(metric.label).font(.caption)
                    Spacer()
                    Text("\(metric.away ?? "—") · \(metric.home ?? "—")").font(.caption.monospacedDigit())
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("\(metric.label): \(event.away.displayName) \(metric.away ?? "Not reported"), \(event.home.displayName) \(metric.home ?? "Not reported")")
                .animation(reduceMotion ? nil : .easeInOut(duration: 0.25), value: metric.away)
                .animation(reduceMotion ? nil : .easeInOut(duration: 0.25), value: metric.home)
            }
        }
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.25), value: state.possessionTeamId)
    }

    private func base(_ occupied: Bool?, name: String) -> some View {
        RoundedRectangle(cornerRadius: 2)
            .fill(occupied == true ? BluefinStyle.accent : BluefinStyle.background)
            .overlay { RoundedRectangle(cornerRadius: 2).stroke(BluefinStyle.text.opacity(occupied == nil ? 0.3 : 0.8)) }
            .frame(width: 12, height: 12).rotationEffect(.degrees(45))
            .accessibilityLabel("\(name) base")
            .accessibilityValue(occupied.map { $0 ? "Occupied" : "Empty" } ?? "Not reported")
    }
}

struct SportsEventView: View {
    let event: SportsScoreEvent
    @ObservedObject var sports: SportsStore
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var textSize
    @State private var detail: SportsScoreDetail?
    @State private var standings: SportsScoreStandings?
    @State private var tab = SportsDetailTab.stats
    @State private var keyPlays = true
    @State private var loading = true
    @State private var loadingStandings = true
    @State private var failure: String?
    @State private var standingsFailure: String?
    @State private var preferenceFailure: String?
    @State private var playerSearch = ""
    @State private var publicLiveDetail: SportsScoreDetail?
    private var participants: [SportsScorePlayer] { detail?.players?.filter { $0.matches(current) } ?? [] }
    @AppStorage(SportsPreferences.deviceFollowingKey) private var deviceFollowing = Data()
    private var current: SportsScoreEvent { publicLiveDetail?.event ?? detail?.event ?? event }
    private var preferences: SportsPreferences {
        sports.saved?.preferences ?? SportsPreferences.deviceFollowing(deviceFollowing)
    }
    private var plays: [SportsScoreEvent.Play] { (current.plays ?? []).filter { !keyPlays || $0.scoring } }
    private var providerState: SportsGameProgression.State? {
        guard let state = (publicLiveDetail ?? detail)?.progression?.state, state.matches(current) else { return nil }
        return state
    }
    private var latestPlay: SportsScoreEvent.Play? { providerState?.latestPlay ?? current.plays?.last }

    init(event: SportsScoreEvent, sports: SportsStore) {
        self.event = event
        self.sports = sports
        _tab = State(initialValue: event.isLive ? .plays : .stats)
        _keyPlays = State(initialValue: !event.isLive)
    }

    var body: some View {
        NavigationView {
            GeometryReader { geometry in
                ScrollView {
                    VStack(spacing: 24) {
                        let wide = geometry.size.width >= 680 && geometry.size.width > geometry.size.height && !textSize.isAccessibilitySize
                        gameHeader(wide: wide)
                        if let names = current.broadcasts, !names.isEmpty {
                            Label(names.joined(separator: ", "), systemImage: "tv").font(.subheadline).foregroundStyle(.secondary)
                        }
                        Picker("Game details", selection: $tab) {
                            ForEach(SportsDetailTab.allCases.filter { $0 != .players || !participants.isEmpty || tab == .players }) {
                                Text($0.rawValue).tag($0)
                            }
                        }.pickerStyle(.segmented)
                        if tab != .standings {
                            if loading && detail == nil { ProgressView("Loading game") }
                            if let failure {
                                Text(failure).font(.callout).foregroundStyle(.secondary)
                                Button("Try again") { Task { await load() } }.disabled(loading)
                            }
                            if (publicLiveDetail ?? detail)?.stale == true {
                                Text("Showing the last available game update.").font(.caption).foregroundStyle(.secondary)
                            }
                        }
                        switch tab {
                        case .stats: statistics
                        case .plays: playByPlay
                        case .players: playerList
                        case .standings: standingsView
                        }
                        VStack(alignment: .leading, spacing: 14) {
                            Text("Game Information").font(.title3.bold())
                            if let date = current.dateValue { Label { Text(date, style: .date) + Text(" · ") + Text(date, style: .time) } icon: { Image(systemName: "clock") } }
                            if let venue = current.venue { Label(venue, systemImage: "mappin.and.ellipse") }
                            Text("Scores and game information from ESPN.").font(.caption).foregroundStyle(.secondary)
                            NavigationLink(destination: SportsGameCoverage(game: current, sports: sports, coverage: (publicLiveDetail ?? detail)?.coverage).bluefinBackNavigation()) {
                                Label("Watch and listen", systemImage: "play.tv")
                            }
                        }.frame(maxWidth: .infinity, alignment: .leading).padding(.top, 12)
                    }.padding(24).frame(maxWidth: 1000).frame(maxWidth: .infinity)
                }
            }
            .background(BluefinBackground())
            .navigationTitle(current.league.uppercased())
            .modifier(MusicNavigationTitle(large: false))
            .toolbar { ToolbarItem(placement: .primaryAction) { Button("Done") { dismiss() } } }
        }.navigationViewStyle(.stack)
            .task(id: "\(store.accountContext)|\(event.id)|\(scenePhase == .active)") {
                guard scenePhase == .active else { return }
                repeat {
                    await load()
                    guard current.isLive else { return }
                    do { try await Task.sleep(nanoseconds: 30_000_000_000) } catch { return }
                } while !Task.isCancelled
            }
            .task(id: "\(store.accountContext)|\(event.league)") { await loadStandings() }
            .onChange(of: store.accountContext) { _ in dismiss() }
    }

    @ViewBuilder private func gameHeader(wide: Bool) -> some View {
        let progression = (publicLiveDetail ?? detail)?.progression
        let hasLiveProgress = current.isLive && (current.plays?.isEmpty == false || progression?.football != nil || progression?.state?.matches(current) == true)
        let periods = progression?.periods ?? []
        let sections = VStack(spacing: 14) {
            if hasLiveProgress { liveProgress }
            if !periods.isEmpty { periodScores(periods) }
        }
        if wide && (hasLiveProgress || !periods.isEmpty) {
            HStack(alignment: .top, spacing: 20) {
                matchup.frame(maxWidth: .infinity)
                sections.frame(maxWidth: .infinity)
            }
        } else {
            matchup
            if hasLiveProgress || !periods.isEmpty { sections }
        }
    }
    private var matchup: some View {
        VStack(spacing: 24) {
            if current.isScheduled {
                if let date = current.dateValue {
                    Text(date.formatted(date: .abbreviated, time: .shortened))
                        .font(.headline.monospacedDigit()).multilineTextAlignment(.center)
                } else {
                    Text("Scheduled").font(.headline)
                }
            }
            HStack(alignment: .top, spacing: 12) {
                detailTeam(current.away)
                if !current.isScheduled {
                    VStack(spacing: 8) {
                        Text(current.isLive ? "Live" : current.statusLabel)
                            .font(.headline).multilineTextAlignment(.center)
                            .foregroundStyle(BluefinStyle.text)
                        if current.isLive, let clock = current.status.clock {
                            Text(clock).font(.title3.monospacedDigit().bold()).lineLimit(1)
                                .minimumScaleFactor(0.75)
                            if let period = current.status.period, period > 0 {
                                Text(periodName(period)).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }.frame(maxWidth: 96).padding(.top, 28)
                }
                detailTeam(current.home)
            }
            if let preferenceFailure { Text(preferenceFailure).font(.caption).foregroundStyle(.secondary) }
            #if os(iOS) && !targetEnvironment(macCatalyst)
            if #available(iOS 17.0, *), current.isLive { SportsLiveActivityButton(event: current) }
            #endif
        }
    }
    private func detailTeam(_ team: SportsScoreTeam) -> some View {
        VStack(spacing: 12) {
            if !current.isScheduled {
                let score = Text(team.score ?? "—")
                    .font(.system(size: 56, weight: .bold, design: .rounded).monospacedDigit())
                    .lineLimit(1).minimumScaleFactor(0.6)
                    .accessibilityLabel("\(team.displayName) score: \(team.score ?? "Unavailable")")
                    .accessibilityIdentifier("publicSportsScore-" + team.id)
                if #available(iOS 17.0, tvOS 17.0, *), !reduceMotion {
                    score.contentTransition(.numericText())
                        .animation(.easeInOut(duration: 0.32), value: team.score)
                } else { score }
            }
            SportsScoreLogo(team: team).frame(width: 76, height: 76)
            Text(team.displayName).font(.title3.bold()).multilineTextAlignment(.center)
                .lineLimit(2).minimumScaleFactor(0.75)
            if let record = team.record { Text(record).font(.subheadline).foregroundStyle(.secondary) }
            let followed = team.isFollowed(league: event.league, preferences: preferences)
            Button { Task { await follow(team) } } label: {
                Label(followed ? "Following" : "Follow", systemImage: followed ? "star.fill" : "star")
                    .font(.caption.weight(.semibold)).lineLimit(1).minimumScaleFactor(0.8)
                    .padding(.horizontal, 12).padding(.vertical, 10)
            }.buttonStyle(.plain).modifier(BluefinGlassSurface(cornerRadius: 24))
                .disabled(sports.saving)
                .accessibilityLabel((followed ? "Unfollow " : "Follow ") + team.name)
        }.frame(maxWidth: .infinity)
    }
    private var liveProgress: some View {
        VStack(alignment: .leading, spacing: 14) {
            if let football = (publicLiveDetail ?? detail)?.progression?.football,
               let position = football.fieldPosition(in: current) {
                let firstDownPosition = football.firstDownPosition(in: current)
                Label(football.downAndDistance, systemImage: "football.fill")
                    .font(.headline).foregroundStyle(BluefinStyle.text)
                    .accessibilityValue(firstDownPosition == nil ? "" :
                        "Line to gain, \(football.firstDown?.yardsToGain ?? 0) yards ahead")
                    .accessibilityIdentifier("publicSportsLineToGain")
                GeometryReader { proxy in
                    let inset: CGFloat = 10
                    let span = max(0, proxy.size.width - 2 * inset)
                    ZStack(alignment: .leading) {
                        Capsule().strokeBorder(BluefinStyle.accent)
                        HStack(spacing: 0) {
                            ForEach(0..<9) { _ in
                                Spacer(minLength: 0)
                                Rectangle().fill(BluefinStyle.accent)
                                    .frame(width: 1, height: 10)
                            }
                            Spacer(minLength: 0)
                        }.padding(.horizontal, inset)
                        if let firstDownPosition {
                            Rectangle().fill(BluefinStyle.text).frame(width: 2, height: 20)
                                .offset(x: inset - 1 + span * firstDownPosition)
                                .animation(reduceMotion ? nil : .easeInOut(duration: 0.5), value: firstDownPosition)
                        }
                        Circle().fill(BluefinStyle.accent).frame(width: 16, height: 16)
                            .overlay { Circle().strokeBorder(BluefinStyle.background, lineWidth: 2) }
                            .offset(x: inset - 8 + span * position)
                            .animation(reduceMotion ? nil : .easeInOut(duration: 0.5), value: position)
                    }
                }.frame(height: 24).accessibilityHidden(true)
            }
            if let state = providerState {
                SportsProviderGameState(state: state, event: current)
            }
            if let latest = latestPlay {
                VStack(alignment: .leading, spacing: 7) {
                    HStack {
                        Circle().fill(BluefinStyle.accent).frame(width: 6, height: 6).accessibilityHidden(true)
                        Text("Latest play").font(.caption.weight(.semibold))
                        Spacer()
                        if let clock = latest.clock { Text(clock).font(.caption.monospacedDigit()) }
                    }.foregroundStyle(BluefinStyle.text)
                    Text(latest.text).font(.callout).fixedSize(horizontal: false, vertical: true)
                }
                .id(latest.id)
                .transition(reduceMotion ? .identity : .opacity)
            }
        }
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.25), value: latestPlay?.id)
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay { RoundedRectangle(cornerRadius: 20).strokeBorder(BluefinStyle.accent) }
        .padding(.vertical, 2)
    }
    private func periodName(_ period: Int) -> String {
        switch current.league {
        case "nfl", "nba", "wnba": return period > 4 ? "OT" : "Q\(period)"
        case "nhl": return period > 3 ? "OT" : "P\(period)"
        case "mlb": return "Inning \(period)"
        default: return "Period \(period)"
        }
    }
    private func periodScores(_ periods: [SportsGameProgression.Period]) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 12) {
                    Text("Score by period").frame(width: 110, alignment: .leading)
                    ForEach(periods.indices, id: \.self) { index in
                        Text("\(index + 1)").frame(minWidth: 29)
                    }
                    Text("Total").frame(minWidth: 38)
                }.font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                periodRow(current.away, scores: periods.map(\.away))
                Divider()
                periodRow(current.home, scores: periods.map(\.home))
            }.padding(14)
        }
        .overlay { RoundedRectangle(cornerRadius: 20).strokeBorder(BluefinStyle.accent) }
    }
    private func periodRow(_ team: SportsScoreTeam, scores: [String?]) -> some View {
        HStack(spacing: 12) {
            Text(team.abbreviation ?? team.displayName).frame(width: 110, alignment: .leading).lineLimit(1)
                .accessibilityIdentifier("publicSportsPeriodTeam-" + team.id)
            ForEach(scores.indices, id: \.self) { index in
                Text(scores[index] ?? "—").frame(minWidth: 29)
                    .accessibilityLabel("Period \(index + 1): \(scores[index] ?? "Unavailable")")
            }
            Text(team.score ?? "—").bold().frame(minWidth: 38)
                .accessibilityLabel("Total: \(team.score ?? "Unavailable")")
        }.font(.subheadline.monospacedDigit())
    }
    private var statistics: some View {
        VStack(spacing: 22) {
            Text("Team Stats").font(.title3.bold())
            if let stats = current.stats, !stats.isEmpty {
                ForEach(Array(stats.enumerated()), id: \.offset) { _, stat in
                    VStack(spacing: 10) {
                        HStack {
                            Text(stat.away ?? "—").font(.title3.bold().monospacedDigit())
                            Spacer()
                            Text(stat.label).font(.subheadline.weight(.medium)).multilineTextAlignment(.center).foregroundStyle(.secondary)
                            Spacer()
                            Text(stat.home ?? "—").font(.title3.bold().monospacedDigit())
                        }
                        if let away = number(stat.away), let home = number(stat.home), away + home > 0 {
                            GeometryReader { geometry in
                                HStack(spacing: 6) {
                                    Capsule().fill(BluefinStyle.accent.opacity(0.7)).frame(width: max(0, (geometry.size.width - 6) * away / (away + home)))
                                    Capsule().fill(BluefinStyle.brand).frame(maxWidth: .infinity)
                                }
                            }.frame(height: 5).accessibilityHidden(true)
                        }
                    }
                }
            } else if !loading && failure == nil {
                Text("Team statistics are not available for this game yet.").foregroundStyle(.secondary).padding(.vertical, 16)
            }
        }.padding(22).frame(maxWidth: .infinity).modifier(BluefinGlassSurface(cornerRadius: 28))
    }
    @ViewBuilder private var playByPlay: some View {
        if current.league == "nfl", let drives = (publicLiveDetail ?? detail)?.drives, !drives.isEmpty {
            footballPlayByPlay(drives)
        } else {
            individualPlays
        }
    }

    private var individualPlays: some View {
        LazyVStack(spacing: 16) {
            Picker("Plays", selection: $keyPlays) { Text("All Plays").tag(false); Text("Key Plays").tag(true) }.pickerStyle(.segmented)
            if plays.isEmpty && !loading && failure == nil {
                Text(keyPlays ? "No scoring plays are available yet." : "Play-by-play is not available for this game yet.")
                    .foregroundStyle(.secondary).padding(24)
            }
            ForEach(Array(plays.reversed().prefix(250))) { play in
                playRow(play)
                    .padding(20).frame(maxWidth: .infinity, alignment: .leading)
                    .background(BluefinStyle.secondaryBackground, in: RoundedRectangle(cornerRadius: 26))
            }
        }
    }

    private func footballPlayByPlay(_ drives: [SportsFootballDrive]) -> some View {
        let visible = drives.filter { !keyPlays || $0.scoring == true }
        let byId = Dictionary((current.plays ?? []).map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        return LazyVStack(spacing: 16) {
            Picker("Drives", selection: $keyPlays) {
                Text("All Drives").tag(false)
                Text("Scoring Drives").tag(true)
            }.pickerStyle(.segmented)
            if visible.isEmpty {
                Text("No verified scoring drives are available.").foregroundStyle(.secondary).padding(24)
            }
            ForEach(Array(visible.reversed())) { drive in
                VStack(alignment: .leading, spacing: 14) {
                    HStack(alignment: .firstTextBaseline) {
                        Text(driveHeading(drive)).font(.headline)
                        Spacer(minLength: 8)
                        if let result = drive.result {
                            Text(result).font(.subheadline.weight(.semibold)).multilineTextAlignment(.trailing)
                        }
                    }
                    if let description = drive.description {
                        Text(description).font(.caption).foregroundStyle(.secondary)
                    }
                    ForEach(drive.playIds.reversed().compactMap { byId[$0] }) { play in
                        Divider()
                        playRow(play)
                    }
                }.padding(18).frame(maxWidth: .infinity, alignment: .leading)
                    .overlay { RoundedRectangle(cornerRadius: 20).strokeBorder(BluefinStyle.accent) }
            }
        }
    }

    private func driveHeading(_ drive: SportsFootballDrive) -> String {
        if drive.teamId == current.home.id { return current.home.displayName + " drive" }
        if drive.teamId == current.away.id { return current.away.displayName + " drive" }
        return "Drive"
    }

    private func playRow(_ play: SportsScoreEvent.Play) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(play.text).font(.headline).fixedSize(horizontal: false, vertical: true)
            HStack {
                if let period = play.period { Text("Period \(period)") }
                if let clock = play.clock { Text(clock).monospacedDigit() }
                Spacer()
                if let away = play.awayScore, let home = play.homeScore { Text("\(away) · \(home)").monospacedDigit() }
            }.font(.caption).foregroundStyle(.secondary)
        }
    }
    @ViewBuilder private var standingsView: some View {
        if let standings, let league = SportsScoreLeague(rawValue: event.league) {
            if standings.stale { Text("Standings show the last available update.").font(.caption).foregroundStyle(.secondary) }
            ForEach(standings.groups) { group in
                VStack(alignment: .leading, spacing: 18) {
                    Text(group.name).font(.headline)
                    ScrollView(.horizontal, showsIndicators: false) {
                        VStack(spacing: 0) {
                            HStack {
                                Text("Team").frame(width: 188, alignment: .leading)
                                ForEach(league.standingsColumns, id: \.key) { column in Text(column.label).frame(width: 46) }
                            }.font(.caption.weight(.semibold)).foregroundStyle(.secondary).padding(.bottom, 12)
                            ForEach(group.entries) { entry in
                                HStack {
                                    HStack(spacing: 8) {
                                        if let rank = entry.rank { Text(String(rank)).monospacedDigit().frame(width: 20, alignment: .leading) }
                                        SportsScoreLogo(team: entry.team).frame(width: 24, height: 24)
                                        Text(entry.team.displayName).lineLimit(1)
                                    }.frame(width: 188, alignment: .leading)
                                    ForEach(league.standingsColumns, id: \.key) { column in
                                        Text(entry.stats[column.key] ?? "—").monospacedDigit().frame(width: 46)
                                    }
                                }.font(.subheadline).padding(.vertical, 12)
                                Divider()
                            }
                        }
                    }
                }.padding(20).modifier(BluefinGlassSurface(cornerRadius: 28))
            }
            if standings.groups.isEmpty { Text("Standings are not available yet.").foregroundStyle(.secondary).padding() }
        } else if loadingStandings {
            ProgressView("Loading standings")
        } else {
            Text(standingsFailure ?? "Standings are not available yet.").foregroundStyle(.secondary).padding()
            if standingsFailure != nil { Button("Retry standings") { Task { await loadStandings() } } }
        }
    }
    private func number(_ value: String?) -> Double? {
        guard let value, let number = Double(value.replacingOccurrences(of: "%", with: "")), number.isFinite, number >= 0 else { return nil }
        return number
    }
    private var playerList: some View {
        let query = playerSearch.trimmingCharacters(in: .whitespacesAndNewlines)
        let matches = participants.filter { query.isEmpty || $0.name.localizedStandardContains(query) }
        return LazyVStack(alignment: .leading, spacing: 12) {
            TextField("Find a player in this game", text: $playerSearch)
                #if !os(tvOS)
                .textFieldStyle(.roundedBorder)
                #endif
            ForEach(matches) { player in
                let team = player.teamId == current.home.id ? current.home : current.away
                let followed = sports.saved?.preferences.players.contains(player.followKey) == true
                HStack {
                    VStack(alignment: .leading) {
                        Text(player.name).font(.headline)
                        Text(team.displayName).font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button {
                        Task { await followPlayer(player) }
                    } label: {
                        Label(followed ? "Following" : "Follow", systemImage: followed ? "star.fill" : "star")
                    }
                    .disabled(sports.saved == nil || sports.saving || sports.loading)
                    .accessibilityLabel((followed ? "Unfollow " : "Follow ") + player.name)
                }
                Divider()
            }
            if matches.isEmpty { Text("No players found for this game.").foregroundStyle(.secondary) }
            if let preferenceFailure { Text(preferenceFailure).foregroundStyle(.secondary) }
        }
    }

    private func followPlayer(_ player: SportsScorePlayer) async {
        guard let saved = sports.saved, let session = store.session,
              player.matches(current), participants.contains(where: { $0.followKey == player.followKey }) else { return }
        var preferences = saved.preferences
        if preferences.players.remove(player.followKey) == nil { preferences.players.insert(player.followKey) }
        preferenceFailure = nil
        let account = store.accountContext
        do { try await sports.save(preferences, session: session, expectedETag: saved.etag) }
        catch is CancellationError {} catch {
            if account == store.accountContext { preferenceFailure = error.localizedDescription }
        }
    }

    private func follow(_ team: SportsScoreTeam) async {
        var preferences = self.preferences
        let key = team.preferenceKey(league: event.league)
        if team.isFollowed(league: event.league, preferences: preferences) {
            preferences.teams.remove(key); preferences.teams.remove(team.id)
        } else { preferences.teams.insert(key) }
        preferenceFailure = nil
        guard let saved = sports.saved, let session = store.session else {
            if let data = try? JSONEncoder().encode(preferences), data.count <= 32_768 {
                deviceFollowing = data
            }
            return
        }
        do { try await sports.save(preferences, session: session, expectedETag: saved.etag) }
        catch is CancellationError {} catch { preferenceFailure = error.localizedDescription }
    }
    private func load() async {
        guard let league = SportsScoreLeague(rawValue: event.league) else { return }
        let context = store.accountContext
        loading = true
        defer { if store.accountContext == context { loading = false } }
        do {
            let (response, fromPublicFeed): (SportsScoreDetail, Bool) = try await withPublicFallback {
                let detail: SportsScoreDetail = try await store.authenticated("sportsEvent",
                    fields: ["league": event.league, "eventId": event.id])
                return (detail, false)
            } publicFeed: {
                (try await PublicSportsScoreboard.detail(event, league: league), true)
            }
            try Task.checkCancellation()
            guard store.accountContext == context else { return }
            guard response.provider == "ESPN", response.league == event.league, response.event.id == event.id,
                  response.event.away.id == event.away.id, response.event.home.id == event.home.id
            else { throw BluefinError.message("The scores feed returned a different game.") }
            let needsProgress = response.progression == nil && (current.isLive || response.event.isLive)
            let needsDrives = league == .nfl && !response.event.isScheduled && response.drives?.isEmpty != false
            if !fromPublicFeed, needsProgress || needsDrives,
               let supplement = try? await PublicSportsScoreboard.detail(event, league: league), !supplement.stale {
                try Task.checkCancellation()
                guard store.accountContext == context else { return }
                publicLiveDetail = supplement
            } else { publicLiveDetail = nil }
            detail = response; failure = nil
            #if os(iOS) && !targetEnvironment(macCatalyst)
            if #available(iOS 17.0, *) { SportsLiveActivity.shared.observe(publicLiveDetail ?? response) }
            #endif
        } catch is CancellationError {} catch {
            if !Task.isCancelled, store.accountContext == context { failure = "Game details couldn’t refresh." }
        }
    }

    private func loadStandings() async {
        guard let league = SportsScoreLeague(rawValue: event.league) else { return }
        let context = store.accountContext
        loadingStandings = true
        defer { if store.accountContext == context { loadingStandings = false } }
        do {
            let response: SportsScoreStandings = try await withPublicFallback {
                try await store.authenticated("sportsStandings", fields: ["league": event.league])
            } publicFeed: {
                try await PublicSportsScoreboard.standings(league)
            }
            try Task.checkCancellation()
            guard store.accountContext == context else { return }
            guard response.provider == "ESPN", response.league == event.league else {
                throw BluefinError.message("The scores feed returned different standings.")
            }
            standings = response; standingsFailure = nil
        } catch is CancellationError {} catch {
            if !Task.isCancelled, store.accountContext == context { standingsFailure = "Standings couldn’t refresh." }
        }
    }

    private func withPublicFallback<Value>(_ server: () async throws -> Value,
                                            publicFeed: () async throws -> Value) async throws -> Value {
        if store.session != nil {
            do { return try await server() }
            catch is CancellationError { throw CancellationError() }
            catch { try Task.checkCancellation() }
        }
        return try await publicFeed()
    }
}
