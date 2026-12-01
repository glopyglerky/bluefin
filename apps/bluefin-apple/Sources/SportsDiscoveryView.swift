import SwiftUI

struct SportsDiscoveryView: View {
    @ObservedObject var sports: SportsStore
    @EnvironmentObject private var library: LibraryStore
    @State private var steps: [Step] = []
    @State private var day = SportsScoreDate.key(Date())
    @State private var dateDraft = SportsScoreDate.key(Date())
    @State private var dateFailure: String?
    @StateObject private var following = SportsDiscoveryFollowingStore()
    @State private var showingFollowing = false
    @State private var followingLoadContext: UUID?
    @AppStorage(SportsPreferences.deviceFollowingKey) private var deviceFollowing = Data()
    private struct Step { let title: String; var request: SportsDiscoveryRequest }
    private var request: SportsDiscoveryRequest { steps.last?.request ?? SportsDiscoveryRequest() }
    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Spacer()
                Button { showingFollowing = true } label: {
                    Label("Following" + (following.targets.isEmpty ? "" : " (\(following.targets.count))"), systemImage: "star")
                }.buttonStyle(.bordered).accessibilityIdentifier("sportsDiscoveryFollowing")
            }.padding(.horizontal, 20).padding(.top, 8)
            if let failure = following.failure {
                VStack(alignment: .leading, spacing: 6) {
                    Text(failure).font(.caption).foregroundStyle(.secondary)
                    Button("Reload following") { Task { await reloadFollowing() } }
                        .disabled(following.saving || sports.loading || sports.saving)
                }.padding(.horizontal, 20).padding(.vertical, 8)
            }
            if !steps.isEmpty {
                HStack {
                    Button { steps.removeLast() } label: { Label("Back", systemImage: "chevron.left") }
                    Spacer()
                    Text(steps.last?.title ?? "Explore sports").font(.headline).lineLimit(2)
                }.padding(.horizontal, 20).padding(.vertical, 12)
            }
            if request.operation == .competition {
                dateControls.padding(.horizontal, 20).padding(.bottom, 12)
            }
            SportsDiscoveryPage(request: request, sports: sports, following: following, selectRecord: select,
                selectEvent: select, selectContest: select)
                .id(request.key + "|" + String(describing: library.accountContext))
        }
        .background(BluefinBackground()).navigationTitle("Explore sports")
        .modifier(MusicNavigationTitle(large: false))
        .sheet(isPresented: $showingFollowing) {
            NavigationView {
                SportsDiscoveryFollowingView(following: following, sports: sports, initialDate: day,
                    reload: reloadFollowing, openCompetition: openFollowing)
                    .environmentObject(library)
            }.navigationViewStyle(.stack)
        }
        .task(id: library.accountContext) { await reloadFollowing() }
        .onChange(of: library.accountContext) { _ in
            steps = []; showingFollowing = false
            if !following.isBound(sports: sports, session: library.session, context: library.accountContext) {
                followingLoadContext = nil; following.invalidate()
            }
        }
        .onChange(of: sports.accountGeneration) { _ in
            if following.preferences != nil,
               !following.isBound(sports: sports, session: library.session, context: library.accountContext) {
                followingLoadContext = nil; following.invalidate()
            }
        }
        .onChange(of: sports.saved?.etag) { _ in
            if following.preferences == nil, followingLoadContext == library.accountContext {
                Task { await reloadFollowing() }
            }
        }
        .onChange(of: deviceFollowing) { data in following.markDeviceChange(data, signedIn: library.session != nil) }
    }
    private func reloadFollowing() async {
        let context = library.accountContext
        let session = library.session
        followingLoadContext = context
        await sports.connect(session)
        guard !Task.isCancelled, library.accountContext == context else { return }
        followingLoadContext = context
        if session == nil || sports.saved != nil || !sports.loading {
            following.capture(sports: sports, session: session, context: context)
        }
    }
    private func openFollowing(_ choice: SportsDiscoveryFollowChoice, date: String) {
        guard let request = try? SportsDiscoveryFollowing.request(for: choice.target, date: date) else { return }
        day = date; dateDraft = date; dateFailure = nil
        steps = [Step(title: choice.competitionName, request: request)]
        showingFollowing = false
    }
    private var dateControls: some View {
        VStack(spacing: 8) {
            HStack {
                Button("Previous day") { moveDay(-1) }
                Spacer()
                Button("Today") { setDay(SportsScoreDate.key(Date())) }
                Spacer()
                Button("Next day") { moveDay(1) }
            }.font(.callout)
            HStack {
                TextField("YYYY-MM-DD", text: $dateDraft)
                    #if !os(tvOS)
                    .textFieldStyle(.roundedBorder)
                    #endif
                    .accessibilityLabel("Sports date in year month day format")
                Button("Go") {
                    if SportsDiscoveryValidation.date(dateDraft) { setDay(dateDraft) }
                    else { dateFailure = "Enter a valid date from 1900 through 2200." }
                }
            }
            if let dateFailure { Text(dateFailure).font(.caption).foregroundStyle(.secondary) }
        }
    }
    private func setDay(_ value: String) {
        guard SportsDiscoveryValidation.date(value) else { return }
        day = value; dateDraft = value; dateFailure = nil
        if let index = steps.lastIndex(where: { $0.request.operation == .competition }) {
            steps[index].request.date = value
            steps = Array(steps.prefix(index + 1))
        }
    }
    private func moveDay(_ delta: Int) {
        let formatter = DateFormatter()
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = TimeZone(secondsFromGMT: 0); formatter.dateFormat = "yyyy-MM-dd"
        if let value = formatter.date(from: day),
           let next = formatter.calendar.date(byAdding: .day, value: delta, to: value) {
            setDay(formatter.string(from: next))
        }
    }
    private func select(_ record: SportsDiscoveryRecord) {
        let next = request.sport == nil && request.operation == .directory
            ? SportsDiscoveryRequest(operation: .directory, sport: record.sport)
            : SportsDiscoveryRequest(operation: .competition, competitionId: record.id, date: day)
        steps.append(Step(title: record.name, request: next))
    }
    private func select(_ event: SportsDiscoveryEvent) {
        guard let competition = request.competitionId, let date = request.date else { return }
        steps.append(Step(title: event.name, request: SportsDiscoveryRequest(operation: .event,
            competitionId: competition, date: date, eventId: event.id)))
    }
    private func select(_ contest: SportsDiscoveryContest) {
        guard let competition = request.competitionId, let date = request.date, let event = request.eventId else { return }
        steps.append(Step(title: contest.name ?? "Contest", request: SportsDiscoveryRequest(operation: .contest,
            competitionId: competition, date: date, eventId: event, contestId: contest.id, participantIds: contest.selectionIds)))
    }
}

private struct SportsDiscoveryPage: View {
    let request: SportsDiscoveryRequest
    @ObservedObject var sports: SportsStore
    @ObservedObject var following: SportsDiscoveryFollowingStore
    let selectRecord: (SportsDiscoveryRecord) -> Void
    let selectEvent: (SportsDiscoveryEvent) -> Void
    let selectContest: (SportsDiscoveryContest) -> Void
    @EnvironmentObject private var library: LibraryStore
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.bluefinCategoryIsActive) private var categoryActive
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @StateObject private var feed = SportsDiscoveryStore()
    @State private var visible = false
    private var refreshKey: String {
        request.key + "|" + String(describing: library.accountContext) + "|\(visible)|\(categoryActive)|\(scenePhase == .active)"
    }
    private var active: Bool { visible && categoryActive && scenePhase == .active }
    private var displayed: SportsDiscoveryResponse? { feed.details ?? feed.response }
    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 18) {
                if let name = displayed?.competition?.name { Text(name).font(.title2.bold()) }
                HStack {
                    Text(request.operation == .directory && request.sport == nil
                        ? "Choose a sport" : request.operation == .directory ? "Choose a competition" : "Reported events and results")
                        .font(.headline)
                    Spacer()
                    Button("Refresh") { run { current in
                        await feed.refresh(request, current: current)
                        if feed.wantsDetails { await feed.loadDetails(current: current) }
                    } }
                        .disabled(feed.loading)
                }
                if feed.loading { ProgressView("Loading sports").frame(maxWidth: .infinity) }
                if let failure = feed.failure {
                    Text(failure).font(.callout).foregroundStyle(.secondary)
                    Button("Retry sports feed") { run { current in await feed.retry(current: current) } }
                        .disabled(feed.loading)
                }
                if let response = displayed {
                    availability(response)
                    if response.items != nil {
                        ForEach(feed.records) { row in
                            let item = feed.names[row.id] ?? row
                            Button { selectRecord(item) } label: {
                                HStack {
                                    VStack(alignment: .leading, spacing: 6) {
                                        Text(item.name).font(.headline)
                                        if item.nameStatus == "providerKey" {
                                            Text("Provider key · \(item.slug ?? item.id)").font(.caption).foregroundStyle(.secondary)
                                        }
                                    }
                                    Spacer(); Image(systemName: "chevron.right")
                                }.frame(maxWidth: .infinity, minHeight: 52).contentShape(Rectangle())
                            }.buttonStyle(.plain).accessibilityIdentifier("sportsCompetition-" + item.id)
                            Divider()
                        }
                    }
                    if response.events != nil {
                        ForEach(feed.events) { event in
                            Button { selectEvent(event) } label: { eventRow(event) }
                                .buttonStyle(.plain).accessibilityIdentifier("sportsDiscoveryEvent-" + event.id)
                            Divider()
                        }
                    }
                    if let event = response.event {
                        eventRow(event)
                        if response.contests != nil {
                            ForEach(feed.contests) { contest in
                                Button { selectContest(contest) } label: { contestSummary(contest) }
                                    .buttonStyle(.plain).accessibilityIdentifier("sportsDiscoveryContest-" + contest.id)
                                Divider()
                            }
                        }
                        if let contest = response.contest { contestDetail(contest, response: response) }
                        if let coverage = response.coverage { coverageView(coverage, event: event) }
                    }
                    HStack {
                        Text(response.isStale || feed.isStale ? "Last available ESPN response" : "ESPN")
                        Spacer()
                        if let fetched = SportsScoreDate.parse(response.fetchedAt) { Text(fetched, style: .time) }
                    }.font(.caption).foregroundStyle(.secondary)
                    if let total = response.total { Text("\(total) reported records").font(.caption).foregroundStyle(.secondary) }
                    paging
                    if feed.canNext && !feed.canAutoContinue {
                        Text("The provider returned several empty pages. Choose Next page to continue.")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    if feed.canAutoContinue && feed.failure == nil {
                        Color.clear.frame(height: 1).accessibilityHidden(true)
                            .id("sports-next-" + String(feed.page))
                            .onAppear {
                                guard active, !feed.loading else { return }
                                run { current in await feed.move(1, automatic: true, current: current) }
                            }
                    }
                }
                if request.operation == .directory {
                    Text("The directory can include historical competitions. A listed competition does not guarantee a current schedule or live data.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                NavigationLink(destination: SportsGuideDashboard(sports: sports)) {
                    Label("Sports on your live TV", systemImage: "tv")
                }.buttonStyle(.bordered)
            }.padding(20).frame(maxWidth: 960).frame(maxWidth: .infinity)
        }
        .onAppear { visible = true }
        .onDisappear { visible = false; feed.invalidate() }
        .onChange(of: scenePhase) { phase in if phase != .active { feed.invalidate() } }
        .task(id: refreshKey) {
            guard active, !library.preview else { return }
            let context = library.accountContext
            let current = { active && library.accountContext == context }
            await feed.activate(request, current: current)
            if feed.wantsDetails { await feed.loadDetails(current: current) }
            while request.polls, !Task.isCancelled, current() {
                do { try await Task.sleep(nanoseconds: 30_000_000_000) } catch { return }
                guard current() else { return }
                await feed.activate(request, current: current)
                if feed.wantsDetails { await feed.loadDetails(current: current) }
            }
        }
        .bluefinRefresh {
            let context = library.accountContext
            let current = { active && library.accountContext == context }
            await feed.refresh(request, current: current)
            if feed.wantsDetails { await feed.loadDetails(current: current) }
        }
    }
    private func run(_ action: @escaping (() -> Bool) async -> Void) {
        let context = library.accountContext
        Task { await action { active && library.accountContext == context } }
    }
    private var paging: some View {
        HStack {
            Button("Previous page") { run { current in await feed.move(-1, current: current) } }
                .disabled(!feed.canPrevious || feed.loading)
            Spacer()
            Text(feed.firstPage == feed.page ? "Page \(feed.page + 1)"
                : "Pages \(feed.firstPage + 1)–\(feed.page + 1)").font(.caption)
            Spacer()
            Button("Next page") { run { current in await feed.move(1, current: current) } }
                .disabled(!feed.canNext || feed.loading)
        }.padding(.vertical, 10)
    }
    @ViewBuilder private func availability(_ value: SportsDiscoveryResponse) -> some View {
        if value.availability == "empty" { Text("No records were reported for this selection. Try another date or competition.") }
        if value.availability == "unsupported" {
            Text("The provider returned this event in a format that Bluefin cannot currently present completely. This does not mean there are no events.")
        }
        if value.availability == "partial" || (value.unsupportedRecords ?? 0) > 0 {
            Text("Some provider records could not be represented. Showing the records with verified identities.")
                .font(.callout).foregroundStyle(.secondary)
        }
    }
    private func eventRow(_ event: SportsDiscoveryEvent) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(event.name).font(.title3.bold())
            status(event.status)
            if let date = event.date.flatMap(SportsScoreDate.parse) { Text(date, style: .date).font(.caption) }
            Text(kindLabel(event.kind) + " · \(event.contestCount) \(event.contestCount == 1 ? "contest" : "contests")")
                .font(.caption).foregroundStyle(.secondary)
            ForEach(event.participants) { person in participantLine(person) }
        }.frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 8).contentShape(Rectangle())
    }
    private func contestSummary(_ contest: SportsDiscoveryContest) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(contest.grouping?.name ?? contest.name ?? kindLabel(contest.kind)).font(.headline)
            if let round = contest.round { Text(round).font(.subheadline) }
            status(contest.status)
            ForEach(contest.participants) { person in participantLine(person) }
            Text("\(contest.participantCount) participants · \(kindLabel(contest.kind))").font(.caption).foregroundStyle(.secondary)
        }.frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 8).contentShape(Rectangle())
    }
    private func participantLine(_ person: SportsDiscoveryParticipant) -> some View {
        HStack {
            Text(person.name).font(.headline).frame(maxWidth: .infinity, alignment: .leading)
            if person.winner == true { Image(systemName: "checkmark").accessibilityLabel("Reported winner") }
            if let score = person.score { Text(score).font(.title3.monospacedDigit()).bold() }
        }
    }
    private func status(_ value: SportsDiscoveryStatus) -> some View {
        HStack(spacing: 8) {
            if value.state == "in" { Image(systemName: "circle.fill").font(.caption2).foregroundStyle(BluefinStyle.accent) }
            Text(value.label).font(.subheadline.weight(.semibold))
            if let clock = value.clock { Text(clock).monospacedDigit() }
        }.accessibilityElement(children: .combine)
    }
    @ViewBuilder private func contestDetail(_ contest: SportsDiscoveryContest, response: SportsDiscoveryResponse) -> some View {
        status(contest.status)
        if let round = contest.round { Text(round).font(.headline) }
        SportsDiscoveryLiveState(contest: contest)
        ForEach(feed.details == nil ? feed.participants : contest.participants) { person in
            VStack(alignment: .leading, spacing: 10) {
                participantLine(person)
                    .animation(reduceMotion ? nil : .easeInOut(duration: 0.25), value: person.score)
                if let competitionId = request.competitionId {
                    ForEach(SportsDiscoveryFollowing.choices(competitionId: competitionId,
                        competitionName: response.competition?.name ?? competitionId, participant: person)) { choice in
                        SportsDiscoveryFollowButton(choice: choice, following: following, sports: sports)
                    }
                }
                if !person.members.isEmpty {
                    Text(person.members.map(\.name).joined(separator: " · ")).font(.subheadline).foregroundStyle(.secondary)
                }
                ForEach(Array(person.metrics.enumerated()), id: \.offset) { _, metric in
                    HStack { Text(metric.label); Spacer(); Text(metric.value).monospacedDigit() }.font(.callout)
                }
                ForEach(Array(person.segments.enumerated()), id: \.offset) { _, segment in
                    SportsDiscoveryScoreSegment(segment: segment)
                }
            }.padding(16).background(BluefinStyle.secondaryBackground, in: RoundedRectangle(cornerRadius: 18))
        }
        if contest.detailCapabilities.summary {
            Button(feed.loadingDetails ? "Loading details" : feed.details == nil ? "Load statistics and play-by-play" : "Refresh statistics and play-by-play") {
                run { current in await feed.loadDetails(current: current) }
            }.buttonStyle(.bordered).disabled(feed.loadingDetails)
        } else if contest.detailCapabilities.plays == "unsupported" {
            Text("Play-by-play is not available for this format. Reported participant scores, rounds and metrics are shown above.")
                .font(.caption).foregroundStyle(.secondary)
        }
        if let problem = feed.detailFailure {
            Text(problem).font(.callout).foregroundStyle(.secondary)
            Button("Retry detailed feed") { run { current in await feed.loadDetails(current: current) } }.disabled(feed.loadingDetails)
        }
        if !contest.stats.isEmpty {
            Text("Statistics").font(.title3.bold())
            let home = contest.participants.first(where: { $0.side == "home" })?.name ?? "Home"
            let away = contest.participants.first(where: { $0.side == "away" })?.name ?? "Away"
            ForEach(Array(contest.stats.enumerated()), id: \.offset) { _, stat in
                VStack(alignment: .leading, spacing: 4) {
                    Text(stat.label).font(.headline)
                    Text("\(away): \(stat.away ?? "Not reported") · \(home): \(stat.home ?? "Not reported")").font(.callout)
                }
            }
        }
        if !contest.drives.isEmpty {
            Text("Drives").font(.title3.bold())
            let byID = Dictionary(uniqueKeysWithValues: contest.plays.map { ($0.id, $0) })
            ForEach(contest.drives.reversed()) { drive in
                SportsDriveDisclosure {
                    ForEach(drive.playIds.compactMap { byID[$0] }) { play in
                        Text(play.text).font(.callout).padding(.vertical, 4)
                    }
                } label: {
                    VStack(alignment: .leading, spacing: 5) {
                        let name = contest.participants.first(where: { $0.id == drive.teamId })?.name
                        Text(name.map { $0 + " drive" } ?? "Reported drive").font(.headline)
                        if let result = drive.result { Text(result).font(.subheadline) }
                        if let description = drive.description { Text(description).font(.caption) }
                        Text("\(drive.playIds.count) reported plays" + (drive.scoring == true ? " · Scoring drive" : ""))
                            .font(.caption).foregroundStyle(.secondary)
                    }
                }.padding(.vertical, 5)
            }
        }
        if !contest.plays.isEmpty {
            Text("Play-by-play").font(.title3.bold())
            ForEach(contest.plays.reversed()) { play in
                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        if let period = play.period { Text("Period \(period)") }
                        if let clock = play.clock { Text(clock).monospacedDigit() }
                        if play.scoring { Text("Scoring play").bold() }
                    }.font(.caption).foregroundStyle(.secondary)
                    Text(play.text).font(.callout)
                }.padding(.vertical, 5)
            }
        }
    }
    private func coverageView(_ value: SportsDiscoveryCoverage, event: SportsDiscoveryEvent) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Event coverage").font(.title3.bold())
            Text("These are listings for the parent event. They do not verify every session, your region, subscription access, or an in-app radio stream.")
                .font(.caption).foregroundStyle(.secondary)
            if value.offers.isEmpty { Text("No broadcaster listings were reported for this event.").font(.callout) }
            ForEach(value.offers) { offer in
                VStack(alignment: .leading, spacing: 4) {
                    Text(offer.broadcaster).font(.headline)
                    Text(([offer.medium] + [offer.reportedCountry.map { "Reported country: " + $0 }, offer.market, offer.language].compactMap { $0 }).joined(separator: " · "))
                        .font(.caption).foregroundStyle(.secondary)
                    if let url = SportsDiscoveryValidation.eventURL(offer.sourceUrl, eventId: event.id, competitionId: request.competitionId) {
                        Link("View publisher listing", destination: url)
                    }
                }
            }
        }
    }
    private func kindLabel(_ kind: String) -> String {
        switch kind { case "teamMatch": return "Team match"; case "athleteMatch": return "Athlete match"
        case "leaderboard": return "Leaderboard"; case "tournament": return "Tournament or event sessions"
        default: return "Unsupported format" }
    }
}

private struct SportsDriveDisclosure<Content: View, Label: View>: View {
    @ViewBuilder let content: () -> Content
    @ViewBuilder let label: () -> Label
    #if os(tvOS)
    @State private var expanded = false
    #endif

    var body: some View {
        #if os(tvOS)
        VStack(alignment: .leading) {
            Button { expanded.toggle() } label: {
                HStack {
                    label()
                    Spacer()
                    Image(systemName: expanded ? "chevron.down" : "chevron.right")
                        .accessibilityHidden(true)
                }
            }
            .accessibilityValue(expanded ? "Expanded" : "Collapsed")
            if expanded { content() }
        }
        #else
        DisclosureGroup(content: content, label: label)
        #endif
    }
}

private struct SportsDiscoveryScoreSegment: View {
    let segment: SportsDiscoverySegment
    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack {
                Text(segment.title); Spacer(); Text(segment.value).monospacedDigit()
                if let tiebreak = segment.tiebreak { Text("Tie-break " + tiebreak).font(.caption) }
                if segment.winner == true { Image(systemName: "checkmark").accessibilityLabel("Reported segment winner") }
            }
            ForEach(Array(segment.children.enumerated()), id: \.offset) { _, child in
                AnyView(SportsDiscoveryScoreSegment(segment: child)).padding(.leading, 12)
            }
        }.font(.callout)
    }
}

private struct SportsDiscoveryLiveState: View {
    let contest: SportsDiscoveryContest
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    private var possession: String? {
        let id = contest.reportedState?.possessionTeamId ?? contest.state.possessionParticipantId
        return contest.participants.first { $0.id == id }?.name
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if contest.status.state == "in" {
                if let possession { Label(possession + " in possession", systemImage: "circle.inset.filled").font(.headline) }
                if let down = contest.football?.downAndDistance ?? contest.state.downAndDistance { Text(down) }
                if let yards = contest.football?.yardsToEndzone ?? contest.state.yardsToEndzone {
                    Text("\(yards) yards to the end zone").font(.callout)
                    ProgressView(value: Double(100 - yards), total: 100)
                        .accessibilityLabel("Reported distance to the end zone")
                        .accessibilityValue("\(yards) yards")
                        .animation(reduceMotion ? nil : .easeInOut(duration: 0.25), value: yards)
                }
                let baseball = contest.reportedState?.baseball
                if let balls = baseball?.balls ?? contest.state.balls { Text("Balls: \(balls)") }
                if let strikes = baseball?.strikes ?? contest.state.strikes { Text("Strikes: \(strikes)") }
                if let outs = baseball?.outs ?? contest.state.outs { Text("Outs: \(outs)") }
                bases
            }
            if let latest = contest.latestPlay { Text(latest.text).font(.callout).accessibilityLabel("Latest reported play: " + latest.text) }
        }.frame(maxWidth: .infinity, alignment: .leading)
    }
    @ViewBuilder private var bases: some View {
        let baseball = contest.reportedState?.baseball
        let first = baseball?.onFirst ?? contest.state.onFirst
        let second = baseball?.onSecond ?? contest.state.onSecond
        let third = baseball?.onThird ?? contest.state.onThird
        if first != nil || second != nil || third != nil {
            HStack(spacing: 16) {
                base("First base", first); base("Second base", second); base("Third base", third)
            }
        }
    }
    private func base(_ label: String, _ occupied: Bool?) -> some View {
        VStack(spacing: 4) {
            Image(systemName: occupied == true ? "diamond.fill" : occupied == false ? "diamond" : "questionmark.diamond")
                .foregroundStyle(BluefinStyle.accent)
                .animation(reduceMotion ? nil : .easeInOut(duration: 0.25), value: occupied)
            Text(label).font(.caption2)
        }.accessibilityElement(children: .ignore)
            .accessibilityLabel(label + ": " + (occupied == true ? "occupied" : occupied == false ? "empty" : "not reported"))
    }
}
