import SwiftUI
import UniformTypeIdentifiers
#if canImport(UIKit)
import UIKit
#endif

struct ConnectedLibraryDeviceView: View {
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.dismiss) private var dismiss
    @StateObject private var model = ConnectedLibraryDevice()
    @FocusState private var editing: Bool
    @State private var claim = ""
    @State private var groupName = ""
    @State private var groupCode = ""
    @State private var groupPeers: Set<String> = []
    @State private var note = ""
    @State private var selectedHash = ""
    @State private var recipient = ""
    @State private var incoming = ""
    @State private var removing: BluefinDevicePeer?
    @State private var importing = false
    @State private var importOwner: UUID?
    @State private var qrPicker = false
    @State private var qrOwner: UUID?
    @State private var exporting = false
    #if !os(tvOS)
    @State private var exportedFile: ReceivedFile?
    #endif

    var body: some View {
        BluefinForm {
            Section {
                Text("These controls manage the connected library’s Bluefin installation through your encrypted account. Administrator access is required.")
                Text("Closing this screen leaves that device’s mesh services and approved groups running.").font(.footnote)
                Button("Refresh connected device") { send("status") }.disabled(model.busy)
                if model.busy { ProgressView("Updating connected device…") }
                if let problem = model.problem { Text(problem).foregroundStyle(.secondary) }
            }
            if let snapshot = model.snapshot {
                pairing(snapshot)
                connections(snapshot)
                groups(snapshot)
                files(snapshot)
                received(snapshot)
            }
        }
        .navigationTitle("Connected library device")
        .task {
            model.attach(store)
            await model.send("status")
            while !Task.isCancelled && model.isCurrent(model.ownerID) {
                do { try await Task.sleep(nanoseconds: 2_000_000_000) } catch { break }
                if !editing && !importing && !qrPicker && !exporting && model.snapshot?.protocols.received == nil {
                    await model.send("status")
                }
            }
        }
        .onChange(of: store.accountContext) { _ in model.retire(); dismiss() }
        .onChange(of: store.session) { _ in model.retire(); dismiss() }
        .onChange(of: store.signingOut) { value in if value { model.retire(); dismiss() } }
        .onDisappear {
            model.retire(); importOwner = nil; qrOwner = nil
            #if !os(tvOS)
            exportedFile = nil
            #endif
        }
        .confirmationDialog("Remove this linked device from the library?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }), titleVisibility: .visible) {
            Button("Remove device", role: .destructive) {
                if let peer = removing { send("remove", fields: ["endpoint": .array(peer.endpointID.map { .integer(Int64($0)) })]) }
                removing = nil
            }
        } message: { Text("Its grants and group membership on the connected library will be revoked. Already received copies cannot be recalled.") }
        #if !os(tvOS)
        .sheet(isPresented: $qrPicker) {
            MeshDocumentPicker { result in
                qrPicker = false
                guard let owner = qrOwner, model.isCurrent(owner) else { return }
                qrOwner = nil
                Task { @MainActor in
                    do {
                        let preview = try await RustBridge.decodeMeshImage(result.get())
                        guard model.isCurrent(owner) else { return }
                        guard preview.service == "bluefin/device-link/2", preview.singleUse, !preview.accountLinked else {
                            throw BluefinError.message("Choose a device link code. Library account invitations use the separate account connection screen.")
                        }
                        claim = preview.code
                    } catch is CancellationError {} catch { if model.isCurrent(owner) { model.message(error.localizedDescription) } }
                }
            }
        }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.data], allowsMultipleSelection: false) { result in
            guard let owner = importOwner, model.isCurrent(owner) else { return }
            importOwner = nil
            Task { @MainActor in
                do {
                    guard let url = try result.get().first, url.isFileURL, model.isCurrent(owner) else { return }
                    let scoped = url.startAccessingSecurityScopedResource()
                    defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                    let file = try FileHandle(forReadingFrom: url); defer { try? file.close() }
                    let data = try file.read(upToCount: 32_769) ?? Data()
                    try Task.checkCancellation()
                    guard model.isCurrent(owner) else { return }
                    await model.importData(data, label: url.lastPathComponent, owner: owner)
                } catch { if model.isCurrent(owner) { model.message(error.localizedDescription) } }
            }
        }
        .fileExporter(isPresented: $exporting, document: exportedFile, contentType: .data, defaultFilename: "Bluefin received file") { result in
            if case .failure(let error) = result { model.message(error.localizedDescription) }
            exportedFile = nil
        }
        #endif
    }

    @ViewBuilder private func pairing(_ snapshot: ConnectedLibraryDeviceSnapshot) -> some View {
        Section("Library device links") {
            Text("Device status: \(snapshot.state)")
            if let error = snapshot.error, !error.isEmpty { Text(error).font(.footnote) }
            if let code = snapshot.code, let expiry = snapshot.expiresAtUnixMs {
                BluefinQrCode(text: "bluefin://connect/" + code,
                    expiresAt: Date(timeIntervalSince1970: Double(expiry) / 1000),
                    compactControls: true, maximumArtworkWidth: 280, connectionCode: code)
                Text("The code remains active on the library device until used, closed or expired.").font(.footnote)
                Button("Close this code") { send("close") }.disabled(model.busy)
            } else if snapshot.issuing {
                Text("The library is finishing its issued device link. Refresh to check its receipt.")
                Button("Close this code") { send("close") }.disabled(model.busy)
            } else {
                Button("Create one-use device code") { send("issue") }.disabled(model.busy || snapshot.pendingPhase != nil)
            }
            if let phase = snapshot.pendingPhase {
                Text("Saved request: \(phase). The same request and identity are retained.").font(.footnote)
                Button("Resume device link") { send("resume") }.disabled(model.busy)
                if snapshot.canCancelPending { Button("Cancel unconfirmed request") { send("cancelPending") }.disabled(model.busy) }
                if phase != "acknowledging", let expiry = snapshot.expiresAtUnixMs, Double(expiry) <= Date().timeIntervalSince1970 * 1000 {
                    Button("Clear expired request") { send("clearExpired") }.disabled(model.busy)
                }
            } else {
                TextField("Another device’s connection code", text: $claim).autocorrectionDisabled().focused($editing)
                Button("Link the library to this device") { send("claim", fields: ["code": .string(claim.trimmingCharacters(in: .whitespacesAndNewlines))]) }
                    .disabled(model.busy || claim.isEmpty || claim.utf8.count > 3072)
                #if !os(tvOS)
                Button("Import QR image") { qrOwner = model.ownerID; qrPicker = true }.disabled(model.busy)
                #endif
            }
            ForEach(snapshot.peers) { peer in
                HStack {
                    Text(peerLabel(peer.id))
                    Spacer()
                    Button("Remove link", role: .destructive) { removing = peer }.disabled(model.busy)
                }
            }
            if snapshot.peers.isEmpty { Text("No devices linked to this library installation.") }
            Text("Pairing identifies a peer. Each notification group and file requires separate permission.").font(.footnote)
        }
    }

    @ViewBuilder private func connections(_ snapshot: ConnectedLibraryDeviceSnapshot) -> some View {
        let p = snapshot.protocols
        Section("Library device network") {
            Text(p.paused ? "Files and notifications are paused." : p.running ? "The library’s mesh services are running." : p.starting ? "Starting the library’s mesh services…" : "Waiting for an available network route. Saved devices and groups are retained.")
            ForEach(p.status?.peers ?? []) { peer in
                Text("\(peerLabel(peer.id)) · \(peer.label)")
                if let error = peer.last_error { Text(error).font(.footnote) }
            }
            Button(p.paused ? "Resume files and notifications" : "Pause files and notifications") { command(p.paused ? "resume" : "pause") }.disabled(model.busy)
            Button("Retry library network") { command(p.running ? "networkChanged" : "refresh") }.disabled(model.busy)
            Text("Pausing closes active file grants and clears temporary data. Saved peers and approved groups remain.").font(.footnote)
            if !p.error.isEmpty { Text(p.error).font(.footnote) }
        }
    }

    @ViewBuilder private func groups(_ snapshot: ConnectedLibraryDeviceSnapshot) -> some View {
        Section("Library notification groups") {
            ForEach(snapshot.protocols.groups) { group in
                Text(group.label).font(.headline)
                Text("\(group.peers.count) approved devices").font(.footnote)
                codeView(group.code)
                Button("Edit group members") { groupName = group.label; groupCode = group.code; groupPeers = Set(group.peers) }.disabled(model.busy)
                Button("Send change notice") { command("notify", fields: ["topic": .string(group.topic), "change": .string("connections")]) }.disabled(model.busy)
                Button("Leave group") { command("groupLeave", fields: ["topic": .string(group.topic)]) }.disabled(model.busy)
            }
            TextField("Group name", text: $groupName).focused($editing)
            TextField("Group code, or leave blank for a new group", text: $groupCode).autocorrectionDisabled().focused($editing)
            ForEach(snapshot.peers) { peer in
                Toggle(peerLabel(peer.id), isOn: Binding(get: { groupPeers.contains(peer.id) }, set: { if $0 { groupPeers.insert(peer.id) } else { groupPeers.remove(peer.id) } }))
                    .disabled(model.busy)
            }
            Button(groupCode.isEmpty ? "Create notification group" : "Join or update group") {
                let selected = groupPeers.intersection(Set(snapshot.peers.map(\.id))).sorted()
                var fields: [String: MeshJSON] = ["label": .string(groupName.trimmingCharacters(in: .whitespacesAndNewlines)), "peers": .array(selected.map(MeshJSON.string))]
                if !groupCode.isEmpty { fields["code"] = .string(groupCode.trimmingCharacters(in: .whitespacesAndNewlines)) }
                command(groupCode.isEmpty ? "groupCreate" : "groupJoin", fields: fields)
            }.disabled(model.busy || groupPeers.isEmpty || groupName.isEmpty || groupName.utf8.count > 160)
            Text("Only selected linked devices enter this scope. Notices do not grant file access.").font(.footnote)
            ForEach(snapshot.protocols.events.suffix(6)) { event in Text(event.label).font(.footnote) }
        }
    }

    @ViewBuilder private func files(_ snapshot: ConnectedLibraryDeviceSnapshot) -> some View {
        Section("Share a library device file") {
            Text("Import up to 32 KiB into temporary storage on the connected library, then grant each recipient separately.").font(.footnote)
            TextField("Note to import", text: $note).focused($editing)
            Button("Import note to library device") {
                if let owner = model.ownerID { let data = Data(note.utf8); Task { await model.importData(data, label: "Shared note", owner: owner) } }
            }.disabled(model.busy || note.isEmpty || note.utf8.count > 32_768)
            #if !os(tvOS)
            Button("Choose a small file to import") { importOwner = model.ownerID; importing = true }.disabled(model.busy)
            #endif
            if !snapshot.protocols.imports.isEmpty {
                Picker("Imported file", selection: $selectedHash) {
                    Text("Choose an imported file").tag("")
                    ForEach(snapshot.protocols.imports) { item in Text("\(item.label) · \(item.bytes) bytes").tag(item.hash) }
                }
                Picker("File recipient", selection: $recipient) {
                    Text("Choose a linked device").tag("")
                    ForEach(snapshot.peers) { peer in Text(peerLabel(peer.id)).tag(peer.id) }
                }
                Button("Share file with recipient") { command("share", fields: ["hash": .string(selectedHash), "peer": .string(recipient)]) }
                    .disabled(model.busy || !snapshot.protocols.imports.contains(where: { $0.hash == selectedHash }) || !snapshot.peers.contains(where: { $0.id == recipient }))
            }
            ForEach(snapshot.protocols.shares) { share in
                Text(share.label).font(.headline)
                Text("\(share.bytes) bytes → \(peerLabel(share.peer))").font(.footnote)
                Text("Expires \(Date(timeIntervalSince1970: Double(share.expires_ms) / 1000).formatted(date: .omitted, time: .shortened))").font(.footnote)
                codeView(share.code)
                Button("Revoke file grant") { command("revoke", fields: ["grant": .string(share.grant)]) }.disabled(model.busy)
            }
            Text("Revocation blocks future reads. It cannot recall copies already received.").font(.footnote)
        }
    }

    @ViewBuilder private func received(_ snapshot: ConnectedLibraryDeviceSnapshot) -> some View {
        Section("Receive on the library device") {
            Text("The linked sender grants access to the library installation. Verified downloads are limited to 4 MiB.").font(.footnote)
            TextField("File grant from a linked sender", text: $incoming).autocorrectionDisabled().focused($editing)
            if snapshot.protocols.receiving {
                Text("Received \(snapshot.protocols.received_bytes) verified bytes.")
                Button("Cancel file receive") { command("cancelReceive") }.disabled(model.busy)
            } else {
                Button("Receive file") { command("receive", fields: ["code": .string(incoming.trimmingCharacters(in: .whitespacesAndNewlines))]) }.disabled(model.busy || incoming.isEmpty || incoming.utf8.count > 8192)
            }
            if let received = snapshot.protocols.received {
                Text("Verified file · \(received.bytes) bytes from \(peerLabel(received.sender))")
                Text(received.hash).font(.system(.caption, design: .monospaced))
                Text("Automatic refresh is paused while this result is held. Refresh explicitly, save it or clear it.").font(.footnote)
                #if !os(tvOS)
                Button("Save verified file on this device") {
                    do { exportedFile = ReceivedFile(data: try received.decoded()); exporting = true }
                    catch { model.message(error.localizedDescription) }
                }
                #else
                if let data = try? received.decoded(), data.count <= 32_768, let text = String(data: data, encoding: .utf8) { Text(text) }
                #endif
                Button("Clear received file") { command("clearReceived") }.disabled(model.busy)
            }
        }
    }

    private func peerLabel(_ id: String) -> String { "Bluefin · " + id.prefix(12).uppercased() }
    @ViewBuilder private func codeView(_ code: String) -> some View {
        Text(code).font(.system(.caption, design: .monospaced))
        #if !os(tvOS)
        #if canImport(UIKit)
        Button("Copy code") { UIPasteboard.general.setItems([["public.utf8-plain-text": code]], options: [.localOnly: true]) }
        #endif
        if #available(iOS 16.0, macOS 13.0, *) { ShareLink("Share code", item: code) }
        #endif
    }
    private func send(_ action: String, fields: [String: MeshJSON] = [:]) {
        guard let owner = model.ownerID else { return }
        Task { await model.send(action, fields: fields, owner: owner) }
    }
    private func command(_ action: String, fields: [String: MeshJSON] = [:]) {
        guard let owner = model.ownerID else { return }
        Task { await model.protocolCommand(action, fields: fields, owner: owner) }
    }
    #if !os(tvOS)
    private struct ReceivedFile: FileDocument {
        static var readableContentTypes: [UTType] { [.data] }
        let data: Data
        init(data: Data) { self.data = data }
        init(configuration: ReadConfiguration) throws {
            guard let data = configuration.file.regularFileContents else { throw CocoaError(.fileReadCorruptFile) }
            self.data = data
        }
        func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper { FileWrapper(regularFileWithContents: data) }
    }
    #endif
}
