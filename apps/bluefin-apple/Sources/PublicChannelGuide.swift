import Foundation
import SwiftUI

struct PublicGuideProgram: Decodable, Sendable {
    let channelId: String
    let title: String
    let start: Date
    let end: Date
    let description: String?

    private enum CodingKeys: String, CodingKey { case channelId, title, start, end, description }
    init(from decoder: Decoder) throws {
        let fields = try decoder.container(keyedBy: CodingKeys.self)
        channelId = try fields.decode(String.self, forKey: .channelId)
        title = try fields.decode(String.self, forKey: .title)
        description = try fields.decodeIfPresent(String.self, forKey: .description)
        func instant(_ key: CodingKeys) throws -> Date {
            let value = try fields.decode(String.self, forKey: key)
            if let result = try? Date.ISO8601FormatStyle(includingFractionalSeconds: true).parse(value) {
                return result
            }
            return try Date.ISO8601FormatStyle().parse(value)
        }
        start = try instant(.start)
        end = try instant(.end)
    }
}

struct PublicChannelSchedule {
    let now: PublicGuideProgram?
    let next: PublicGuideProgram?

    init(_ programs: [PublicGuideProgram], at date: Date) {
        let current = programs.last { $0.start <= date && date < $0.end }
        now = current
        next = programs.first { $0.start > date && $0.start >= (current?.end ?? date) }
    }
}

struct PublicGuideListings: Decodable, Sendable {
    let programs: [PublicGuideProgram]

    func byChannel(_ ids: [String]) -> [String: [PublicGuideProgram]] {
        let requested = Set(ids)
        return Dictionary(grouping: programs.filter {
            requested.contains($0.channelId) && $0.end > $0.start &&
                !$0.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }, by: \.channelId).mapValues { $0.sorted { $0.start < $1.start } }
    }
}

struct PublicLiveGuideRows: View {
    let channels: [PublicLiveChannel]
    let revision: UUID
    @Environment(\.bluefinCategoryIsActive) private var active
    @State private var listings: [String: [PublicGuideProgram]] = [:]
    @State private var now = Date()
    @State private var loading = false

    private struct Load: Equatable {
        let ids: [String]
        let revision: UUID
    }

    var body: some View {
        let load = Load(ids: active ? channels.map(\.id) : [], revision: revision)
        ForEach(channels) { channel in
            let programs = listings[channel.id] ?? []
            NavigationLink {
                PublicLiveChannelDetail(channel: channel, programs: programs)
            } label: {
                PublicLiveChannelRow(channel: channel, schedule: .init(programs, at: now), loading: loading)
            }
            .accessibilityIdentifier(channel.id)
        }
        .task(id: load) {
            listings = [:]
            guard !load.ids.isEmpty else { loading = false; return }
            loading = true
            var nextRefresh = Date.distantPast
            while !Task.isCancelled {
                now = Date()
                if now >= nextRefresh {
                    do {
                        let page: PublicGuideListings = try await FreeLibraryAPI.request(
                            "publicLiveGuide", fields: ["channelIds": load.ids]
                        )
                        try Task.checkCancellation()
                        listings = page.byChannel(load.ids)
                    } catch {
                        if Task.isCancelled { return }
                    }
                    loading = false
                    nextRefresh = Date().addingTimeInterval(15 * 60)
                }
                do { try await Task.sleep(nanoseconds: 30_000_000_000) } catch { return }
            }
        }
    }
}

struct PublicStationArt: View {
    let channel: PublicLiveChannel
    @State private var image: CGImage?
    @State private var loadedURL: URL?

    private var stationMark: String {
        let words = channel.name.split(whereSeparator: \.isWhitespace)
        if words.count == 1 { return words[0].prefix(4).uppercased() }
        return words.prefix(3).compactMap(\.first).map(String.init).joined().uppercased()
    }

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: 10).fill(BluefinStyle.secondaryBackground)
            if let image, loadedURL == channel.artworkURL {
                Image(decorative: image, scale: 1).resizable().scaledToFit().padding(5)
            } else {
                Text(stationMark)
                    .font(.headline.weight(.bold)).foregroundStyle(BluefinStyle.brand)
                    .lineLimit(1).minimumScaleFactor(0.6).padding(4)
            }
        }
        .accessibilityHidden(true)
        .task(id: channel.artworkURL) {
            image = nil
            guard let url = channel.artworkURL else { loadedURL = nil; return }
            let result = await FreeLibraryImages.load(url)
            guard !Task.isCancelled else { return }
            image = result
            loadedURL = url
        }
    }
}

private struct PublicLiveChannelRow: View {
    let channel: PublicLiveChannel
    let schedule: PublicChannelSchedule
    let loading: Bool
    @Environment(\.dynamicTypeSize) private var dynamicType
    @Environment(\.horizontalSizeClass) private var sizeClass
    @ScaledMetric(relativeTo: .body) private var logoWidth: CGFloat = 70

    private var wide: Bool {
        #if os(tvOS)
        !dynamicType.isAccessibilitySize
        #else
        sizeClass == .regular && !dynamicType.isAccessibilitySize
        #endif
    }

    var body: some View {
        Group {
            if wide {
                HStack(alignment: .top, spacing: 20) {
                    station.frame(maxWidth: .infinity, alignment: .leading)
                    Divider()
                    if schedule.now != nil || schedule.next != nil {
                        currentListing.frame(maxWidth: .infinity, alignment: .leading)
                        Divider()
                        nextListing.frame(maxWidth: .infinity, alignment: .leading)
                    } else {
                        scheduleStatus.frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            } else {
                VStack(alignment: .leading, spacing: 8) { station; listings }
            }
        }
        .padding(.vertical, 8)
        .accessibilityElement(children: .combine)
    }

    private var station: some View {
        HStack(alignment: .top, spacing: 12) {
            PublicStationArt(channel: channel)
                .frame(width: min(logoWidth, 120), height: min(logoWidth, 120) * 0.7)
            VStack(alignment: .leading, spacing: 3) {
                Text(channel.name).font(.headline)
                let detail = [channel.country.map(PublicCatalogRegion.name),
                              channel.categories?.filter { !$0.isEmpty }.prefix(2).joined(separator: ", ")]
                    .compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
                if !detail.isEmpty { Text(detail).font(.caption).foregroundStyle(.secondary) }
                if !channel.description.isEmpty {
                    Text(channel.description).font(.subheadline).foregroundStyle(.secondary)
                        .lineLimit(dynamicType.isAccessibilitySize ? nil : 2)
                }
            }
        }
    }

    @ViewBuilder private var listings: some View {
        VStack(alignment: .leading, spacing: 5) {
            if schedule.now != nil || schedule.next != nil {
                currentListing
                nextListing
            } else {
                scheduleStatus
            }
        }
    }

    @ViewBuilder private var currentListing: some View {
        if let program = schedule.now {
            listing("Now", program)
        } else {
            Text("No current listing").font(.subheadline).foregroundStyle(.secondary)
        }
    }

    @ViewBuilder private var nextListing: some View {
        if let program = schedule.next {
            listing("Next", program)
        } else {
            Text("No upcoming listing").font(.subheadline).foregroundStyle(.secondary)
        }
    }

    private var scheduleStatus: some View {
        Text(loading ? "Loading schedule" : "Schedule unavailable")
            .font(.subheadline).foregroundStyle(.secondary)
    }

    private func listing(_ label: LocalizedStringKey, _ program: PublicGuideProgram) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(label).fontWeight(.semibold)
                Text(program.start, style: .time)
            }.font(.caption).foregroundStyle(.secondary)
            Text(program.title).font(.subheadline).lineLimit(dynamicType.isAccessibilitySize ? nil : 2)
        }
    }
}
