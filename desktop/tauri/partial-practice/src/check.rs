//! Only the hidden, separately launched process scripts synthetic choices.
//! It reports the rows actually published by the native reader. A renderer
//! vote alone cannot satisfy the independent Git and fingerprint checks.
use super::{Choice, View};
use serde::Serialize;
use std::io::{self, Write};

#[derive(Default)]
pub struct Check {
    cancelled: bool,
    main: Vec<Vec<String>>,
    linked: Vec<Vec<String>>,
}

impl Check {
    pub fn decision(&mut self, generation: u32, choice: Choice) -> Option<bool> {
        match (generation, choice) {
            (1, Choice::Main) if !self.cancelled => {
                self.cancelled = true;
                Some(false)
            }
            (2, Choice::Main) if self.cancelled && self.main.is_empty() => Some(true),
            (4, Choice::Linked) if self.main.len() == 208 && self.linked.is_empty() => Some(true),
            _ => None,
        }
    }

    pub fn record(&mut self, generation: u32, view: &View) -> bool {
        let (rows, limit) = match (generation, view.choice) {
            (2, Choice::Main) => (&mut self.main, 208),
            (4, Choice::Linked) => (&mut self.linked, 212),
            _ => return false,
        };
        if !self.cancelled
            || view.offset != rows.len()
            || view.total != limit
            || view.commits.len() != 100.min(limit - rows.len())
        {
            return false;
        }
        for row in &view.commits {
            let mut edge = vec![row.sha.clone()];
            edge.extend(row.parents.iter().cloned());
            rows.push(edge);
        }
        true
    }

    pub fn report(&self, generation: u32) -> io::Result<()> {
        if generation != 5 || !self.cancelled || self.main.len() != 208 || self.linked.len() != 212
        {
            return Err(io::Error::other("Incomplete hidden check"));
        }
        #[derive(Serialize)]
        struct Output<'a> {
            ok: bool,
            main: &'a [Vec<String>],
            linked: &'a [Vec<String>],
            cancelled: usize,
        }
        let mut out = io::stdout().lock();
        serde_json::to_writer(
            &mut out,
            &Output {
                ok: true,
                main: &self.main,
                linked: &self.linked,
                cancelled: 1,
            },
        )?;
        writeln!(out)?;
        out.flush()?;
        super::launch::expect(b'X')
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_decisions_cannot_skip_or_replay_the_cancel() {
        let mut check = Check::default();
        assert_eq!(check.decision(2, Choice::Main), None);
        assert_eq!(check.decision(1, Choice::Linked), None);
        assert_eq!(check.decision(1, Choice::Main), Some(false));
        assert_eq!(check.decision(1, Choice::Main), None);
        assert_eq!(check.decision(2, Choice::Main), Some(true));
        assert_eq!(check.decision(4, Choice::Linked), None);
        assert!(check.report(5).is_err());
    }
}
