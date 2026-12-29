//! The launcher supplies a fresh, private workplace. Only the native process
//! creates the repositories, before a webview or a user choice can exist.
use rustix::fs::{fstat, fstatfs, getpath, open, openat, Mode, OFlags};
use rustix::process::geteuid;
use std::env;
use std::io::{self, Read, Write};
use std::path::Path;

fn require(ok: bool) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other("Invalid practice session"))
    }
}

fn private(path: &Path) -> io::Result<u64> {
    let flags =
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let mut dir = open("/", flags, Mode::empty())?;
    for name in path.iter().skip(1) {
        require(name != ".." && !name.eq_ignore_ascii_case(".git"))?;
        dir = openat(&dir, name, flags, Mode::empty())?;
        require(fstatfs(&dir)?.f_flags & 0x1000 != 0)?;
    }
    let info = fstat(&dir)?;
    require(
        getpath(&dir)?.to_bytes() == path.as_os_str().as_encoded_bytes()
            && info.st_uid == geteuid().as_raw()
            && info.st_mode & 0o7777 == 0o700,
    )?;
    Ok(info.st_dev as u64)
}

pub fn start() -> io::Result<bool> {
    let mut args = env::args_os().skip(1);
    let mode = args
        .next()
        .ok_or_else(|| io::Error::other("Missing role"))?;
    require((mode == "--practice" || mode == "--check") && args.next().is_none())?;
    let check = mode == "--check";
    let run = env::current_dir()?;
    let home = run.join("home");
    let tmp = run.join("tmp");
    require(
        run.parent()
            .is_some_and(|p| p.ends_with("partial-practice"))
            && run
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.starts_with("partial-run-"))
            && env::var_os("PATH").as_deref() == Some("/usr/bin".as_ref())
            && ["HOME", "XDG_CONFIG_HOME", "CFFIXED_USER_HOME"]
                .iter()
                .all(|k| env::var_os(k).as_deref() == Some(home.as_os_str()))
            && ["TMPDIR", "TMP", "TEMP"]
                .iter()
                .all(|k| env::var_os(k).as_deref() == Some(tmp.as_os_str())),
    )?;
    let dev = private(&run)?;
    require(private(run.parent().unwrap())? == dev)?;
    for folder in [&home, &tmp] {
        require(private(folder)? == dev && std::fs::read_dir(folder)?.next().is_none())?;
    }
    require(std::fs::read_dir(&run)?.count() == 2)?;
    // Reject accidental direct invocation. The frame is not a grant:
    // even a matching launcher cannot name an existing checkout.
    let mut frame = [0; 32];
    io::stdin().read_exact(&mut frame)?;
    require(frame != [0; 32])?;
    if !check {
        require(io::stdin().read(&mut [0])? == 0)?;
    }
    Ok(check)
}

pub fn ready(check: bool) -> io::Result<()> {
    if check {
        writeln!(io::stdout(), "READY")?;
        io::stdout().flush()?;
        expect(b'G')
    } else {
        eprintln!("SG_PARTIAL_IDLE");
        Ok(())
    }
}

pub fn expect(byte: u8) -> io::Result<()> {
    let mut actual = [0];
    io::stdin().read_exact(&mut actual)?;
    require(actual[0] == byte)
}
