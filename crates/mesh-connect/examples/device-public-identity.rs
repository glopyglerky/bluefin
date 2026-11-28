//! Print only public routing and certificate metadata from a local device credential.
//!
//! This operator helper never binds an endpoint or contacts a network. Supply an
//! owner-managed read-only credential file (for example, systemd LoadCredential),
//! never a seed in argv or an environment variable.

use std::{
    fs::File,
    io::{self, Read, Write},
    path::Path,
    process::ExitCode,
};

use mesh_connect::native::DeviceIdentity;
use serde::Serialize;
use zeroize::Zeroizing;

#[derive(Debug, PartialEq, Eq, Serialize)]
struct PublicIdentity {
    endpoint_id: [u8; 32],
    server_certificate_sha256: [u8; 32],
}

fn read_public_identity(mut input: impl Read) -> Result<PublicIdentity, &'static str> {
    let mut seed = Zeroizing::new([0_u8; 32]);
    input
        .read_exact(seed.as_mut())
        .map_err(|_| "device credential must contain exactly 32 bytes")?;
    let mut extra = Zeroizing::new([0_u8; 1]);
    if input
        .read(extra.as_mut())
        .map_err(|_| "device credential could not be read")?
        != 0
    {
        return Err("device credential must contain exactly 32 bytes");
    }

    let identity = DeviceIdentity::from_seed(*seed).map_err(|_| "device credential is invalid")?;
    let public = PublicIdentity {
        endpoint_id: identity
            .listener_endpoint_id()
            .map_err(|_| "public routing identity could not be derived")?,
        server_certificate_sha256: identity.certificate_sha256(),
    };
    Ok(public)
}

fn load_public_identity(path: &Path) -> Result<PublicIdentity, &'static str> {
    let input = File::open(path).map_err(|_| "device credential is unavailable")?;
    let metadata = input
        .metadata()
        .map_err(|_| "device credential metadata is unavailable")?;
    if !metadata.is_file() || metadata.len() != 32 {
        return Err("device credential must be a regular file of exactly 32 bytes");
    }
    read_public_identity(input)
}

fn run() -> Result<(), &'static str> {
    let mut args = std::env::args_os().skip(1);
    let path = args
        .next()
        .ok_or("expected one device credential file path")?;
    if args.next().is_some() {
        return Err("expected one device credential file path");
    }
    let public = load_public_identity(Path::new(&path))?;
    let mut output = io::stdout().lock();
    serde_json::to_writer(&mut output, &public)
        .map_err(|_| "public identity output could not be written")?;
    writeln!(output).map_err(|_| "public identity output could not be written")
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            // All error text is fixed; do not echo paths, input, keys, or source errors.
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn emits_only_reconstructed_public_identity() {
        let seed = [71_u8; 32];
        let expected = DeviceIdentity::from_seed(seed).unwrap();
        let first = read_public_identity(Cursor::new(seed)).unwrap();
        let second = read_public_identity(Cursor::new(seed)).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.endpoint_id, expected.listener_endpoint_id().unwrap());
        assert_eq!(
            first.server_certificate_sha256,
            expected.certificate_sha256()
        );
        let json = serde_json::to_value(first).unwrap();
        let object = json.as_object().unwrap();
        assert_eq!(object.len(), 2);
        assert!(object.contains_key("endpoint_id"));
        assert!(object.contains_key("server_certificate_sha256"));
    }

    #[test]
    fn refuses_short_extended_and_invalid_credentials() {
        assert!(read_public_identity(Cursor::new([71_u8; 31])).is_err());
        assert!(read_public_identity(Cursor::new([71_u8; 33])).is_err());
        assert!(read_public_identity(Cursor::new([0_u8; 32])).is_err());
    }
}
