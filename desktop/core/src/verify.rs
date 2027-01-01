//! Compares the live site with the local files, file by file, byte for byte.

use crate::shell::Runner;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub checked: usize,
    pub identical: usize,
    /// `path: reason`, e.g. `index.html: anderer Inhalt` or `logo.svg: HTTP 404`.
    pub problems: Vec<String>,
    /// Not fetched because the answer can never equal the file: dotfiles and server-side scripts.
    #[serde(default)]
    pub skipped: usize,
    #[serde(default)]
    pub cancelled: bool,
}

fn url_for(base: &str, path: &str) -> String {
    let encoded: String = path
        .split('/')
        .map(|segment| {
            segment
                .bytes()
                .map(|b| match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
                    _ => format!("%{b:02X}"),
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/");
    format!("{}/{}", base.trim_end_matches('/'), encoded)
}

/// A file the web server is expected to deliver.
pub struct Expected {
    pub path: String,
    pub sha256: String,
    pub size: u64,
}

/// Enough for the body of a file of this size on a slow line (32 KB/s).
fn body_timeout(size: u64) -> Duration {
    Duration::from_secs(60 + size / (32 * 1024))
}

fn check(agent: &ureq::Agent, base: &str, file: &Expected, cancel: &Runner) -> Result<(), String> {
    let request = agent.get(&url_for(base, &file.path)).header("User-Agent", "OpenFTPUpload verify");
    let response = request.config().timeout_recv_body(Some(body_timeout(file.size))).build().call().map_err(|e| match e {
        ureq::Error::StatusCode(code) => format!("HTTP {code}"),
        other => other.to_string(),
    })?;
    // One byte more than expected already means "different"; nothing is kept in memory.
    let mut body = response.into_body().into_reader().take(file.size.saturating_add(1));
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        cancel.check().map_err(|e| e.to_string())?;
        let n = body.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    if hex::encode(hasher.finalize()) == file.sha256 {
        Ok(())
    } else {
        Err("anderer Inhalt".into())
    }
}

/// Servers hide dotfiles and run these instead of sending them.
fn is_skipped(path: &str) -> bool {
    path.split('/').any(|s| s.starts_with('.'))
        || path
            .rsplit('/')
            .next()
            .and_then(|name| name.rsplit_once('.'))
            .is_some_and(|(_, end)| ["php", "phtml", "cgi", "pl", "asp", "aspx", "jsp"].iter().any(|s| end.eq_ignore_ascii_case(s)))
}

/// Fetches every file below `base` with a few parallel requests; no new request
/// starts once `cancel` is set.
pub fn compare_files(base: &str, files: &[Expected], cancel: &Runner, on_progress: impl Fn(usize, usize) + Sync) -> Report {
    let total = files.len();
    let files: Vec<&Expected> = files.iter().filter(|f| !is_skipped(&f.path)).collect();
    let agent = crate::net::download_agent();
    let base = &crate::net::url(base);
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let problems = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| loop {
                if cancel.is_cancelled() {
                    break;
                }
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(file) = files.get(i) else { break };
                if let Err(reason) = check(&agent, base, file, cancel) {
                    // A download the user stopped is not a finding.
                    if cancel.is_cancelled() {
                        break;
                    }
                    problems.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{}: {reason}", file.path));
                }
                on_progress(done.fetch_add(1, Ordering::SeqCst) + 1, files.len());
            });
        }
    });
    let mut problems = problems.into_inner().unwrap_or_else(|e| e.into_inner());
    problems.sort();
    let checked = done.into_inner();
    Report { checked, identical: checked - problems.len(), problems, skipped: total - files.len(), cancelled: cancel.is_cancelled() }
}

#[cfg(test)]
mod tests {
    use super::{compare_files, url_for, Expected};
    use crate::shell::Runner;

    fn files(paths: &[&str]) -> Vec<Expected> {
        paths.iter().map(|p| Expected { path: p.to_string(), sha256: String::new(), size: 0 }).collect()
    }

    /// Answers one request with `body`.
    fn serve(body: &'static str) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0u8; 4096]).unwrap();
            let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
        });
        base
    }

    #[test]
    fn compares_the_delivered_bytes() {
        let expected = |size| {
            [Expected { path: "a.txt".into(), sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(), size }]
        };
        for (body, identical) in [("abc", 1), ("abd", 0), ("abcd", 0), ("ab", 0)] {
            let report = compare_files(&serve(body), &expected(3), &Runner::default(), |_, _| {});
            assert_eq!((report.checked, report.identical), (1, identical), "{body}: {:?}", report.problems);
        }
    }

    #[test]
    fn skips_dotfiles_and_server_side_scripts_without_a_request() {
        let list = files(&["index.PHP", "a/.htaccess", ".well-known/x", "cgi/run.cgi", "x.aspx", "y.jsp"]);
        let report = compare_files("http://127.0.0.1:1", &list, &Runner::default(), |_, _| {});
        assert_eq!((report.checked, report.skipped, report.problems.len()), (0, 6, 0));
    }

    #[test]
    fn a_cancelled_check_sends_nothing() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let cancel = Runner::default();
        cancel.cancel();
        let report = compare_files(&base, &files(&["index.html"]), &cancel, |_, _| {});
        assert!(report.cancelled && report.checked == 0 && report.identical == 0);
        assert!(listener.accept().is_err(), "no connection");
    }

    #[test]
    fn encodes_segments() {
        assert_eq!(url_for("https://example.com/", "a b/ü.html"), "https://example.com/a%20b/%C3%BC.html");
    }
}
