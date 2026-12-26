//! Two HTTPS exchanges with the same approved origin. Git never sees a
//! network URL or credential. Only the validated Git payload reaches it.
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::client::validate_https;

type Check<T> = Result<T, &'static str>;
const TLS: &str = "Could not verify the HTTPS certificate or trust source.";
const CONNECT: &str = "HTTPS is unavailable. Check the server and review again.";
const PROTOCOL: &str = "Expected a Git Smart HTTP response from the reviewed repository.";
const AUTH: &str =
    "Authentication required or refused. Review the destination and supply a one-time credential.";
const LIMIT: &str = "The HTTPS response exceeds the local fetch limit.";
const TEMP: &str = "Could not create private HTTPS transfer storage.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Credential {
    username: String,
    token: String,
}

impl Credential {
    fn validate(&self) -> Check<()> {
        let matches = |value: &str, allowed: &[u8], max: usize| {
            (1..=max).contains(&value.len())
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || allowed.contains(&b))
        };
        if !matches(&self.username, b"-_.@", 128) || !matches(&self.token, b"-_./=+~", 1024) {
            return Err("Use a supported username and token without spaces or control characters.");
        }
        Ok(())
    }

    // Config syntax is safe only after the restrictive validation above.
    // The pipe is private to this one curl process, including on an error.
    fn send(&self, mut pipe: impl Write) -> std::io::Result<()> {
        writeln!(pipe, "user = \"{}:{}\"", self.username, self.token)
    }
}

impl Drop for Credential {
    fn drop(&mut self) {
        std::mem::take(&mut self.token).into_bytes().fill(0);
        std::mem::take(&mut self.username).into_bytes().fill(0);
    }
}

pub(super) struct Trust {
    pem: Vec<u8>,
    demo: bool,
}

impl Trust {
    pub(super) fn read(url: &str) -> Check<Self> {
        let demo = std::env::var_os("SUPER_GIT_DEMO_ROOT").is_some();
        let path = if let Some(root) = std::env::var_os("SUPER_GIT_DEMO_ROOT") {
            let origin = std::env::var("SUPER_GIT_TEST_ORIGIN").map_err(|_| TLS)?;
            validate_https(url, Some(&origin))?;
            let root = fs::canonicalize(root).map_err(|_| TLS)?;
            let path = root.parent().ok_or(TLS)?.join("tls/ca.pem");
            let supplied = std::env::var_os("SUPER_GIT_TEST_CA").ok_or(TLS)?;
            if supplied != path.as_os_str()
                || fs::canonicalize(&path).map_err(|_| TLS)?.as_os_str() != path.as_os_str()
                || !fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file())
            {
                return Err(TLS);
            }
            path
        } else {
            if std::env::var_os("SUPER_GIT_TEST_CA").is_some()
                || std::env::var_os("SUPER_GIT_TEST_ORIGIN").is_some()
            {
                return Err(TLS);
            }
            validate_https(url, None)?;
            PathBuf::from("/etc/ssl/cert.pem")
        };
        // Bind the review to bytes. Never give curl a mutable path supplied
        // by a checkout or an environment variable.
        let mut pem = Vec::new();
        const MAX_CA: u64 = 2 * 1024 * 1024;
        File::open(path)
            .map_err(|_| TLS)?
            .take(MAX_CA + 1)
            .read_to_end(&mut pem)
            .map_err(|_| TLS)?;
        if pem.is_empty() || pem.len() as u64 > MAX_CA || pem.contains(&0) {
            return Err(TLS);
        }
        Ok(Self { pem, demo })
    }

    pub(super) fn id(&self) -> String {
        format!("{:x}", Sha256::digest(&self.pem))
    }

    pub(super) fn is_demo(&self) -> bool {
        self.demo
    }
}

// Support a single pinned IPv4 destination. Reject non-public answers
// instead of allowing a second lookup to redirect a credential locally.
fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0
        || a >= 224
        || ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_documentation()
        || (a == 100 && (64..=127).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 88 && c == 99)
        || (a == 198 && (18..=19).contains(&b)))
}

fn pin(host: &str) -> Check<String> {
    let mut chosen = None;
    let addresses = (host, 443).to_socket_addrs().map_err(|_| CONNECT)?;
    for addr in addresses {
        if let std::net::SocketAddr::V4(addr) = addr {
            if !public_v4(*addr.ip()) {
                return Err("This address is outside the supported public HTTPS range.");
            }
            chosen.get_or_insert(*addr.ip());
        }
    }
    let ip = chosen.ok_or("A public IPv4 address is required for HTTPS.")?;
    Ok(format!("{host}:443:{ip}"))
}

pub(super) struct Connection {
    base: String,
    resolve: Option<String>,
    root: tempfile::TempDir,
    credential: Option<Credential>,
}

impl Connection {
    pub(super) fn new(url: &str, trust: Trust, credential: Option<Credential>) -> Check<Self> {
        if let Some(login) = &credential {
            login.validate()?;
        }
        let resolve = if trust.demo {
            None
        } else {
            let (host, _) = url
                .strip_prefix("https://")
                .and_then(|v| v.split_once('/'))
                .ok_or(CONNECT)?;
            Some(pin(host)?)
        };
        let root = tempfile::tempdir().map_err(|_| TEMP)?;
        private_dir(root.path())?;
        fs::write(root.path().join("anchors.pem"), trust.pem).map_err(|_| TEMP)?;
        fs::create_dir(root.path().join("empty")).map_err(|_| TEMP)?;
        Ok(Self {
            base: url.to_owned(),
            resolve,
            root,
            credential,
        })
    }

    pub(super) fn advertise(&self) -> Check<Vec<u8>> {
        self.exchange(None, 4 * 1024 * 1024)
    }

    pub(super) fn receive(&self, request: &[u8], destination: &Path) -> Check<()> {
        let bytes = self.exchange(Some(request), 64 * 1024 * 1024)?;
        File::create_new(destination)
            .and_then(|mut file| file.write_all(&bytes))
            .map_err(|_| TEMP)
    }

    fn command(&self, post: bool, limit: u64) -> Command {
        let mut cmd = Command::new("/usr/bin/curl");
        // -q must be first to disable curlrc. Do not delegate to netrc,
        // proxies, redirects, keychain credentials or configured Git helpers.
        cmd.current_dir(self.root.path())
            .env_clear()
            .env("HOME", self.root.path())
            .env("PATH", "/usr/bin:/bin")
            .args([
                "-q",
                "--silent",
                "--no-netrc",
                "--no-location",
                "--max-redirs",
                "0",
                "--proxy",
                "",
                "--noproxy",
                "*",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--no-ca-native",
                "--cacert",
                "anchors.pem",
                "--capath",
                "empty",
                "--tlsv1.2",
                "--http1.1",
                "--ipv4",
                "--connect-timeout",
                "10",
                "--max-time",
                "60",
                "--max-filesize",
                &limit.to_string(),
                "--globoff",
                "--write-out",
                "\n%{http_code}\n%{content_type}",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(resolve) = &self.resolve {
            cmd.args(["--resolve", resolve]);
        }
        if self.credential.is_some() {
            cmd.args(["--basic", "--config", "-"]);
        }
        if post {
            cmd.args([
                "--header",
                "Content-Type: application/x-git-upload-pack-request",
                "--header",
                "Accept: application/x-git-upload-pack-result",
                "--data-binary",
                "@request",
                "--url",
            ])
            .arg(format!("{}/git-upload-pack", self.base));
        } else {
            cmd.args([
                "--header",
                "Accept: application/x-git-upload-pack-advertisement",
                "--url",
            ])
            .arg(format!("{}/info/refs?service=git-upload-pack", self.base));
        }
        cmd
    }

    fn exchange(&self, request: Option<&[u8]>, limit: u64) -> Check<Vec<u8>> {
        if let Some(data) = request {
            // This file contains only packet lines with reviewed object IDs.
            fs::write(self.root.path().join("request"), data).map_err(|_| TEMP)?;
        }
        let mut child = self
            .command(request.is_some(), limit)
            .spawn()
            .map_err(|_| CONNECT)?;
        let pipe = child.stdin.take().expect("piped stdin");
        let sent = if let Some(login) = &self.credential {
            login.send(pipe)
        } else {
            drop(pipe);
            Ok(())
        };
        let mut bytes = Vec::new();
        let read = child
            .stdout
            .take()
            .expect("piped stdout")
            .take(limit + 1025)
            .read_to_end(&mut bytes);
        if sent.is_err() || read.is_err() || bytes.len() as u64 > limit + 1024 {
            let _ = child.kill();
        }
        let status = child.wait().map_err(|_| CONNECT)?;
        if bytes.len() as u64 > limit + 1024 {
            return Err(LIMIT);
        }
        sent.map_err(|_| CONNECT)?;
        read.map_err(|_| CONNECT)?;
        match status.code() {
            Some(0) => {}
            Some(51 | 58 | 60 | 77 | 83 | 90 | 91) => return Err(TLS),
            Some(63) => return Err(LIMIT),
            _ => return Err(CONNECT),
        }
        let size = body_length(&bytes, request.is_some())?;
        if size as u64 > limit {
            return Err(LIMIT);
        }
        bytes.truncate(size);
        Ok(bytes)
    }
}

fn private_dir(path: &Path) -> Check<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|_| TEMP)
}

fn body_length(bytes: &[u8], post: bool) -> Check<usize> {
    let mut sections = bytes.rsplitn(3, |b| *b == b'\n');
    let kind = sections.next().ok_or(PROTOCOL)?;
    let code = sections.next().ok_or(PROTOCOL)?;
    let body = sections.next().ok_or(PROTOCOL)?;
    match code {
        b"200" => {}
        b"401" | b"403" => return Err(AUTH),
        [b'3', _, _] => return Err("Redirect refused. Review the final HTTPS origin directly."),
        _ => return Err("The HTTPS origin did not return a successful Git response."),
    }
    let wanted = if post {
        "application/x-git-upload-pack-result"
    } else {
        "application/x-git-upload-pack-advertisement"
    };
    if !kind.eq_ignore_ascii_case(wanted.as_bytes()) {
        return Err(PROTOCOL);
    }
    Ok(body.len())
}

#[cfg(test)]
mod tests;
