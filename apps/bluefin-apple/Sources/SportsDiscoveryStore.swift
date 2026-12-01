import SwiftUI

@MainActor final class SportsDiscoveryStore: ObservableObject {
    typealias Fetch = @Sendable (SportsDiscoveryRequest, String?) async throws -> SportsDiscoveryResponse
    @Published private(set) var response: SportsDiscoveryResponse?
    @Published private(set) var loading = false
    @Published private(set) var failure: String?
    @Published private(set) var names: [String: SportsDiscoveryRecord] = [:]
    @Published private(set) var details: SportsDiscoveryResponse?
    @Published private(set) var detailFailure: String?
    @Published private(set) var loadingDetails = false
    @Published private var pages: [Int: SportsDiscoveryResponse] = [:]
    private(set) var wantsDetails = false
    private let fetch: Fetch
    private var request: SportsDiscoveryRequest?
    private var generation = UUID()
    private var detailGeneration = UUID()
    private var cursors: [String?] = [nil]
    private var nameOrder: [String] = []
    private var emptyPageRun = 0
    private struct Attempt {
        let pages: [Int]
        var reset = false
        var replaceWindow = false
    }
    private var retryPoint: Attempt?
    init(fetch: @escaping Fetch = { request, cursor in try await PublicSportsDiscovery.load(request, cursor: cursor) }) {
        self.fetch = fetch
    }
    var firstPage: Int { pages.keys.min() ?? 0 }
    var page: Int { pages.keys.max() ?? 0 }
    var canPrevious: Bool { firstPage > 0 }
    var canNext: Bool { pages[page]?.nextCursor != nil && page < 2047 }
    private var ordered: [SportsDiscoveryResponse] { pages.keys.sorted().compactMap { pages[$0] } }
    var records: [SportsDiscoveryRecord] { ordered.flatMap { $0.items ?? [] } }
    var events: [SportsDiscoveryEvent] { ordered.flatMap { $0.events ?? [] } }
    var contests: [SportsDiscoveryContest] { ordered.flatMap { $0.contests ?? [] } }
    var participants: [SportsDiscoveryParticipant] { ordered.flatMap { $0.contest?.participants ?? [] } }
    var isStale: Bool { ordered.contains(where: \.isStale) || failure != nil || detailFailure != nil }
    var visiblePageCount: Int { pages.count }
    var canAutoContinue: Bool { canNext && emptyPageRun < 5 }

    func invalidate() {
        generation = UUID(); detailGeneration = UUID()
        loading = false; loadingDetails = false
    }
    func activate(_ next: SportsDiscoveryRequest, current: () -> Bool) async {
        if request != next {
            invalidate(); request = next; response = nil; details = nil; pages = [:]
            failure = nil; detailFailure = nil; wantsDetails = false; cursors = [nil]
            retryPoint = nil; names = [:]; nameOrder = []; emptyPageRun = 0
        }
        guard !loading else { return }
        if let retryPoint { await load(retryPoint, current: current) }
        else { await load(Attempt(pages: pages.isEmpty ? [0] : pages.keys.sorted()), current: current) }
    }
    func refresh(_ next: SportsDiscoveryRequest, current: () -> Bool) async {
        guard request == next else { await activate(next, current: current); return }
        await load(Attempt(pages: [0], reset: true), current: current)
    }
    func retry(current: () -> Bool) async {
        guard !loading else { return }
        await load(retryPoint ?? Attempt(pages: pages.isEmpty ? [0] : pages.keys.sorted()), current: current)
    }
    func move(_ delta: Int, automatic: Bool = false, current: () -> Bool) async {
        guard !loading, !automatic || canAutoContinue else { return }
        if !automatic { emptyPageRun = 0 }
        if delta < 0 {
            guard canPrevious else { return }
            await load(Attempt(pages: [firstPage - 1], replaceWindow: true), current: current)
        } else {
            guard canNext, let cursor = pages[page]?.nextCursor else { return }
            let target = page + 1
            guard !cursors.prefix(target).compactMap({ $0 }).contains(cursor) else {
                failure = "The provider repeated a continuation. Refresh this selection."; return
            }
            if cursors.count == target { cursors.append(cursor) }
            else if target < cursors.count { cursors[target] = cursor }
            else { return }
            await load(Attempt(pages: [target]), current: current)
        }
    }
    private func identifiers(_ result: SportsDiscoveryResponse) -> [String] {
        if let rows = result.items { return rows.map(\.id) }
        if let rows = result.events { return rows.map(\.id) }
        if let rows = result.contests { return rows.map(\.id) }
        return result.contest?.participants.map(\.id) ?? []
    }
    private func load(_ attempt: Attempt, current: () -> Bool) async {
        guard let request, current(), !attempt.pages.isEmpty, attempt.pages.count <= 4,
              attempt.pages.allSatisfy({ $0 >= 0 && $0 < cursors.count }) else { return }
        let owner = UUID(); generation = owner; loading = true; failure = nil; retryPoint = attempt
        defer { if generation == owner { loading = false } }
        do {
            var fresh: [Int: SportsDiscoveryResponse] = [:]
            for target in attempt.pages {
                let result = try await fetch(request, attempt.reset ? nil : cursors[target])
                try Task.checkCancellation(); try result.validate(for: request)
                guard generation == owner, self.request == request, current() else { return }
                fresh[target] = result
            }
            var window = attempt.reset || attempt.replaceWindow ? [:] : pages
            for (target, result) in fresh { window[target] = result }
            while window.count > 4 { if let first = window.keys.min() { window.removeValue(forKey: first) } }
            let ids = window.keys.sorted().flatMap { identifiers(window[$0]!) }
            guard Set(ids).count == ids.count else {
                throw SportsDiscoveryValidation.failure()
            }
            if attempt.reset { cursors = [nil] }
            for target in fresh.keys.sorted() {
                if let cursor = fresh[target]?.nextCursor {
                    let following = target + 1
                    if cursors.count == following { cursors.append(cursor) }
                    else if following < cursors.count { cursors[following] = cursor }
                }
            }
            if attempt.reset || attempt.replaceWindow || attempt.pages.count > 1 { emptyPageRun = 0 }
            for target in fresh.keys.sorted() {
                if let value = fresh[target] { emptyPageRun = identifiers(value).isEmpty ? emptyPageRun + 1 : 0 }
            }
            pages = window; response = fresh[attempt.pages.last ?? 0]
            retryPoint = nil; loading = false
            // Detailed data belongs to the same exact request. Retain it while
            // polling and when optional summary refresh fails.
            let rows = fresh.keys.sorted().flatMap { fresh[$0]?.items ?? [] }
            await resolveNames(rows, owner: owner, current: current)
        } catch is CancellationError {
        } catch {
            if generation == owner, current(), !Task.isCancelled {
                failure = "This selection could not refresh. The last available response is retained. Retry this page, or refresh from the first page if the results changed."
            }
        }
    }
    func loadDetails(current: () -> Bool) async {
        guard var selected = request, selected.operation == .contest,
              response?.contest?.detailCapabilities.summary == true, !loadingDetails, current() else { return }
        selected.detail = true; wantsDetails = true
        let owner = UUID(); detailGeneration = owner; loadingDetails = true; detailFailure = nil
        defer { if detailGeneration == owner { loadingDetails = false } }
        do {
            let result = try await fetch(selected, nil)
            try Task.checkCancellation(); try result.validate(for: selected)
            var base = selected; base.detail = false
            guard detailGeneration == owner, current(), request == base else { return }
            details = result
        } catch is CancellationError {
        } catch {
            if detailGeneration == owner, current(), !Task.isCancelled {
                detailFailure = "Detailed statistics could not refresh. The last available details remain visible."
            }
        }
    }
    private func resolveNames(_ records: [SportsDiscoveryRecord], owner: UUID, current: () -> Bool) async {
        let wanted = records.filter { $0.nameStatus == "providerKey" && names[$0.id] == nil }
        for start in stride(from: 0, to: wanted.count, by: 2) {
            guard generation == owner, current(), !Task.isCancelled else { return }
            let batch = Array(wanted[start..<min(start + 2, wanted.count)])
            let fetch = self.fetch
            let resolved = await withTaskGroup(of: SportsDiscoveryRecord?.self, returning: [SportsDiscoveryRecord].self) { group in
                for record in batch {
                    group.addTask {
                        let request = SportsDiscoveryRequest(operation: .info, competitionId: record.id)
                        guard let result = try? await fetch(request, nil),
                              (try? result.validate(for: request)) != nil else { return nil }
                        return result.competition
                    }
                }
                var result: [SportsDiscoveryRecord] = []
                for await record in group { if let record { result.append(record) } }
                return result
            }
            guard generation == owner, current(), !Task.isCancelled else { return }
            for record in resolved {
                names[record.id] = record; nameOrder.removeAll { $0 == record.id }; nameOrder.append(record.id)
            }
            while nameOrder.count > 80 { names.removeValue(forKey: nameOrder.removeFirst()) }
        }
    }
}
