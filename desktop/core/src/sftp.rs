//! SFTP upload. The server's host key must match the fingerprint the user trusted once
//! (trust on first use); a changed key stops every connection.

use crate::config::AuthKind;
use crate::paths::expand_home;
use crate::upload::model::Server;
use crate::upload::remote::{RemoteEntry, RemoteFs, RemoteKind};
use base64::Engine;
use sha2::{Digest, Sha256};
use ssh2::{MethodType, OpenFlags, OpenType, RenameFlags, Session, Sftp};
use std::fmt;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

#[derive(Debug)]
pub enum ConnectError {
    /// First connection: the user must confirm this fingerprint.
    UnknownHostKey(String),
    /// The server presents a different key than the trusted one.
    HostKeyChanged { trusted: String, presented: String },
    Other(String),
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConnectError::UnknownHostKey(fp) => write!(f, "Unbekannter Server-Schlüssel {fp}"),
            ConnectError::HostKeyChanged { trusted, presented } => write!(
                f,
                "Der Server-Schlüssel hat sich geändert (vertraut: {trusted}, jetzt: {presented}). Verbindung abgebrochen."
            ),
            ConnectError::Other(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ConnectError {}

fn other(context: &str, e: impl fmt::Display) -> ConnectError {
    ConnectError::Other(format!("{context}: {e}"))
}

pub struct Connection {
    _session: Session,
    sftp: Sftp,
}

/// `SHA256:<base64 without padding>`, as `ssh-keygen -lf` shows it.
fn fingerprint(key: &[u8]) -> String {
    format!("SHA256:{}", base64::engine::general_purpose::STANDARD_NO_PAD.encode(Sha256::digest(key)))
}

/// Host key algorithms in the order the libssh2 bundled with libssh2-sys 0.3.3 used by default.
/// Newer libssh2 prefers Ed25519 over ECDSA, so a server holding both would present a
/// different key and every stored `host_key` fingerprint would read as "changed".
/// Pinning the old order keeps existing fingerprints valid. SHA-1 `ssh-rsa` and `ssh-dss`
/// are left out: the bundled libssh2 no longer supports them.
const HOSTKEY_PREF: &str = "ecdsa-sha2-nistp256,ecdsa-sha2-nistp384,ecdsa-sha2-nistp521,\
ecdsa-sha2-nistp256-cert-v01@openssh.com,ecdsa-sha2-nistp384-cert-v01@openssh.com,\
ecdsa-sha2-nistp521-cert-v01@openssh.com,\
ssh-ed25519,ssh-ed25519-cert-v01@openssh.com,\
rsa-sha2-512,rsa-sha2-256,\
rsa-sha2-512-cert-v01@openssh.com,rsa-sha2-256-cert-v01@openssh.com";

fn new_session() -> Result<Session, ConnectError> {
    let session = Session::new().map_err(|e| other("SSH", e))?;
    session
        .method_pref(MethodType::HostKey, HOSTKEY_PREF)
        .map_err(|e| other("SSH-Host-Key-Algorithmen", e))?;
    Ok(session)
}

/// `LIBSSH2_ERROR_KEX_FAILURE`: client and server share no key exchange, cipher or host key method.
const KEX_FAILURE: ssh2::ErrorCode = ssh2::ErrorCode::Session(-5);

/// A failed key exchange most often means a very old server that only offers SHA-1 `ssh-rsa`
/// or `ssh-dss` host keys, which the bundled libssh2 no longer supports. Say so instead of
/// only passing on libssh2's generic message.
fn handshake_error(e: ssh2::Error) -> ConnectError {
    if e.code() == KEX_FAILURE {
        ConnectError::Other(format!(
            "SSH-Handshake: {e}. Server und App haben keine gemeinsamen Verfahren für den Schlüsselaustausch. \
Sehr alte Server, die nur veraltete Host-Keys (SHA-1 ssh-rsa oder ssh-dss) anbieten, werden nicht mehr unterstützt."
        ))
    } else {
        other("SSH-Handshake", e)
    }
}

/// Where and as whom to log in.
struct Login<'a> {
    host: &'a str,
    port: u16,
    user: &'a str,
    auth: &'a AuthKind,
    key_path: &'a str,
    host_key: &'a str,
}

/// Connects, requires the trusted host key and logs in.
fn establish(cfg: Login, secret: Option<&str>) -> Result<(Session, Sftp), ConnectError> {
    let host = cfg.host.trim();
    let addr = (host, cfg.port)
        .to_socket_addrs()
        .map_err(|e| other(&format!("{host} nicht gefunden"), e))?
        .next()
        .ok_or_else(|| ConnectError::Other(format!("{host} nicht gefunden")))?;
    let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(15)).map_err(|e| other(&format!("Verbindung zu {host}:{}", cfg.port), e))?;
    let mut session = new_session()?;
    session.set_tcp_stream(tcp);
    session.set_timeout(60_000);
    session.handshake().map_err(handshake_error)?;

    let (key, _) = session.host_key().ok_or_else(|| ConnectError::Other("Server liefert keinen Host-Key".into()))?;
    let presented = fingerprint(key);
    if cfg.host_key.is_empty() {
        return Err(ConnectError::UnknownHostKey(presented));
    }
    if cfg.host_key != presented {
        return Err(ConnectError::HostKeyChanged { trusted: cfg.host_key.to_owned(), presented });
    }

    let user = cfg.user.trim();
    match cfg.auth {
        AuthKind::Password => {
            let password = secret.ok_or_else(|| ConnectError::Other("Kein Passwort gespeichert".into()))?;
            session.userauth_password(user, password).map_err(|e| other("Anmeldung fehlgeschlagen", e))?;
        }
        AuthKind::Key => {
            let key_path = expand_home(cfg.key_path.trim());
            session
                .userauth_pubkey_file(user, None, &key_path, secret.filter(|s| !s.is_empty()))
                .map_err(|e| other("Anmeldung mit Schlüssel fehlgeschlagen", e))?;
        }
    }
    if !session.authenticated() {
        return Err(ConnectError::Other("Anmeldung fehlgeschlagen".into()));
    }
    let sftp = session.sftp().map_err(|e| other("SFTP nicht verfügbar", e))?;
    Ok((session, sftp))
}

/// A connection for `RemoteFs`, which takes whole paths.
pub fn open(server: &Server, secret: Option<&str>) -> Result<Connection, ConnectError> {
    let login = Login { host: &server.host, port: server.port, user: &server.user, auth: &server.auth, key_path: &server.key_path, host_key: &server.host_key };
    let (session, sftp) = establish(login, secret)?;
    Ok(Connection { _session: session, sftp })
}

/// Only "no such file" and "no such path" mean that something is not there; every other error is
/// passed on.
fn is_missing(e: &ssh2::Error) -> bool {
    matches!(e.code(), ssh2::ErrorCode::SFTP(2 | 10))
}

fn remote_entry(path: &Path, stat: &ssh2::FileStat) -> RemoteEntry {
    let kind = match stat.file_type() {
        ssh2::FileType::RegularFile => RemoteKind::File,
        ssh2::FileType::Directory => RemoteKind::Dir,
        ssh2::FileType::Symlink => RemoteKind::Symlink,
        _ => RemoteKind::Other,
    };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    RemoteEntry { name, kind, size: stat.size.unwrap_or(0) }
}

impl RemoteFs for Connection {
    fn list_dir(&self, path: &str) -> anyhow::Result<Option<Vec<RemoteEntry>>> {
        match self.sftp.readdir(Path::new(path)) {
            Ok(entries) => Ok(Some(entries.iter().map(|(path, stat)| remote_entry(path, stat)).collect())),
            Err(e) if is_missing(&e) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn lstat(&self, path: &str) -> anyhow::Result<Option<RemoteEntry>> {
        match self.sftp.lstat(Path::new(path)) {
            Ok(stat) => Ok(Some(remote_entry(Path::new(path), &stat))),
            Err(e) if is_missing(&e) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn read(&self, path: &str, sink: &mut dyn FnMut(&[u8]) -> anyhow::Result<()>) -> anyhow::Result<()> {
        let mut file = self.sftp.open(Path::new(path))?;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let n = file.read(&mut buffer)?;
            if n == 0 {
                return Ok(());
            }
            sink(&buffer[..n])?;
        }
    }

    fn mkdir(&self, path: &str) -> anyhow::Result<()> {
        Ok(self.sftp.mkdir(Path::new(path), 0o755)?)
    }

    fn write(&self, path: &str, source: &mut dyn Read) -> anyhow::Result<()> {
        let flags = OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE;
        let mut file = self.sftp.open_mode(Path::new(path), flags, 0o644, OpenType::File)?;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let n = source.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            file.write_all(&buffer[..n])?;
        }
        file.close()?;
        Ok(())
    }

    fn rename(&self, from: &str, to: &str, overwrite: bool) -> anyhow::Result<()> {
        // ssh2 reads `None` as "all flags", so not overwriting needs the empty set.
        let flags = if overwrite { RenameFlags::OVERWRITE | RenameFlags::ATOMIC | RenameFlags::NATIVE } else { RenameFlags::empty() };
        Ok(self.sftp.rename(Path::new(from), Path::new(to), Some(flags))?)
    }

    fn remove_file(&self, path: &str) -> anyhow::Result<bool> {
        match self.sftp.unlink(Path::new(path)) {
            Ok(()) => Ok(true),
            Err(e) if is_missing(&e) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    fn remove_dir(&self, path: &str) -> anyhow::Result<()> {
        Ok(self.sftp.rmdir(Path::new(path))?)
    }
}

#[cfg(test)]
mod tests {
    use super::{fingerprint, handshake_error, new_session, ConnectError, HOSTKEY_PREF, KEX_FAILURE};
    use ssh2::MethodType;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::thread;

    #[test]
    fn fingerprint_matches_openssh_format() {
        assert_eq!(fingerprint(b"abc"), "SHA256:ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0");
    }

    #[test]
    fn hostkey_pref_is_accepted_and_fully_supported() {
        // libssh2 silently drops unknown names from a preference list, so check each one.
        let session = new_session().expect("method_pref rejects HOSTKEY_PREF");
        let supported = session.supported_algs(MethodType::HostKey).unwrap();
        for name in HOSTKEY_PREF.split(',') {
            assert!(supported.contains(&name), "{name} is not supported by libssh2 (supported: {supported:?})");
        }
    }

    #[test]
    fn only_missing_files_and_paths_count_as_missing() {
        let error = |code| ssh2::Error::new(code, "x");
        assert!(super::is_missing(&error(ssh2::ErrorCode::SFTP(2))) && super::is_missing(&error(ssh2::ErrorCode::SFTP(10))));
        for code in [ssh2::ErrorCode::SFTP(3), ssh2::ErrorCode::SFTP(4), ssh2::ErrorCode::Session(-2)] {
            assert!(!super::is_missing(&error(code)), "{code:?}");
        }
    }

    #[test]
    fn kex_failure_explains_outdated_host_keys() {
        let kex = handshake_error(ssh2::Error::new(KEX_FAILURE, "Unable to exchange encryption keys"));
        assert!(matches!(kex, ConnectError::Other(_)));
        let message = kex.to_string();
        assert!(message.starts_with("SSH-Handshake: "), "{message}");
        assert!(message.contains("SHA-1 ssh-rsa"), "{message}");

        let other = handshake_error(ssh2::Error::new(ssh2::ErrorCode::Session(-13), "Socket disconnected"));
        assert!(!other.to_string().contains("SHA-1"), "{other}");
    }

    fn read_u32(buf: &[u8], pos: &mut usize) -> usize {
        let value = u32::from_be_bytes(buf[*pos..*pos + 4].try_into().unwrap()) as usize;
        *pos += 4;
        value
    }

    /// Captures the host key algorithm list the client sends in its KEXINIT, over loopback
    /// against a fake server that stops after the client's first packet (no sshd needed).
    #[test]
    fn handshake_offers_hostkey_algorithms_in_old_order() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.write_all(b"SSH-2.0-OpenSSH_test\r\n").unwrap();
            // Client identification line.
            let mut line = Vec::new();
            let mut byte = [0u8; 1];
            while !line.ends_with(b"\r\n") {
                stream.read_exact(&mut byte).unwrap();
                line.push(byte[0]);
            }
            assert!(line.starts_with(b"SSH-2.0-"));
            // First binary packet (unencrypted): length, padding length, payload, padding.
            let mut len = [0u8; 4];
            stream.read_exact(&mut len).unwrap();
            let mut packet = vec![0u8; u32::from_be_bytes(len) as usize];
            stream.read_exact(&mut packet).unwrap();
            let payload = &packet[1..packet.len() - packet[0] as usize];
            assert_eq!(payload[0], 20, "expected SSH_MSG_KEXINIT");
            let mut pos = 1 + 16; // message type + cookie
            let kex_len = read_u32(payload, &mut pos);
            pos += kex_len;
            let hostkey_len = read_u32(payload, &mut pos);
            String::from_utf8(payload[pos..pos + hostkey_len].to_vec()).unwrap()
        });

        let mut session = new_session().unwrap();
        session.set_tcp_stream(TcpStream::connect(addr).unwrap());
        session.set_timeout(10_000);
        // The fake server hangs up after the KEXINIT, so the handshake itself fails.
        assert!(session.handshake().is_err());
        assert_eq!(server.join().unwrap(), HOSTKEY_PREF);
    }
}

#[cfg(test)]
mod live_tests;
