//! Bounded account jobs behind Vega's synchronous native port. The C++ worker
//! only submits/polls jobs, so cancellation cannot wait behind network I/O.
use crate::{
    mesh,
    protocol::{self, Result, Session},
    tv_account::{self, Command},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cleanup {
    Account,
    Media,
    Suspend,
}
struct Job {
    epoch: u64,
    finished: Option<Result<Value>>,
    canceled: bool,
    touched: Instant,
    cleanup: Option<Cleanup>,
    handle: Option<String>,
}
struct State {
    epoch: u64,
    next: u64,
    media_generation: u64,
    transition: Option<u64>,
    foreground: bool,
    jobs: BTreeMap<u64, Job>,
    session: Option<Session>,
    media: Option<(String, mesh_connect::account::MediaProxy)>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            epoch: 1,
            next: 0,
            media_generation: 0,
            transition: None,
            foreground: true,
            jobs: BTreeMap::new(),
            session: None,
            media: None,
        }
    }
}
enum Admission {
    Existing(u64),
    New {
        id: u64,
        epoch: u64,
        session: Option<Session>,
        media: Option<(String, mesh_connect::account::MediaProxy)>,
        cleanup: Option<Cleanup>,
    },
}
impl State {
    fn retiring(&self) -> bool {
        self.jobs
            .values()
            .any(|job| job.cleanup == Some(Cleanup::Account) && job.finished.is_none())
    }
    fn fence(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.session = None;
        self.media_generation = 0;
        // Explicit retirement must still commit its durable intent even if the
        // app backgrounds before the asynchronous worker receives its turn.
        for job in self.jobs.values_mut() {
            if job.cleanup.is_none() {
                job.canceled = true;
            }
        }
    }
    fn admit(&mut self, command: &Command) -> Result<Admission> {
        if matches!(command, Command::Suspend) {
            self.foreground = false;
            self.fence();
            // Backgrounding cannot replace an already admitted durable
            // sign-out. That job drains suspension before publishing its result.
            if self.retiring()
                && let Some((id, _)) = self.jobs.iter().find(|(_, job)| {
                    job.cleanup == Some(Cleanup::Account) && job.finished.is_none()
                })
            {
                return Ok(Admission::Existing(*id));
            }
        }
        let cleanup = match command {
            Command::Discard | Command::Logout { .. } => Some(Cleanup::Account),
            Command::StopMedia { .. } => Some(Cleanup::Media),
            Command::Suspend => Some(Cleanup::Suspend),
            _ => None,
        };
        let control = matches!(
            command,
            Command::Begin { .. }
                | Command::Resume
                | Command::Proceed
                | Command::Discard
                | Command::RequestAccess
                | Command::ApprovalStatus
                | Command::Logout { .. }
                | Command::Suspend
        );
        if cleanup == Some(Cleanup::Media) {
            let owns = self
                .session
                .as_ref()
                .is_some_and(|session| Some(session.token.as_str()) == command.handle())
                || self.jobs.values().any(|job| {
                    job.cleanup == cleanup
                        && job.finished.is_none()
                        && job.handle.as_deref() == command.handle()
                });
            if !owns {
                return Err(retired());
            }
            // Fence before coalescing: no later prepared bridge may publish
            // while this exact stop is already draining its existing reader.
            self.media_generation = 0;
        }
        if let Some(kind) = cleanup {
            if let Some((id, job)) = self
                .jobs
                .iter()
                .find(|(_, job)| job.cleanup == Some(kind) && job.finished.is_none())
            {
                if command.handle().is_none() || command.handle() == job.handle.as_deref() {
                    return Ok(Admission::Existing(*id));
                }
                return Err(retired());
            }
        }
        let session = if let Some(handle) = command.handle() {
            Some(
                self.session
                    .as_ref()
                    .filter(|s| s.token == handle)
                    .cloned()
                    .ok_or_else(retired)?,
            )
        } else {
            None
        };
        if cleanup == Some(Cleanup::Account) {
            self.fence();
        }
        if cleanup == Some(Cleanup::Media) {
            self.media_generation = 0;
        }
        self.jobs.retain(|_, job| {
            job.finished.is_none() || job.touched.elapsed() < Duration::from_secs(60)
        });
        // Completed abandoned replies cannot occupy a retirement slot.
        if cleanup.is_some() || self.jobs.len() >= 8 {
            self.jobs.retain(|_, job| job.finished.is_none());
        }
        if matches!(command, Command::Media { .. })
            && self
                .jobs
                .values()
                .any(|job| job.cleanup.is_some() && job.finished.is_none())
        {
            return Err(
                "The previous TV decoder is still closing. Play again when it finishes.".into(),
            );
        }
        if cleanup.is_none()
            && self
                .jobs
                .values()
                .filter(|job| job.cleanup.is_none() && job.finished.is_none())
                .count()
                >= 4
        {
            return Err("Wait for the current account requests to finish.".into());
        }
        if control && self.transition.is_some() && cleanup.is_none() {
            return Err(
                "Another account transition is finishing. Resume when it completes.".into(),
            );
        }
        self.next = self.next.checked_add(1).ok_or("Account job limit.")?;
        let id = self.next;
        let epoch = self.epoch;
        if control {
            self.transition = Some(id);
        }
        if matches!(
            command,
            Command::Begin { .. } | Command::Resume | Command::RequestAccess
        ) {
            self.foreground = true;
        }
        if matches!(command, Command::Media { .. }) {
            self.media_generation = id;
        }
        self.jobs.insert(
            id,
            Job {
                epoch,
                finished: None,
                canceled: false,
                touched: Instant::now(),
                cleanup,
                handle: command.handle().map(str::to_owned),
            },
        );
        let media = if cleanup.is_some() {
            self.media.take()
        } else {
            None
        };
        Ok(Admission::New {
            id,
            epoch,
            session,
            media,
            cleanup,
        })
    }
}
static OWNER: OnceLock<Arc<Mutex<State>>> = OnceLock::new();
fn owner() -> &'static Arc<Mutex<State>> {
    OWNER.get_or_init(Default::default)
}
fn runtime() -> Result<&'static tokio::runtime::Runtime> {
    static RUNTIME: OnceLock<Result<tokio::runtime::Runtime>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .max_blocking_threads(6)
                .enable_all()
                .thread_name("bluefin-vega-account")
                .build()
                .map_err(|_| "The TV account executor is unavailable.".into())
        })
        .as_ref()
        .map_err(Clone::clone)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Poll {
    job: u64,
}
fn retired() -> String {
    "This account operation belongs to a retired TV owner.".into()
}
fn poll(input: &str, cancel: bool) -> Result<Value> {
    let value: Poll = serde_json::from_str(input).map_err(|_| "Invalid account job.")?;
    let mut state = owner()
        .lock()
        .map_err(|_| "The account owner is unavailable.")?;
    let epoch = state.epoch;
    let job = state.jobs.get_mut(&value.job).ok_or_else(retired)?;
    job.touched = Instant::now();
    if cancel && job.cleanup.is_none() {
        job.canceled = true;
    }
    if job.finished.is_none() {
        return Ok(json!({"job":value.job,"done":false}));
    }
    let reusable = job.cleanup.is_some();
    let result = if !reusable && (job.canceled || job.epoch != epoch) {
        Err(retired())
    } else {
        job.finished.as_ref().unwrap().clone()
    };
    if !reusable {
        state.jobs.remove(&value.job);
    }
    Ok(match result {
        Ok(value) => json!({"done":true,"value":value}),
        Err(error) => json!({"done":true,"error":error}),
    })
}
fn retire_media(media: Option<(String, mesh_connect::account::MediaProxy)>) {
    if let Some((_, proxy)) = media {
        // Dropping a proxy drains a decoder. Do not make the native control
        // queue wait for that drain before it can fence another request.
        let _ = std::thread::Builder::new()
            .name("bluefin-vega-media-close".into())
            .spawn(move || {
                let _ = proxy.close();
            });
    }
}
pub(crate) fn dispatch(action: &str, input: &str) -> Result<Value> {
    if action == "accountPoll" {
        return poll(input, false);
    }
    if action == "accountCancel" {
        return poll(input, true);
    }
    if action != "account" {
        return Err("Unknown account operation.".into());
    }
    let command = Command::parse(input)?;
    let runtime = runtime()?;
    let admitted = {
        let mut state = owner()
            .lock()
            .map_err(|_| "The account owner is unavailable.")?;
        let admitted = state.admit(&command)?;
        if matches!(command, Command::Suspend) {
            if matches!(
                admitted,
                Admission::New {
                    cleanup: Some(Cleanup::Suspend),
                    ..
                }
            ) {
                mesh::suspend();
            } else {
                mesh::cancel_passkey();
            }
        }
        admitted
    };
    let Admission::New {
        id,
        epoch,
        session,
        media,
        cleanup,
    } = admitted
    else {
        let Admission::Existing(id) = admitted else {
            unreachable!()
        };
        return Ok(json!({"job":id,"done":false}));
    };
    if cleanup == Some(Cleanup::Account) {
        mesh::cancel_passkey();
    }
    runtime.spawn(async move {
        let drain = async move {
            if let Some((_, proxy)) = media {
                tokio::task::spawn_blocking(move || proxy.close())
                    .await
                    .map_err(|_| "The TV media bridge did not finish closing.".to_owned())
                    .and_then(|v| v)
            } else {
                Ok(())
            }
        };
        // Poll account retirement first, independently of decoder drain. Its
        // core owner fences admission before it waits for the durable journal.
        let mut result = if cleanup == Some(Cleanup::Account) {
            let (retired, drained) =
                tokio::join!(perform(command, session, epoch, id, true), drain);
            match retired {
                Err(error) => Err(error),
                Ok(value) => drained.map(|_| value),
            }
        } else {
            match drain.await {
                Ok(()) => perform(command, session, epoch, id, cleanup.is_some()).await,
                Err(error) => Err(error),
            }
        };
        let suspend = if let Ok(state) = owner().lock() {
            let suspend = cleanup == Some(Cleanup::Account) && !state.foreground;
            if suspend {
                mesh::suspend();
            }
            suspend
        } else {
            false
        };
        if suspend {
            let drained = mesh::wait_for_suspension().await;
            result = result.and_then(|value| drained.map(|_| value));
        }
        if let Ok(mut state) = owner().lock() {
            if state.transition == Some(id) {
                state.transition = None;
            }
            if let Some(job) = state.jobs.get_mut(&id) {
                job.finished = Some(result);
                job.touched = Instant::now();
            }
        }
    });
    Ok(json!({"job":id,"done":false}))
}
fn current(epoch: u64, id: u64) -> Result<()> {
    let state = owner()
        .lock()
        .map_err(|_| "The account owner is unavailable.")?;
    if state.epoch != epoch || !state.jobs.get(&id).is_some_and(|job| !job.canceled) {
        return Err(retired());
    }
    Ok(())
}
async fn publish(progress: mesh::Progress, epoch: u64, id: u64) -> Result<Value> {
    if let mesh::Progress::Connected(session) = progress {
        let retire = {
            let mut state = owner()
                .lock()
                .map_err(|_| "The account owner is unavailable.")?;
            if state.epoch == epoch && state.jobs.get(&id).is_some_and(|job| !job.canceled) {
                mesh::adopt(&session.token);
                let value = tv_account::connected(&session);
                state.session = Some(session);
                return Ok(value);
            }
            state.transition == Some(id)
        };
        if retire {
            mesh::suspend();
            mesh::wait_for_suspension().await?;
        }
        Err(retired())
    } else {
        current(epoch, id)?;
        Ok(tv_account::progress(progress))
    }
}
async fn perform(
    command: Command,
    session: Option<Session>,
    epoch: u64,
    id: u64,
    cleanup: bool,
) -> Result<Value> {
    if !cleanup {
        current(epoch, id)?;
    }
    let result = match command {
        Command::Begin { code } => {
            return publish(mesh::begin(code, String::new(), false).await?, epoch, id).await;
        }
        Command::Resume => return publish(mesh::resume().await?, epoch, id).await,
        Command::Proceed => return publish(mesh::proceed().await?, epoch, id).await,
        Command::Discard => tv_account::progress(mesh::discard().await?),
        Command::RequestAccess => approval(mesh::request_access(true).await?)?,
        Command::ApprovalStatus => approval(mesh::request_status().await?)?,
        Command::Qr { code } => approval(json!({"code":code}))?,
        Command::Request {
            handle,
            method,
            path,
            query,
            body,
        } => {
            let session = session.ok_or_else(retired)?;
            let refs = query
                .iter()
                .map(|(k, v)| (k.as_str(), v.clone()))
                .collect::<Vec<_>>();
            mesh::request(&session.base, &handle, &method, &path, &refs, body).await?
        }
        Command::Artwork {
            handle,
            item,
            backdrop,
        } => tv_account::image(mesh::artwork(&handle, &item, backdrop).await?)?,
        Command::Media { handle, path, kind } => {
            let session = session.ok_or_else(retired)?;
            let target = protocol::api_url(&session.base, &path, &[])?;
            let (proxy, url) = tokio::task::spawn_blocking(move || {
                mesh::tv_media_proxy(
                    &session,
                    &target,
                    matches!(kind, tv_account::MediaKind::Video),
                )
            })
            .await
            .map_err(|_| "The media bridge worker stopped.")??;
            let old = {
                let mut state = owner()
                    .lock()
                    .map_err(|_| "The account owner is unavailable.")?;
                if state.media_generation != id
                    || state.epoch != epoch
                    || !state.jobs.get(&id).is_some_and(|job| !job.canceled)
                {
                    drop(state);
                    retire_media(Some((handle, proxy)));
                    return Err(retired());
                }
                state.media.replace((handle, proxy))
            };
            retire_media(old);
            json!({"url":url})
        }
        Command::StopMedia { .. } => Value::Null,
        Command::Logout { handle } => {
            let session = session.ok_or_else(retired)?;
            mesh::request(&session.base, &handle, "POST", "Sessions/Logout", &[], None).await?;
            Value::Null
        }
        Command::Suspend => {
            mesh::wait_for_suspension().await?;
            Value::Null
        }
    };
    if !cleanup {
        current(epoch, id)?;
    }
    Ok(result)
}
fn approval(mut value: Value) -> Result<Value> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let code = value["code"]
        .as_str()
        .ok_or("The approval request has no code.")?;
    let image = mesh_connect::qr_png_for_text(code, &mesh_connect::QrTheme::bluefin_light())
        .map_err(|_| "The approval image could not be rendered.")?;
    value["image"] = json!(format!("data:image/png;base64,{}", STANDARD.encode(image)));
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_native_account_port_never_accepts_a_remote_url_or_bearer() {
        for payload in [
            r#"{"op":"request","handle":"bearer","method":"GET","path":"https://host/Items","query":[],"body":null}"#,
            r#"{"op":"resume","server":"https://host"}"#,
            r#"{"op":"resume","deviceSeed":"seed"}"#,
        ] {
            assert!(dispatch("account", payload).is_err());
        }
    }
    fn session() -> Session {
        Session {
            base: url::Url::parse("https://fixture.invalid/").unwrap(),
            token: "bluefin-mesh-v1:fixture".into(),
            user: uuid::Uuid::new_v4(),
        }
    }
    fn pending(state: &mut State, id: u64, finished: bool) {
        state.jobs.insert(
            id,
            Job {
                epoch: state.epoch,
                finished: finished.then(|| Ok(Value::Null)),
                canceled: false,
                touched: Instant::now(),
                cleanup: None,
                handle: None,
            },
        );
        state.next = id;
    }
    #[test]
    fn retirement_keeps_reserved_slots_under_read_and_reply_pressure() {
        for finished in [false, true] {
            let mut state = State::default();
            state.session = Some(session());
            state.media_generation = 44;
            for id in 1..=if finished { 24 } else { 4 } {
                pending(&mut state, id, finished);
            }
            let command = Command::StopMedia {
                handle: session().token,
            };
            assert!(matches!(
                state.admit(&command),
                Ok(Admission::New {
                    cleanup: Some(Cleanup::Media),
                    ..
                })
            ));
            assert_eq!(state.media_generation, 0);
            let previous = state.epoch;
            let command = Command::Logout {
                handle: session().token,
            };
            assert!(matches!(
                state.admit(&command),
                Ok(Admission::New {
                    cleanup: Some(Cleanup::Account),
                    ..
                })
            ));
            assert!(state.session.is_none());
            assert_ne!(state.epoch, previous);
            assert!(
                state
                    .jobs
                    .values()
                    .filter(|job| job.cleanup.is_none())
                    .all(|job| job.canceled)
            );
            state.foreground = false;
            state.fence();
            assert!(
                state.retiring(),
                "backgrounding must keep the captured logout intent runnable"
            );
            assert!(
                state
                    .jobs
                    .values()
                    .filter(|job| job.cleanup.is_some())
                    .all(|job| !job.canceled)
            );
        }
    }
    #[test]
    fn stopping_media_fences_a_preparing_bridge_without_retiring_the_account() {
        let mut state = State::default();
        state.session = Some(session());
        let command = Command::Media {
            handle: session().token,
            path: format!("Bluefin/TV/v1/media/{}/0", "a".repeat(64)),
            kind: tv_account::MediaKind::Video,
        };
        let Admission::New { id, .. } = state.admit(&command).unwrap() else {
            panic!()
        };
        let epoch = state.epoch;
        assert_eq!(state.media_generation, id);
        let stop = Command::StopMedia {
            handle: session().token,
        };
        let Admission::New { id: stop_id, .. } = state.admit(&stop).unwrap() else {
            panic!()
        };
        assert!(
            state.admit(&command).is_err(),
            "a new decoder must wait for its previous drain"
        );
        // Coalesced stop still fences an already preparing generation before
        // returning the existing cleanup result.
        state.media_generation = id;
        assert!(matches!(state.admit(&stop),Ok(Admission::Existing(found)) if found==stop_id));
        assert_eq!(state.media_generation, 0);
        assert_eq!(state.epoch, epoch);
        assert!(state.session.is_some());
    }
    #[test]
    fn suspension_reserves_a_drain_job_and_cannot_replace_durable_logout() {
        let mut state = State::default();
        state.session = Some(session());
        for id in 1..=4 {
            pending(&mut state, id, false);
        }
        let Admission::New {
            id,
            cleanup: Some(Cleanup::Suspend),
            ..
        } = state.admit(&Command::Suspend).unwrap()
        else {
            panic!()
        };
        assert!(!state.foreground);
        assert!(state.session.is_none());
        assert!(state.admit(&Command::Resume).is_err());
        assert!(
            matches!(state.admit(&Command::Suspend), Ok(Admission::Existing(found)) if found == id)
        );
        assert_eq!(state.transition, Some(id));

        let mut state = State::default();
        state.session = Some(session());
        let Admission::New { id, .. } = state
            .admit(&Command::Logout {
                handle: session().token,
            })
            .unwrap()
        else {
            panic!()
        };
        assert!(
            matches!(state.admit(&Command::Suspend), Ok(Admission::Existing(found)) if found == id)
        );
        assert!(state.retiring());
        assert!(!state.jobs[&id].canceled);
        assert_eq!(state.transition, Some(id));
        assert!(state.admit(&Command::Resume).is_err());
    }
}
