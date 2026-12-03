//! Local device-link controls are available to the installation's OS owner.
use super::{Command, Service, operate, unavailable};
use crate::{ApiError, AppState};
use bluefin_mesh_connect::{DEFAULT_CONNECT_WINDOW_SECONDS, InviteIntent};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, ErrorKind},
    os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    sync::watch,
};
use uuid::Uuid;

const MAX_COMMAND_BYTES: u64 = bluefin_mesh_connect::protocol::DEVICE_CONTROL_MAX_BYTES as u64;
const IO_TIMEOUT: Duration = Duration::from_secs(5);

/// Private Unix-socket listener whose peer-credential checks limit device-link
/// and mesh controls to the installation's operating-system owner.
pub struct LocalControl {
    listener: UnixListener,
    path: PathBuf,
    owner: u32,
    media_account: Option<Uuid>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Reply {
    View(super::Snapshot),
    LibraryCode {
        code: String,
        #[serde(rename = "expiresAtUnixMs")]
        expires_at_unix_ms: u64,
    },
    Error {
        error: String,
    },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Request {
    Device(Command),
    Library(LibraryCommand),
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
enum LibraryCommand {
    ShareLibrary { endpoint: [u8; 32] },
}

impl LocalControl {
    /// The caller must hold this installation's existing exclusive identity lease.
    pub fn bind(path: &Path, media_account: Option<Uuid>) -> io::Result<Self> {
        let parent = path
            .parent()
            .ok_or_else(|| invalid("Device control requires a directory."))?;
        let directory = fs::symlink_metadata(parent)?;
        if !path.is_absolute() || !directory.is_dir() || directory.mode() & 0o077 != 0 {
            return Err(invalid("Device control requires a private directory."));
        }
        match fs::symlink_metadata(path) {
            Ok(current) if current.file_type().is_socket() && current.uid() == directory.uid() => {
                match std::os::unix::net::UnixStream::connect(path) {
                    Err(error) if error.kind() == ErrorKind::ConnectionRefused => {
                        fs::remove_file(path)?;
                    }
                    _ => return Err(invalid("The Bluefin control socket is already owned.")),
                }
            }
            Ok(_) => return Err(invalid("The Bluefin control path is occupied.")),
            Err(error) if error.kind() == ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
        let listener = UnixListener::bind(path)?;
        let control = Self {
            listener,
            path: path.to_path_buf(),
            owner: directory.uid(),
            media_account,
        };
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        if fs::symlink_metadata(path)?.uid() != control.owner {
            return Err(invalid("The Bluefin control socket owner does not match."));
        }
        Ok(control)
    }

    /// Serve commands from this installation's OS user until Bluefin shuts down.
    pub async fn run(
        self,
        service: Arc<Service>,
        state: AppState,
        mut finish: watch::Receiver<bool>,
    ) {
        while !*finish.borrow() {
            let connection = tokio::select! {
                incoming = self.listener.accept() => incoming,
                _ = finish.changed() => break,
            };
            let Ok((stream, _)) = connection else { break };
            let _ = tokio::select! {
                outcome = self.handle(&service, &state, stream) => outcome,
                _ = finish.changed() => break,
            };
        }
    }

    async fn handle(
        &self,
        service: &Arc<Service>,
        state: &AppState,
        mut stream: UnixStream,
    ) -> io::Result<()> {
        if stream.peer_cred()?.uid() != self.owner {
            return Err(invalid(
                "Only the local Bluefin owner may control device links.",
            ));
        }
        let mut bytes = Vec::new();
        tokio::time::timeout(
            IO_TIMEOUT,
            (&mut stream)
                .take(MAX_COMMAND_BYTES + 1)
                .read_to_end(&mut bytes),
        )
        .await??;
        if bytes.len() as u64 > MAX_COMMAND_BYTES {
            return Err(invalid("The device control command is too long."));
        }
        let request: Request = serde_json::from_slice(&bytes)?;
        let result = match request {
            Request::Device(command) => {
                operate(Arc::clone(service), command).await.map(Reply::View)
            }
            Request::Library(LibraryCommand::ShareLibrary { endpoint }) => {
                self.share_library(service, state, endpoint).await
            }
        };
        let response = match result {
            Ok(reply) => reply,
            Err(error) => Reply::Error {
                error: error.to_string(),
            },
        };
        let response = serde_json::to_vec(&response)?;
        tokio::time::timeout(IO_TIMEOUT, stream.write_all(&response)).await??;
        Ok(())
    }

    async fn share_library(
        &self,
        service: &Arc<Service>,
        state: &AppState,
        endpoint: [u8; 32],
    ) -> Result<Reply, ApiError> {
        let account = self.media_account.ok_or_else(|| {
            ApiError::Forbidden(
                "The local Bluefin owner has not selected a library account.".into(),
            )
        })?;
        let owner = service.owner.try_lock().map_err(|_| unavailable())?;
        if !owner
            .profile
            .peers
            .iter()
            .any(|peer| peer.endpoint_id == endpoint)
        {
            return Err(ApiError::Forbidden(
                "Link this Bluefin device before sharing the library.".into(),
            ));
        }
        let account_service = state.mesh_accounts().ok_or_else(unavailable)?;
        let invite = account_service
            .issue(
                state,
                InviteIntent::DeviceConnect,
                Some(account),
                DEFAULT_CONNECT_WINDOW_SECONDS,
            )
            .await?;
        let code = invite
            .get("code")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(unavailable)?
            .to_owned();
        let expires_at_unix_ms = invite
            .get("expiresAtUnixMs")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(unavailable)?;
        Ok(Reply::LibraryCode {
            code,
            expires_at_unix_ms,
        })
    }
}

impl Drop for LocalControl {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(ErrorKind::PermissionDenied, message)
}

#[cfg(test)]
#[path = "bluefin_device_links_local_tests.rs"]
mod tests;
