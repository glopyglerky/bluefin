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

async function call(route, method, body, image = false) {
    const identity = 'MediaBrowser Client="Bluefin Account Settings", Device="Browser", DeviceId="' + device + '", Version="1"';
    const authorization = token ? identity + ', Token="' + token + '"' : identity;
    const response = await fetch(endpoint(route), {
        method, headers: {"Content-Type": image ? "application/octet-stream" : "application/json", Authorization: authorization},
        body: body === undefined ? undefined : image ? body : JSON.stringify(body),
        credentials: "omit", cache: "no-store", redirect: "error",
    });
    if (!response.ok) throw new Error(response.status === 403 || response.status === 401
        ? "Sign in with a server administrator account." : "The server could not save or load the settings.");
    if (response.status !== 204) return response.json();
}

async function logout() {
    accountRevision++;
    clearDeviceRequest();
    clearConnection();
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
let connectionImageURL;
let connectionRevision = 0;
function clearConnection() {
    connectionRevision++;
    clearTimeout(connectionPoll);
    if (connectionImageURL) URL.revokeObjectURL(connectionImageURL);
    connectionImageURL = undefined;
    document.querySelector("#connection").hidden = true;
    document.querySelector("#connection-code").value = "";
    document.querySelector("#connection-image").removeAttribute("src");
    document.querySelector("#save-image").removeAttribute("href");
}
async function createCode(intent, deviceRequest, requestExpires) {
    clearConnection();
    const revision = connectionRevision, account = accountRevision;
    const requestRevision = deviceRequestRevision;
    let ready = false;
    const current = () => !!token && revision === connectionRevision && account === accountRevision &&
        (ready || !deviceRequest || requestRevision === deviceRequestRevision);
    status.textContent = "";
    try {
        const body = {intent, lifetimeSeconds: deviceRequest ? 300 : 600};
        if (deviceRequest) body.deviceRequest = deviceRequest;
        const value = await call("/Bluefin/Accounts/Mesh/Invite", "POST", body);
        if (!current()) return false;
        if (value.singleUse !== true || value.intent !== intent || !/^MC1-[A-Z0-9-]+$/i.test(value.code || "") || value.code.length > 2048 ||
            !Number.isSafeInteger(value.expiresAtUnixMs) || value.expiresAtUnixMs <= Date.now() ||
            (deviceRequest && (!Number.isSafeInteger(requestExpires) || value.expiresAtUnixMs > requestExpires)) ||
            !/^[a-f0-9]{64}$/.test(value.handle || "") || typeof value.pngBase64 !== "string" || value.pngBase64.length > 12 * 1024 * 1024)
            throw new Error("The server returned an invalid connection code.");
        ready = true;
        const bytes = Uint8Array.from(atob(value.pngBase64), char => char.charCodeAt(0));
        connectionImageURL = URL.createObjectURL(new Blob([bytes], {type: "image/png"}));
        document.querySelector("#connection-image").src = connectionImageURL;
        document.querySelector("#save-image").href = connectionImageURL;
        document.querySelector("#connection-code").value = value.code;
        document.querySelector("#connection").hidden = false;
        const label = document.querySelector("#connection-status");
        label.textContent = (deviceRequest ? "Scan or import this QR code on the device you approved. " : "Ready to connect. ") + "Expires " + new Date(value.expiresAtUnixMs).toLocaleTimeString() + ".";
        const check = async () => {
            if (!current() || !connectionImageURL) return;
            try {
                const result = await call("/Bluefin/Accounts/Mesh/Invites/" + value.handle, "GET");
                if (!current()) return;
                if (result.state !== "issued" || Date.now() >= value.expiresAtUnixMs) {
                    clearConnection();
                    status.textContent = result.state === "used" ? "This connection code has been used." : "This connection code has expired.";
                    void refreshRequests();
                    return;
                }
                connectionPoll = setTimeout(check, 2000);
            } catch {
                if (!current()) return;
                clearConnection();
                status.textContent = "Connection status is unavailable. Create a fresh code when the server is reachable.";
            }
        };
        connectionPoll = setTimeout(check, 2000);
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
            if (typeof code !== "string" || !code.trim() || code.length > 512)
                throw new Error("Paste the Bluefin request shown on the receiving device.");
            value = await call("/Bluefin/Accounts/Mesh/DeviceRequest/Preview", "POST", {code});
        }
        if (!current()) return;
        if (value.intent !== "device_request" || value.service !== "bluefin/device-approval-request/1" || value.singleUse !== false ||
            typeof value.code !== "string" || value.code.length > 512 || !/^BR1-[A-Z0-9-]+$/.test(value.code) ||
            typeof value.deviceLabel !== "string" || !value.deviceLabel || value.deviceLabel.length > 128 ||
            !Number.isSafeInteger(value.expiresAtUnixMs) || value.expiresAtUnixMs <= Date.now() || value.expiresAtUnixMs > Date.now() + 330000)
            throw new Error("The Bluefin request is invalid or expired. Ask the device for a new one.");
        deviceRequest = {code:value.code, expiresAtUnixMs:value.expiresAtUnixMs, account, revision};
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
document.querySelector("#cancel-device-request").addEventListener("click", clearDeviceRequest);
document.querySelector("#approve-device").addEventListener("click", async () => {
    const request = deviceRequest;
    if (!request || !token || request.account !== accountRevision || request.revision !== deviceRequestRevision) return;
    if (request.expiresAtUnixMs <= Date.now()) {
        clearDeviceRequest(); status.textContent = "This device request expired. Ask the device for a new one."; return;
    }
    const button = document.querySelector("#approve-device");
    if (button.disabled) return;
    button.disabled = true;
    const created = await createCode("device_approval", request.code, request.expiresAtUnixMs);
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
document.querySelector("#login-code").addEventListener("click", () => createCode("login"));
document.querySelector("#signup-code").addEventListener("click", () => createCode("signup"));
document.querySelector("#refresh-requests").addEventListener("click", refreshRequests);
document.querySelector("#copy-code").addEventListener("click", async () => {
    try { await navigator.clipboard.writeText(document.querySelector("#connection-code").value); status.textContent = "Connection code copied."; }
    catch { status.textContent = "Select and copy the connection code."; }
});
