"use strict";

const login = document.querySelector("#login");
const settings = document.querySelector("#settings");
const status = document.querySelector("#status");
const device = globalThis.crypto?.randomUUID?.();
let token = "";
let accountRevision = 0;

function endpoint(path) {
    const root = location.pathname.slice(0, -"/Bluefin/Accounts/Admin".length);
    return root + path;
}

async function call(route, method, body, image = false, binary = false) {
    const identity = 'MediaBrowser Client="Bluefin Account Settings", Device="Browser", DeviceId="' + device + '", Version="1"';
    const authorization = token ? identity + ', Token="' + token + '"' : identity;
    let response;
    try { response = await fetch(endpoint(route), {
        method, headers: {"Content-Type": image ? "application/octet-stream" : "application/json", Authorization: authorization},
        body: body === undefined ? undefined : image ? body : JSON.stringify(body),
        credentials: "omit", cache: "no-store", redirect: "error",
    }); } catch {
        const error = new Error("The server is temporarily unreachable.");
        error.transportFailure = true;
        throw error;
    }
    if (!response.ok) {
        const error = new Error(response.status === 403 || response.status === 401
            ? "Sign in with a server administrator account." : "The server could not save or load the settings.");
        error.httpStatus = response.status;
        throw error;
    }
    if (response.status !== 204) return binary ? response.blob() : response.json();
}

async function logout() {
    accountRevision++;
    clearDeviceRequest();
    clearConnection();
    clearPeers();
    if (token) {
        try { await call("/Sessions/Logout", "POST"); }
        finally { token = ""; }
    }
}

login.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (location.protocol !== "https:" || !device) {
        status.textContent = "Open this page over HTTPS.";
        return;
    }
    const button = login.querySelector("button");
    button.disabled = true;
    status.textContent = "";
    try {
        const username = login.elements.namedItem("username").value.trim();
        const password = login.elements.namedItem("password");
        const credentials = {Username: username, Pw: password.value};
        login.reset();
        const result = await call("/Users/AuthenticateByName", "POST", credentials);
        token = result.AccessToken;
        accountRevision++;
        const value = await call("/Bluefin/Accounts/Settings", "GET");
        settings.elements.namedItem("allowSignups").checked = value.allowSignups;
        settings.elements.namedItem("meshSignupApproval").value = value.meshSignupApproval ?? "manual";
        document.querySelector("#mesh").hidden = false;
        void refreshPeers();
        void refreshRequests();
        login.hidden = true;
        settings.hidden = false;
    } catch (error) {
        try { await logout(); } catch {}
        status.textContent = error.message;
    } finally {
        button.disabled = false;
    }
});

settings.addEventListener("submit", async (event) => {
    event.preventDefault();
    const save = settings.querySelector("button");
    save.disabled = true;
    try {
        await call("/Bluefin/Accounts/Settings", "PUT", {
            allowSignups: settings.elements.namedItem("allowSignups").checked,
            meshSignupApproval: settings.elements.namedItem("meshSignupApproval").value,
        });
        status.textContent = "Saved.";
    } catch (error) { status.textContent = error.message; }
    finally { save.disabled = false; }
});

document.querySelector("#logout").addEventListener("click", async () => {
    try { await logout(); status.textContent = ""; }
    catch (error) { status.textContent = error.message; }
    settings.hidden = true;
    login.hidden = false;
    document.querySelector("#mesh").hidden = true;
    clearConnection();
});

let connectionPoll;
let connectionDeliveryPoll;
let connectionImageURL;
let connectionRevision = 0;
function clearConnection() {
    connectionRevision++;
    clearTimeout(connectionPoll);
    clearTimeout(connectionDeliveryPoll);
    if (connectionImageURL) URL.revokeObjectURL(connectionImageURL);
    connectionImageURL = undefined;
    document.querySelector("#connection").hidden = true;
    document.querySelector("#connection-code").value = "";
    document.querySelector("#connection-image").removeAttribute("src");
    document.querySelector("#save-image").removeAttribute("href");
}
function newDeliveryId() {
    return Array.from(crypto.getRandomValues(new Uint8Array(32)),
        byte => byte.toString(16).padStart(2, "0")).join("");
}
function deliverApproval(value, request, deliveryId, current) {
    const body = Object.freeze({deviceRequest: request.code, code: value.code, deliveryId});
    const deadline = Math.min(value.expiresAtUnixMs, request.expiresAtUnixMs);
    const label = document.querySelector("#connection-status");
    let attempt = 0;
    const send = async () => {
        if (!current()) return;
        if (Date.now() >= deadline) {
            clearConnection();
            status.textContent = "This approval expired. Open Bluefin Connect on the device again.";
            return;
        }
        try {
            const reply = await call("/Bluefin/Accounts/Mesh/DeviceRequest/Deliver", "POST", body);
            if (!current()) return;
            if (reply.requestHash !== request.requestHash || reply.deliveryId !== deliveryId ||
                reply.approvalHash !== value.approvalHash ||
                !["pending", "persisted", "acknowledged"].includes(reply.state)) {
                clearConnection();
                status.textContent = "The device approval could not be confirmed. Check the receiving device before trying again.";
                return;
            }
            if (reply.state === "persisted" || reply.state === "acknowledged") {
                label.textContent = "Approval delivered. Bluefin is finishing the connection.";
                return;
            }
            label.textContent = "Waiting for the device. Keep Bluefin open there.";
        } catch (error) {
            if (!current()) return;
            if (!error.transportFailure && error.httpStatus !== 503) {
                clearConnection();
                status.textContent = error.httpStatus === 410
                    ? "This approval expired or was revoked. Open Bluefin Connect on the device again."
                    : "The device approval could not be delivered. Review a fresh request from the device.";
                return;
            }
            label.textContent = "Waiting for a connection. Bluefin will retry automatically.";
        }
        if (current()) {
            const delay = [500, 1000, 2000, 5000][Math.min(attempt++, 3)];
            connectionDeliveryPoll = setTimeout(send, Math.max(1, Math.min(delay, deadline - Date.now())));
        }
    };
    void send();
}
async function createCode(intent, request) {
    clearConnection();
    const revision = connectionRevision, account = accountRevision;
    const requestRevision = deviceRequestRevision;
    let ready = false;
    const current = () => !!token && revision === connectionRevision && account === accountRevision &&
        (ready || !request || requestRevision === deviceRequestRevision);
    status.textContent = "";
    try {
        const deliveryId = request?.automaticReturn ? newDeliveryId() : undefined;
        const lifetimeSeconds = Number(document.querySelector("#connection-window").value);
        const requestedSeconds = request
            ? Math.max(30, Math.min(7200, Math.ceil((request.expiresAtUnixMs - Date.now()) / 1000)))
            : lifetimeSeconds;
        const body = {intent, lifetimeSeconds: requestedSeconds};
        if (request) body.deviceRequest = request.code;
        const value = await call("/Bluefin/Accounts/Mesh/Invite", "POST", body);
        if (!current()) return false;
        if (value.singleUse !== true || value.intent !== intent || !/^MC1-[A-Z0-9-]+$/i.test(value.code || "") || value.code.length > 2048 ||
            !Number.isSafeInteger(value.expiresAtUnixMs) || value.expiresAtUnixMs <= Date.now() ||
            value.expiresAtUnixMs > Date.now() + requestedSeconds * 1000 + 30000 ||
            (request && (!Number.isSafeInteger(request.expiresAtUnixMs) || value.expiresAtUnixMs > request.expiresAtUnixMs)) ||
            (request?.automaticReturn && !/^[a-f0-9]{64}$/.test(value.approvalHash || "")) ||
            !/^[a-f0-9]{64}$/.test(value.handle || "") || typeof value.pngBase64 !== "string" || value.pngBase64.length > 12 * 1024 * 1024)
            throw new Error("The server returned an invalid connection code.");
        ready = true;
        const automaticReturn = request?.automaticReturn === true;
        document.querySelector("#connection-details").hidden = automaticReturn;
        if (!automaticReturn) {
            const bytes = Uint8Array.from(atob(value.pngBase64), char => char.charCodeAt(0));
            connectionImageURL = URL.createObjectURL(new Blob([bytes], {type: "image/png"}));
            document.querySelector("#connection-image").src = connectionImageURL;
            document.querySelector("#save-image").href = connectionImageURL;
            document.querySelector("#connection-code").value = value.code;
        }
        document.querySelector("#connection").hidden = false;
        const label = document.querySelector("#connection-status");
        label.textContent = (automaticReturn ? "Sending approval to the device. " :
            request ? "Scan or import this QR code on the device you approved. " :
            "Scan this code in Bluefin. Its device key is created automatically. ") +
            "Expires " + new Date(value.expiresAtUnixMs).toLocaleTimeString() + ".";
        const check = async () => {
            if (!current()) return;
            if (Date.now() >= value.expiresAtUnixMs) {
                clearConnection();
                status.textContent = "This connection code has expired.";
                return;
            }
            try {
                const result = await call("/Bluefin/Accounts/Mesh/Invites/" + value.handle, "GET");
                if (!current()) return;
                if (result.state !== "issued" || Date.now() >= value.expiresAtUnixMs) {
                    clearConnection();
                    status.textContent = result.state === "used" ? "Device connected." : "This connection code has expired.";
                    void refreshRequests();
                    return;
                }
                connectionPoll = setTimeout(check, 2000);
            } catch (error) {
                if (!current()) return;
                if (error.transportFailure || error.httpStatus === 503) {
                    label.textContent = "Connection status is temporarily unavailable. Bluefin will retry automatically.";
                    connectionPoll = setTimeout(check, Math.max(1, Math.min(2000, value.expiresAtUnixMs - Date.now())));
                } else {
                    clearConnection();
                    status.textContent = "Connection status is unavailable. Review a fresh connection when signed in.";
                }
            }
        };
        connectionPoll = setTimeout(check, 2000);
        if (automaticReturn) deliverApproval(value, request, deliveryId, current);
        return true;
    } catch (error) { if (current()) status.textContent = error.message; return false; }
}

let deviceRequest;
let deviceRequestRevision = 0;
let deviceRequestExpiry;
function clearDeviceRequest() {
    deviceRequestRevision++;
    clearTimeout(deviceRequestExpiry);
    deviceRequest = undefined;
    document.querySelector("#device-request-preview").hidden = true;
    document.querySelector("#device-request-name").textContent = "";
    document.querySelector("#device-request-code").value = "";
    document.querySelector("#device-request-image").value = "";
}
async function reviewDeviceRequest(code, file) {
    clearDeviceRequest();
    clearConnection();
    const revision = deviceRequestRevision, account = accountRevision;
    const current = () => !!token && revision === deviceRequestRevision && account === accountRevision;
    status.textContent = "";
    try {
        if (!token) throw new Error("Sign in before approving a device.");
        let value;
        if (file) {
            if (!file.size || file.size > 8 * 1024 * 1024 || !["image/png", "image/jpeg"].includes(file.type))
                throw new Error("Choose a PNG or JPEG request image up to 8 MB.");
            const bytes = await file.arrayBuffer();
            if (!current()) return;
            value = await call("/Bluefin/Accounts/Mesh/DeviceRequest/Image", "POST", bytes, true);
        } else {
            if (typeof code !== "string" || !code.trim() || code.length > 2048)
                throw new Error("Paste the Bluefin request shown on the receiving device.");
            value = await call("/Bluefin/Accounts/Mesh/DeviceRequest/Preview", "POST", {code});
        }
        if (!current()) return;
        const automaticReturn = value.automaticReturn === true;
        const validCode = automaticReturn
            ? value.service === "bluefin/device-approval-request/2" && value.code?.length <= 2048 &&
                /^BR2-[A-Z0-9-]+$/.test(value.code) && /^[a-f0-9]{64}$/.test(value.requestHash || "")
            : value.service === "bluefin/device-approval-request/1" && value.code?.length <= 512 &&
                /^BR1-[A-Z0-9-]+$/.test(value.code) && (value.automaticReturn === undefined || value.automaticReturn === false);
        if (value.intent !== "device_request" || value.singleUse !== false || typeof value.code !== "string" || !validCode ||
            typeof value.deviceLabel !== "string" || !value.deviceLabel || value.deviceLabel.length > 128 ||
            !Number.isSafeInteger(value.expiresAtUnixMs) || value.expiresAtUnixMs <= Date.now() || value.expiresAtUnixMs > Date.now() + 7230000)
            throw new Error("The Bluefin request is invalid or expired. Ask the device for a new one.");
        deviceRequest = {code:value.code, expiresAtUnixMs:value.expiresAtUnixMs, account, revision,
            automaticReturn, requestHash:value.requestHash};
        document.querySelector("#device-request-name").textContent = "Connect " + value.deviceLabel + "?";
        document.querySelector("#device-request-expiry").textContent = "Request expires " + new Date(value.expiresAtUnixMs).toLocaleTimeString() + ".";
        document.querySelector("#device-request-preview").hidden = false;
        document.querySelector("#approve-device").disabled = false;
        deviceRequestExpiry = setTimeout(() => {
            if (current()) { clearDeviceRequest(); status.textContent = "This device request expired. Ask the device for a new one."; }
        }, value.expiresAtUnixMs - Date.now());
    } catch (error) { if (current()) status.textContent = error.message; }
}
document.querySelector("#device-request").addEventListener("submit", event => {
    event.preventDefault();
    return reviewDeviceRequest(document.querySelector("#device-request-code").value);
});
document.querySelector("#device-request-code").addEventListener("input", event => {
    const value = event.target.value;
    clearDeviceRequest();
    clearConnection();
    event.target.value = value;
});
document.querySelector("#device-request-image").addEventListener("change", event => {
    const file = event.target.files?.[0];
    if (file) return reviewDeviceRequest(undefined, file);
});
document.querySelector("#cancel-device-request").addEventListener("click", () => {
    clearDeviceRequest();
    clearConnection();
});
document.querySelector("#approve-device").addEventListener("click", async () => {
    const request = deviceRequest;
    if (!request || !token || request.account !== accountRevision || request.revision !== deviceRequestRevision) return;
    if (request.expiresAtUnixMs <= Date.now()) {
        clearDeviceRequest(); status.textContent = "This device request expired. Ask the device for a new one."; return;
    }
    const button = document.querySelector("#approve-device");
    if (button.disabled) return;
    button.disabled = true;
    const created = await createCode("device_approval", request);
    if (deviceRequest !== request) return;
    if (created) clearDeviceRequest(); else button.disabled = false;
});
async function refreshRequests() {
    const list = document.querySelector("#signup-requests");
    list.replaceChildren();
    try {
        const rows = await call("/Bluefin/Accounts/Mesh/Requests", "GET");
        if (!rows.length) { list.textContent = "No signup requests."; return; }
        for (const row of rows) {
            const entry = document.createElement("p");
            const label = document.createElement("span");
            label.textContent = row.username + " — " + row.device + " — " + row.state + " ";
            entry.append(label);
            if (row.state === "pending") for (const action of ["Approve", "Deny"]) {
                const button = document.createElement("button");
                button.type = "button"; button.textContent = action;
                button.addEventListener("click", async () => {
                    button.disabled = true;
                    try {
                        await call("/Bluefin/Accounts/Mesh/Requests/" + row.id + "/" + action, "POST");
                        await refreshRequests();
                    } catch (error) { status.textContent = error.message; button.disabled = false; }
                });
                entry.append(button);
            }
            list.append(entry);
        }
    } catch (error) { list.textContent = error.message; }
}
document.querySelector("#login-code").addEventListener("click", async () => {
    const button = document.querySelector("#login-code");
    if (button.disabled) return;
    button.disabled = true;
    try { await createCode("device_connect"); }
    finally { button.disabled = false; }
});
document.querySelector("#refresh-requests").addEventListener("click", refreshRequests);
document.querySelector("#copy-code").addEventListener("click", async () => {
    try { await navigator.clipboard.writeText(document.querySelector("#connection-code").value); status.textContent = "Connection code copied."; }
    catch { status.textContent = "Select and copy the connection code."; }
});

const peerRoute = "/Bluefin/Connect/Devices";
const peerStatus = document.querySelector("#peer-status");
const peerCode = document.querySelector("#peer-code");
const peerIssuedCode = document.querySelector("#peer-issued-code");
let peerPoll;
let peerImage;
let peerBusy = false;

function clearPeers() {
    clearTimeout(peerPoll);
    if (peerImage) URL.revokeObjectURL(peerImage);
    peerImage = undefined;
    document.querySelector("#peer-qr").removeAttribute("src");
    document.querySelector("#peer-invitation").hidden = true;
    peerCode.value = "";
    peerIssuedCode.value = "";
    document.querySelector("#linked-peers").replaceChildren();
    peerStatus.textContent = "";
}

async function displayPeers(view, account) {
    if (account !== accountRevision || !token) return;
    const labels = {
        unlinked: "No devices linked.",
        waiting: "Waiting for the other Bluefin to use this code.",
        linking: "Linking securely over Iroh.",
        reconnecting: "Reconnecting. Bluefin will retry automatically.",
        expired: "The device code expired. Clear it to try again.",
        linked: "Device link saved.",
    };
    const time = view.expiresAtUnixMs ? " Code expires at " +
        new Date(view.expiresAtUnixMs).toLocaleTimeString() + "." : "";
    peerStatus.textContent = (view.error || labels[view.state] || "Device status unavailable.") + time;
    document.querySelector("#peer-resume").hidden = view.state !== "reconnecting";
    document.querySelector("#peer-clear").hidden = view.state !== "expired";
    document.querySelector("#peer-cancel").hidden = !view.canCancelPending || view.state === "expired";
    document.querySelector("#peer-issue").disabled = ["waiting", "linking", "reconnecting", "expired"].includes(view.state);
    const peers = document.querySelector("#linked-peers");
    // Updating the same list would take keyboard focus away from Remove.
    const ids = view.peers.map(peer => peer.endpoint_id.join(",")).join(";");
    if (peers.dataset.ids !== ids || (!peers.children.length && ids)) {
        peers.dataset.ids = ids;
        peers.replaceChildren();
        for (const peer of view.peers) {
            const row = document.createElement("li");
            const label = peer.endpoint_id.slice(0, 4).map(byte => byte.toString(16).padStart(2, "0")).join("").toUpperCase();
            row.textContent = "Bluefin · " + label + " ";
            const remove = document.createElement("button");
            remove.type = "button";
            remove.textContent = "Remove";
            remove.setAttribute("aria-label", "Remove Bluefin " + label);
            remove.addEventListener("click", () => void peerCommand({action: "remove", endpoint: peer.endpoint_id}));
            row.append(remove);
            peers.append(row);
        }
    }
    const invitation = document.querySelector("#peer-invitation");
    invitation.hidden = !view.code;
    if (peerIssuedCode.value === (view.code ?? "") && (!view.code || peerImage)) return;
    peerIssuedCode.value = view.code ?? "";
    if (peerImage) URL.revokeObjectURL(peerImage);
    peerImage = undefined;
    const image = document.querySelector("#peer-qr");
    image.removeAttribute("src");
    if (view.code) {
        const light = matchMedia("(prefers-color-scheme: light)").matches;
        try {
            const bytes = await call(peerRoute + "/Code.png?light=" + light, "GET", undefined, false, true);
            if (account !== accountRevision || peerIssuedCode.value !== view.code) return;
            peerImage = URL.createObjectURL(bytes);
            image.src = peerImage;
        } catch {
            // Manual code remains available if image rendering fails.
        }
    }
}

async function refreshPeers() {
    if (!token) return;
    const account = accountRevision;
    try {
        if (!peerBusy) {
            await displayPeers(await call(peerRoute, "GET"), account);
        }
    } catch {
        if (account === accountRevision) peerStatus.textContent = "Device links are unavailable. Bluefin will retry.";
    } finally {
        if (account === accountRevision && token) peerPoll = setTimeout(refreshPeers, 2500);
    }
}

async function peerCommand(command, image) {
    if (peerBusy || !token) return;
    peerBusy = true;
    const account = accountRevision;
    peerStatus.textContent = "Updating device link…";
    try {
        const view = image
            ? await call(peerRoute + "/Scan", "POST", image, true)
            : await call(peerRoute, "POST", command);
        if (account !== accountRevision) return;
        if (image || command.action === "claim") peerCode.value = "";
        await displayPeers(view, account);
    } catch (error) {
        if (account === accountRevision) {
            peerStatus.textContent = error.httpStatus === 409
                ? "Finish the current device link and try again."
                : image || command.action === "claim"
                    ? "Check the code and keep the other Bluefin open."
                    : "Bluefin could not update the device link.";
        }
    } finally {
        peerBusy = false;
    }
}

document.querySelector("#peer-issue").addEventListener("click", () => {
    const lifetimeSeconds = Number(document.querySelector("#peer-window").value);
    void peerCommand({action: "issue", lifetimeSeconds});
});
document.querySelector("#peer-claim").addEventListener("submit", event => {
    event.preventDefault();
    const code = peerCode.value.trim();
    if (code) void peerCommand({action: "claim", code});
});
document.querySelector("#peer-image-input").addEventListener("change", event => {
    const file = event.target.files?.[0];
    event.target.value = "";
    if (file && file.size <= 8 * 1024 * 1024) void peerCommand(null, file);
    else if (file) peerStatus.textContent = "Choose a QR image smaller than 8 MiB.";
});
document.querySelector("#peer-copy").addEventListener("click", async () => {
    try {
        await navigator.clipboard.writeText(peerIssuedCode.value);
    } catch {
        peerIssuedCode.select();
    }
});
document.querySelector("#peer-close").addEventListener("click", () => void peerCommand({action: "close"}));
document.querySelector("#peer-resume").addEventListener("click", () => void peerCommand({action: "resume"}));
document.querySelector("#peer-clear").addEventListener("click", () => void peerCommand({action: "clearExpired"}));
document.querySelector("#peer-cancel").addEventListener("click", () => void peerCommand({action: "cancelPending"}));
