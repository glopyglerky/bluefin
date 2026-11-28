import SwiftUI
import MusicKit
import UIKit

struct AppleMusicView: View {
    @EnvironmentObject private var store: LibraryStore
    var requestedURL: URL? = nil
    var canOpen: () -> Bool = { true }
    var body: some View {
        AppleMusicContent(model: store.appleMusic, requestedURL: requestedURL, canOpen: canOpen).environmentObject(store)
    }
}

/// Exact-title entry from discovery. Catalog availability is not subscriber entitlement.
struct AppleMusicOfferButton: View {
    let url: URL
    var canOpen: () -> Bool = { true }
    @EnvironmentObject private var store: LibraryStore
    @State private var showingConnection = false

    var body: some View {
        if AppleMusicCatalogReference(url: url) != nil {
            Button {
                guard canOpen() else { return }
                store.appleMusic.bind(to: store)
                if store.appleMusic.connected && store.appleMusic.canPlay {
                    store.appleMusic.playCatalogURL(url, canOpen: canOpen)
                } else { showingConnection = true }
            } label: { Label("Play in Bluefin", systemImage: "play.circle.fill") }
            .disabled(store.preview || store.signingOut || store.startingPlayback)
            .sheet(isPresented: $showingConnection) {
                NavigationView {
                    AppleMusicView(requestedURL: url, canOpen: canOpen)
                        .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { showingConnection = false } } }
                }.environmentObject(store)
            }
        }
    }
}

private struct AppleMusicContent: View {
    @ObservedObject var model: AppleMusicConnection
    let requestedURL: URL?
    let canOpen: () -> Bool
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.scenePhase) private var scenePhase
    @State private var disconnecting = false

    var body: some View {
        List {
            Section {
                Label("Apple Music", systemImage: "music.note")
                    .font(.title2.bold())
                Text("Listen in Bluefin with the Apple Music account signed in on this device.")
                    .foregroundStyle(.secondary)
                if store.session == nil || store.preview {
                    Text("Sign in to Bluefin to connect Apple Music to your account.")
                } else if model.connected {
                    Label(model.canPlay ? "Connected · Subscription playback available" : "Connected · Subscription required",
                          systemImage: model.canPlay ? "checkmark.circle.fill" : "person.crop.circle.badge.exclamationmark")
                    Button("Check access again") { model.refreshIfConnected() }.disabled(model.checking)
                    Button("Disconnect Apple Music", role: .destructive) { disconnecting = true }
                } else {
                    Button("Connect Apple Music") { model.connect() }
                        .disabled(model.checking || store.signingOut)
                        .accessibilityIdentifier("appleMusicConnect")
                    if model.permissionDenied {
                        #if os(iOS)
                        Button("Open system settings") {
                            if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                        }
                        #endif
                    }
                }
                if model.checking { ProgressView("Checking Apple Music access") }
                Text("Apple manages your sign-in and streaming. Your music library is displayed only for this Bluefin account on this device.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
            if let requestedURL, AppleMusicCatalogReference(url: requestedURL) != nil {
                Section("Selected Apple Music title") {
                    Button("Play in Bluefin") {
                        guard canOpen() else { return }
                        model.playCatalogURL(requestedURL, canOpen: canOpen)
                    }.disabled(!model.connected || !model.canPlay || model.changingPlayback || store.startingPlayback || !canOpen())
                    if !model.connected { Text("Connect Apple Music above, then play this title.").foregroundStyle(.secondary) }
                    Link("Open in Apple Music", destination: requestedURL)
                }
            }
            if let problem = model.problem {
                Section {
                    Text(problem).foregroundStyle(.secondary)
                    if model.connected { Button("Retry") { model.reload() }.disabled(model.loading) }
                }
            }
            if model.connected {
                Section {
                    Picker("Source", selection: $model.source) {
                        ForEach(AppleMusicConnection.Source.allCases) { Text($0.rawValue).tag($0) }
                    }
                    TextField(model.source == .catalog ? "Search Apple Music" : "Search your Apple Music library", text: $model.query)
                        .submitLabel(.search)
                        .onSubmit { model.reload() }
                        .accessibilityIdentifier("appleMusicSearch")
                    Button("Search") { model.reload() }.disabled(model.loading)
                }
                Section(model.source == .catalog ? "Songs on Apple Music" : "Your songs") {
                    ForEach(model.songs, id: \.id) { song in
                        HStack(spacing: 12) {
                            Button { model.play(song) } label: {
                                HStack(spacing: 12) {
                                    AppleMusicArtwork(artwork: song.artwork, size: 54)
                                    VStack(alignment: .leading, spacing: 3) {
                                        Text(song.title).font(.headline).lineLimit(2)
                                        Text(song.artistName).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
                                        if let album = song.albumTitle { Text(album).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
                                        if song.playParameters == nil { Text("Unavailable for playback").font(.caption) }
                                    }
                                    Spacer()
                                    Image(systemName: "play.fill")
                                }.contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .disabled(!model.canPlay || song.playParameters == nil || model.changingPlayback || store.startingPlayback)
                            if model.hasPlayback {
                                Button { model.add(song) } label: { Image(systemName: "text.badge.plus").frame(minWidth: 44, minHeight: 44) }
                                    .accessibilityLabel("Add \(song.title) to the Apple Music queue")
                                    .disabled(!model.canPlay || song.playParameters == nil || model.changingPlayback)
                            }
                        }.onAppear { model.loadMore(after: song) }
                    }
                    if model.loading { ProgressView("Loading songs") }
                    else if model.songs.isEmpty {
                        Text(model.source == .catalog && model.query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                             ? "Search for a song or artist to start listening."
                             : "No songs found. Try another search or check your Apple Music library.")
                            .foregroundStyle(.secondary)
                    } else if model.hasMore, let last = model.songs.last {
                        Button("Load more songs") { model.loadMore(after: last) }
                    }
                }
            }
            Section("Playback and privacy") {
                Text("Apple Music plays through Apple's player. Downloads, karaoke processing, shared stream forwarding and Bluefin audio effects are not applied to Apple Music.")
                Text("Disconnect stops playback and clears Apple Music results from Bluefin. To revoke Bluefin's system permission, use Media & Apple Music in this device's settings.")
                Link("Apple Music", destination: URL(string: "https://music.apple.com/")!)
            }.font(.footnote).foregroundStyle(.secondary)
        }
        .navigationTitle("Apple Music")
        .bluefinBackNavigation()
        .task(id: store.accountContext) { model.bind(to: store) }
        .onChange(of: model.source) { _ in model.reload() }
        .task(id: model.query) {
            do {
                try await Task.sleep(nanoseconds: 350_000_000)
                try Task.checkCancellation()
                model.reload()
            } catch {}
        }
        .onChange(of: scenePhase) { if $0 == .active { model.refreshIfConnected() } }
        .confirmationDialog("Disconnect Apple Music?", isPresented: $disconnecting, titleVisibility: .visible) {
            Button("Disconnect", role: .destructive) { model.disconnect() }
            Button("Cancel", role: .cancel) {}
        } message: { Text("Playback stops and Apple Music results are cleared. Your Apple account and subscription are unchanged.") }
    }
}

private struct AppleMusicArtwork: View {
    let artwork: MusicKit.Artwork?
    let size: CGFloat
    var body: some View {
        Group {
            if let artwork { ArtworkImage(artwork, width: size, height: size) }
            else { RoundedRectangle(cornerRadius: 9).fill(.quaternary).overlay { Image(systemName: "music.note").font(.title) } }
        }.frame(width: size, height: size).clipShape(RoundedRectangle(cornerRadius: 9))
    }
}

struct AppleMusicAccessory: View {
    @ObservedObject var model: AppleMusicConnection
    var body: some View {
        Group {
            if model.hasPlayback {
                AppleMusicMiniPlayer(model: model, queue: model.player.queue, state: model.player.state)
                    .id(model.playbackRevision)
            }
        }.sheet(isPresented: $model.expanded) { AppleMusicNowPlaying(model: model) }
    }
}

private struct AppleMusicMiniPlayer: View {
    @ObservedObject var model: AppleMusicConnection
    @ObservedObject var queue: ApplicationMusicPlayer.Queue
    @ObservedObject var state: MusicKit.MusicPlayer.State
    var body: some View {
        HStack(spacing: 16) {
            Button { model.expanded = true } label: {
                HStack(spacing: 12) {
                    AppleMusicArtwork(artwork: queue.currentEntry?.artwork, size: 44)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(queue.currentEntry?.title ?? "Apple Music").font(.headline).lineLimit(1)
                        Text("Apple Music" + (queue.currentEntry?.subtitle.map { " · " + $0 } ?? ""))
                            .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer()
                }.contentShape(Rectangle())
            }.buttonStyle(.plain).accessibilityLabel("Open Apple Music Now Playing")
            Button { model.togglePlayback() } label: {
                Image(systemName: state.playbackStatus == .playing ? "pause.fill" : "play.fill")
                    .frame(minWidth: 44, minHeight: 44)
            }.accessibilityLabel(state.playbackStatus == .playing ? "Pause" : "Play")
                .disabled(model.changingPlayback)
            Button { model.skip(forward: true) } label: { Image(systemName: "forward.fill").frame(minWidth: 44, minHeight: 44) }
                .accessibilityLabel("Next Apple Music song").disabled(model.changingPlayback)
            Button { model.stopPlayback() } label: { Image(systemName: "stop.fill").frame(minWidth: 44, minHeight: 44) }
                .accessibilityLabel("Stop Apple Music")
        }.padding(.horizontal, 20).padding(.vertical, 10).background(.regularMaterial)
    }
}

struct AppleMusicNowPlaying: View {
    @ObservedObject var model: AppleMusicConnection
    var body: some View {
        AppleMusicPlayerContent(model: model, queue: model.player.queue, state: model.player.state)
            .id(model.playbackRevision)
    }
}

private struct AppleMusicPlayerContent: View {
    @ObservedObject var model: AppleMusicConnection
    @ObservedObject var queue: ApplicationMusicPlayer.Queue
    @ObservedObject var state: MusicKit.MusicPlayer.State
    @Environment(\.dismiss) private var dismiss

    private var currentSong: MusicKit.Song? {
        if case let .song(song)? = queue.currentEntry?.item { return song }
        return nil
    }
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                HStack {
                    Button("Close") { dismiss() }
                    Spacer()
                    Text("Apple Music").font(.headline)
                    Spacer()
                    Button("Stop") { model.stopPlayback(); dismiss() }
                }
                HStack { Spacer(); AppleMusicArtwork(artwork: queue.currentEntry?.artwork, size: 280); Spacer() }
                Text(queue.currentEntry?.title ?? "Apple Music").font(.title.bold())
                if let subtitle = queue.currentEntry?.subtitle { Text(subtitle).font(.title3).foregroundStyle(.secondary) }
                TimelineView(.periodic(from: .now, by: 1)) { _ in
                    let duration = max(1, currentSong?.duration ?? 1)
                    let position = min(duration, max(0, model.player.playbackTime))
                    VStack {
                        #if os(tvOS)
                        ProgressView(value: position, total: duration)
                        HStack {
                            Button("Back 15 seconds") { model.seek(to: max(0, position - 15)) }
                            Button("Forward 15 seconds") { model.seek(to: min(duration, position + 15)) }
                        }
                        #else
                        Slider(value: Binding(get: { position }, set: { model.seek(to: $0) }), in: 0...duration)
                            .accessibilityLabel("Apple Music playback position")
                        #endif
                        HStack { Text(musicTime(position)); Spacer(); Text(musicTime(duration)) }
                            .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                    }
                }
                HStack(spacing: 32) {
                    Spacer()
                    Button { model.skip(forward: false) } label: { Image(systemName: "backward.fill").font(.title).frame(minWidth: 48, minHeight: 48) }
                        .accessibilityLabel("Previous song")
                    Button { model.togglePlayback() } label: {
                        Image(systemName: state.playbackStatus == .playing ? "pause.fill" : "play.fill")
                            .font(.largeTitle).frame(minWidth: 60, minHeight: 60)
                    }.accessibilityLabel(state.playbackStatus == .playing ? "Pause" : "Play")
                    Button { model.skip(forward: true) } label: { Image(systemName: "forward.fill").font(.title).frame(minWidth: 48, minHeight: 48) }
                        .accessibilityLabel("Next song")
                    Spacer()
                }.disabled(model.changingPlayback)
                if let problem = model.problem { Text(problem).foregroundStyle(.secondary) }
                #if os(iOS)
                HStack { MusicRoutePicker().frame(width: 44, height: 44); MusicVolumeControl().frame(height: 40) }
                #endif
                if let song = currentSong, let url = song.url { Link("Open this song in Apple Music", destination: url) }
                if !queue.entries.isEmpty {
                    Text("Apple Music queue").font(.headline)
                    ForEach(Array(queue.entries.prefix(100))) { entry in
                        HStack {
                            if entry.id == queue.currentEntry?.id { Image(systemName: "speaker.wave.2.fill") }
                            VStack(alignment: .leading) {
                                Text(entry.title)
                                if let subtitle = entry.subtitle { Text(subtitle).font(.caption).foregroundStyle(.secondary) }
                            }
                        }
                    }
                }
            }.padding(24).frame(maxWidth: 760).frame(maxWidth: .infinity)
        }.background(BluefinBackground())
    }
}
