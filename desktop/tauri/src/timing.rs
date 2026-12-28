//! Only the explicitly timed hidden Manager run owns a clock. The launcher
//! drains these short stderr frames independently of the picker protocol.
//! Never forward a payload, error string or user-provided name.
use std::io::{self, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

use serde::Deserialize;

static CLOCK: OnceLock<Clock> = OnceLock::new();
const LIMIT: usize = 8192;

#[derive(Deserialize)]
struct Names {
    host: Vec<String>,
    stage: Vec<String>,
    invoke: Vec<String>,
    worker: Vec<String>,
}

struct Clock {
    start: Instant,
    next: AtomicUsize,
    count: AtomicUsize,
    names: Names,
}

impl Clock {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            next: AtomicUsize::new(1),
            count: AtomicUsize::new(0),
            names: serde_json::from_str(include_str!("../manager_timing.json"))
                .expect("fixed timing dictionary"),
        }
    }

    fn reserve(&self) -> bool {
        let number = self.count.fetch_add(1, Ordering::Relaxed);
        if number == LIMIT - 1 {
            // The last slot must survive even if a child sends many counters.
            self.line("host", 0, "limit", "dropped");
        }
        number < LIMIT - 1
    }
    fn write(&self, group: &str, id: usize, name: &str, edge: &str) {
        if !self.reserve() {
            return;
        }
        let allowed = match group {
            "host" => &self.names.host,
            "stage" => &self.names.stage,
            "invoke" => &self.names.invoke,
            "worker" => &self.names.worker,
            _ => return,
        };
        if !allowed.iter().any(|n| n == name) {
            self.line("host", 0, "limit", "dropped");
        } else {
            self.line(group, id, name, edge);
        }
    }

    fn line(&self, group: &str, id: usize, name: &str, edge: &str) {
        // Take the timestamp under the line lock so concurrent operations
        // cannot leave a decreasing clock. A closed observer grants nothing.
        let mut stderr = io::stderr().lock();
        let ms = self.start.elapsed().as_millis();
        let _ =
            writeln!(stderr, "SGM1 {ms} {group} {id} {name} {edge}").and_then(|_| stderr.flush());
    }

    fn web(&self, frame: &str) -> bool {
        let mut fields = frame.split(' ');
        let (Some(group), Some(id), Some(name), Some(edge), None) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            return false;
        };
        let Ok(id) = id.parse::<u16>() else {
            return false;
        };
        // The webview has no way to emit a worker, watchdog or check result
        // through this channel, even during a deliberately failed assertion.
        let known = match (group, id, edge) {
            ("stage", 0, "mark") => &self.names.stage,
            ("invoke", 1.., "start" | "ok" | "error") => &self.names.invoke,
            _ => return false,
        };
        if !known.iter().any(|v| v == name) {
            return false;
        }
        self.write(group, usize::from(id), name, edge);
        true
    }
}

fn eligible(check: bool, mode: Option<&str>, lab: bool, requested: bool) -> bool {
    check && mode == Some("--manager-practice") && !lab && requested
}

pub fn enable(check: bool, mode: Option<&str>, lab: bool) {
    if check
        && eligible(
            check,
            mode,
            lab,
            std::env::var_os("SG_MANAGER_CHECK_TIMING").as_deref() == Some("1".as_ref()),
        )
    {
        CLOCK.get_or_init(Clock::new);
    }
}
pub fn active() -> bool {
    CLOCK.get().is_some()
}

pub fn web(frame: &str) -> bool {
    frame.len() <= 96 && CLOCK.get().is_some_and(|clock| clock.web(frame))
}

pub fn note(name: &'static str, edge: &'static str) {
    if let Some(clock) = CLOCK.get() {
        clock.write("host", 0, name, edge);
    }
}

pub struct Span {
    id: usize,
    group: &'static str,
    name: &'static str,
    end: &'static str,
}

impl Span {
    pub fn start(group: &'static str, name: &'static str) -> Self {
        let id = CLOCK
            .get()
            .map_or(0, |clock| clock.next.fetch_add(1, Ordering::Relaxed));
        let span = Self {
            id,
            group,
            name,
            end: "returned",
        };
        span.step("start");
        span
    }
    pub fn step(&self, edge: &'static str) {
        if let Some(clock) = CLOCK.get() {
            clock.write(self.group, self.id, self.name, edge);
        }
    }
    pub fn child(
        &self,
        kind: super_git_core::git::command::metrics::Kind,
        cost: super_git_core::git::command::metrics::Cost,
    ) {
        let Some(clock) = CLOCK.get() else {
            return;
        };
        // Resolve the enum locally. No received bytes are copied to stderr.
        let Ok(serde_json::Value::String(label)) = serde_json::to_value(kind) else {
            return;
        };
        if !clock.reserve() {
            return;
        }
        let mut stderr = io::stderr().lock();
        let ms = clock.start.elapsed().as_millis();
        let _ = writeln!(
            stderr,
            "SGM2 {ms} {} {label} {} {} {}",
            self.id, cost.count, cost.self_us, cost.max_us
        )
        .and_then(|_| stderr.flush());
    }

    pub fn end(mut self, edge: &'static str) {
        self.end = edge;
    }
}
impl Drop for Span {
    fn drop(&mut self) {
        self.step(self.end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_explicit_hidden_manager_check_can_start_the_clock() {
        let mode = Some("--manager-practice");
        assert!(eligible(true, mode, false, true));
        assert!(!eligible(false, mode, false, true));
        assert!(!eligible(true, mode, true, true));
        assert!(!eligible(true, mode, false, false));
        for other in [
            "--folder",
            "--practice",
            "--organizer",
            "--worker",
            "--workspace-writer",
            "--fetch-practice",
        ] {
            assert!(!eligible(true, Some(other), false, true));
        }
    }
    #[test]
    fn no_arbitrary_output_or_terminal_events_from_renderer() {
        let clock = Clock::new();
        for input in [
            "host 0 watchdog timeout",
            "worker 4 read ok",
            "stage 0 folder/value mark",
            "stage 1 revision mark",
            "invoke 0 history start",
            "invoke 100000 catalog ok",
            "invoke 3 history start extra",
            "invoke 3 arbitrary ok",
            "invoke 7 draft dropped",
            "invoke 1 remember ok\nhost 0 report ok",
        ] {
            assert!(!clock.web(input));
        }
        assert_eq!(clock.count.load(Ordering::Relaxed), 0);
    }
}
