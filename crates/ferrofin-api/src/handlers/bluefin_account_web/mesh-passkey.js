"use strict";
const status = document.querySelector("#status");
const proceed = document.querySelector("#continue");
const back = document.querySelector("#return");
const account = document.querySelector("#account");
const username = account.elements.namedItem("username");
const password = account.elements.namedItem("password");
const verifyAccount = document.querySelector("#verify-account");
const fragment = location.hash.slice(1).split(".");
const [challenge, secret] = fragment;
history.replaceState(null, "", location.pathname + location.search);
const webReturn = parseWebReturn(fragment);
let returnSource;
let verified = false;
let notified = false;
let prepared;
let working = false;

function parseWebReturn(parts) {
    if (parts.length === 2) return undefined;
    if (parts.length !== 5 || parts[2] !== "web" || !/^[a-f0-9]{64}$/.test(parts[4])
        || !/^[A-Za-z0-9_-]{1,1024}$/.test(parts[3])
        || new URLSearchParams(location.search).get("client") !== "web") return null;
    try {
        const bytes = decode(parts[3]);
        if (encode(bytes) !== parts[3]) return null;
        const origin = new TextDecoder("utf-8", {fatal:true}).decode(bytes);
        const url = new URL(origin);
        if (url.protocol !== "https:" || url.origin !== origin || url.username || url.password) return null;
        return {origin,nonce:parts[4]};
    } catch (_) { return null; }
}
function notifyParent() {
    if (!verified || notified || !webReturn || !returnSource) return;
    // Completion is only a prompt to reconcile the original signed Finish.
    // Neither the invitation, browser capability nor credential is returned.
    notified = true;
    returnSource.postMessage({
        type:"bluefin-connect-verified/v1",challenge,nonce:webReturn.nonce,
    }, webReturn.origin);
    window.removeEventListener("message", receiveReturn);
}
function receiveReturn(event) {
    if (!webReturn || event.origin !== webReturn.origin || !event.source
        || event.source === window || typeof event.source.postMessage !== "function") return;
    const data = event.data;
    if (!data || typeof data !== "object" || Object.keys(data).length !== 3
        || !["type","challenge","nonce"].every(key => Object.hasOwn(data,key))
        || data.type !== "bluefin-connect-return/v1" || data.challenge !== challenge
        || data.nonce !== webReturn.nonce || returnSource && event.source !== returnSource) return;
    returnSource = event.source;
    notifyParent();
}
function completeVerification() {
    verified = true;
    prepared = undefined;
    proceed.hidden = true;
    account.hidden = true;
    if (webReturn) {
        back.hidden = true;
        status.textContent = "Passkey verified. Finishing your connection in Bluefin.";
        notifyParent();
    } else if (new URLSearchParams(location.search).get("client") === "web") {
        back.hidden = true;
        status.textContent = "Passkey verified. Return to the Bluefin tab to finish connecting.";
    } else {
        // No assertion, invitation or bearer is placed in the callback.
        back.href = "bluefin://mesh-passkey/" + challenge;
        back.hidden = false;
        status.textContent = "Passkey verified. Returning to Bluefin to finish connecting.";
        location.href = back.href;
    }
}
function decode(value) {
    return Uint8Array.from(atob(value.replace(/-/g,"+").replace(/_/g,"/")), c=>c.charCodeAt(0));
}
function encode(value) {
    return btoa(String.fromCharCode(...new Uint8Array(value))).replace(/\+/g,"-").replace(/\//g,"_").replace(/=+$/,"");
}
function prepare(options, enroll) {
    const parser = enroll ? PublicKeyCredential.parseCreationOptionsFromJSON : PublicKeyCredential.parseRequestOptionsFromJSON;
    if (parser) return parser.call(PublicKeyCredential, options);
    options.challenge = decode(options.challenge);
    if (enroll) options.user.id = decode(options.user.id);
    for (const credential of enroll ? options.excludeCredentials ?? [] : options.allowCredentials ?? []) credential.id = decode(credential.id);
    return options;
}
function serialize(credential, enroll) {
    if (credential.toJSON) return credential.toJSON();
    const response = credential.response;
    const clientDataJSON = encode(response.clientDataJSON);
    const payload = enroll
        ? {clientDataJSON,attestationObject:encode(response.attestationObject),transports:response.getTransports?.()}
        : {clientDataJSON,authenticatorData:encode(response.authenticatorData),signature:encode(response.signature),
            userHandle:response.userHandle ? encode(response.userHandle) : null};
    return {id:credential.id,rawId:encode(credential.rawId),type:credential.type,
        authenticatorAttachment:credential.authenticatorAttachment,response:payload,
        clientExtensionResults:credential.getClientExtensionResults()};
}
async function post(name, extra = {}) {
    const response = await fetch("./Passkey/" + name, {
        method:"POST",headers:{"Content-Type":"application/json"},
        body:JSON.stringify({challenge,secret,...extra}),credentials:"omit",cache:"no-store",redirect:"error",
    });
    if (!response.ok) {
        if (name === "Options" && Object.hasOwn(extra, "password")) {
            throw new Error("We couldn't verify this account. Check your password or ask the server owner.");
        }
        throw new Error("This connection request is unavailable. Return to Bluefin and resume or start again.");
    }
    return response.status === 204 ? undefined : response.json();
}
function prepareStep(value) {
    if (value.kind === "verified") {
        completeVerification();
        return false;
    }
    if (value.kind === "account_verification") {
        if (typeof value.username !== "string" || !value.username || value.username.length > 256) {
            throw new Error("The server could not identify this account.");
        }
        prepared = undefined;
        proceed.hidden = true;
        account.hidden = false;
        username.value = value.username;
        status.textContent = "Sign in once to create your passkey and finish connecting.";
        password.focus();
        return false;
    }
    if (!["assertion", "registration"].includes(value.kind) || !value.publicKey) {
        throw new Error("The server returned an invalid passkey request.");
    }
    const enroll = value.kind === "registration";
    prepared = {enroll, options:{publicKey:prepare(value.publicKey,enroll)}};
    account.hidden = true;
    proceed.textContent = enroll ? "Create passkey" : "Continue with passkey";
    proceed.hidden = false;
    status.textContent = enroll ? "Create your passkey to finish connecting." : "Confirm your passkey to finish connecting.";
    return true;
}
async function requestPasskey() {
    if (!prepared || working) return;
    working = true;
    proceed.disabled = true;
    try {
        const credential = prepared.enroll
            ? await navigator.credentials.create(prepared.options)
            : await navigator.credentials.get(prepared.options);
        if (!credential) throw new Error("No passkey was selected.");
        await post("Verify", {credential:serialize(credential,prepared.enroll)});
        completeVerification();
    } catch (error) {
        status.textContent = error.name === "NotAllowedError"
            ? "The passkey prompt was closed or needs your confirmation. Continue when you're ready."
            : error.message;
        proceed.focus();
    } finally {
        working = false;
        proceed.disabled = false;
    }
}
proceed.addEventListener("click", () => void requestPasskey());
account.addEventListener("submit", async event => {
    event.preventDefault();
    if (working || !account.reportValidity()) return;
    const request = {password:password.value};
    // Do not retain the password in the form while the network request runs.
    password.value = "";
    working = true;
    verifyAccount.disabled = true;
    let ready = false;
    try {
        ready = prepareStep(await post("Options", request));
    } catch (error) {
        status.textContent = error.message;
        password.focus();
    } finally {
        delete request.password;
        working = false;
        verifyAccount.disabled = false;
    }
    if (ready) await requestPasskey();
});
async function initialize() {
    if (location.protocol !== "https:" || !/^[a-f0-9]{64}$/.test(challenge ?? "")
        || !/^[a-f0-9]{64}$/.test(secret ?? "") || webReturn === null || !window.PublicKeyCredential) {
        status.textContent = "Open the passkey request from Bluefin in a supported browser.";
        return;
    }
    if (webReturn) window.addEventListener("message", receiveReturn);
    try {
        if (prepareStep(await post("Options"))) {
            // One automatic attempt per connection. A canceled or gesture-gated
            // prompt remains an explicit same-page retry, never a prompt loop.
            await requestPasskey();
        }
    } catch (error) { status.textContent = error.message; }
}
void initialize();
