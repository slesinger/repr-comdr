//! An unfinished job as text (#135). The game keeps it in its save file and
//! brings the job back the next time: the case, what has been done to the
//! machine, the effort spent and what Petr has said. The machine comes back
//! switched off.

use serde::{Deserialize, Serialize};

use crate::case::Case;
use crate::effort::Ledger;
use crate::sim::{BenchState, Simulation};

/// Goes up when old saves can no longer be read.
const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Job {
    version: u32,
    case: String,
    hints_given: Vec<usize>,
    effort: Ledger,
    bench: BenchState,
}

/// A job read back: everything the bench needs to carry on.
pub struct Restored {
    pub case: Case,
    pub sim: Simulation,
    pub effort: Ledger,
    pub hints_given: Vec<usize>,
}

/// Write a job down. "" if it cannot be written, which would be a bug.
pub fn write(case: &Case, sim: &Simulation, effort: &Ledger, hints_given: &[usize]) -> String {
    let job = Job {
        version: VERSION,
        case: case.id.clone(),
        hints_given: hints_given.to_vec(),
        effort: effort.clone(),
        bench: sim.bench_state(),
    };
    toml::to_string(&job).unwrap_or_default()
}

/// Read a job back. None if the text is damaged, from another version, or its
/// case is not in the game any more.
pub fn read(text: &str) -> Option<Restored> {
    let job: Job = toml::from_str(text).ok()?;
    if job.version != VERSION {
        return None;
    }
    let case = crate::builtin::case(&job.case)?;
    let sim = case.start()?.with_bench_state(job.bench)?;
    let mut hints_given = job.hints_given;
    hints_given.retain(|i| *i < case.hints.len());
    Some(Restored {
        case,
        sim,
        effort: job.effort,
        hints_given,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin;
    use crate::case::{self, CaseOutcome};
    use crate::sim::Install;

    fn again(case: &Case, sim: &Simulation, effort: &Ledger, hints: &[usize]) -> Restored {
        read(&write(case, sim, effort, hints)).unwrap()
    }

    #[test]
    fn every_case_survives_saving() {
        for case in builtin::cases() {
            let sim = case.start().unwrap();
            let effort = Ledger::for_case(&case);
            let r = again(&case, &sim, &effort, &[]);
            assert_eq!(r.sim.bench_state(), sim.bench_state(), "{}", case.id);
            assert_eq!(r.effort, effort, "{}", case.id);
        }
    }

    #[test]
    fn a_half_done_repair_goes_on() {
        let case = builtin::case("001_dead_pla").unwrap();
        let mut sim = case.start().unwrap();
        let mut effort = Ledger::for_case(&case);
        sim.set_power(true);
        sim.settle();
        sim.set_power(false);
        sim.remove("U8").unwrap();
        effort.charge("Remove U8", 13);
        let mut r = again(&case, &sim, &effort, &[0, 99]);
        assert!(!r.sim.is_powered());
        assert!(r.sim.is_removed("U8"));
        assert_eq!(r.effort.spent(), 13);
        assert_eq!(
            r.hints_given,
            [0],
            "a hint the case does not have is dropped"
        );
        let how = Install {
            new_part: true,
            fit_socket: true,
        };
        r.sim.install("U8", how).unwrap();
        assert_eq!(case::evaluate(&r.sim), CaseOutcome::Fixed);
        r.effort.hand_back(CaseOutcome::Fixed);
        let done = again(&r.case, &r.sim, &r.effort, &r.hints_given);
        assert!(done.sim.is_socketed("U8"));
        assert_eq!(done.effort.closed(), Some(CaseOutcome::Fixed));
    }

    #[test]
    fn a_damaged_save_is_refused() {
        let case = builtin::case("001_dead_pla").unwrap();
        let sim = case.start().unwrap();
        let text = write(&case, &sim, &Ledger::for_case(&case), &[]);
        assert!(read(&text).is_some());
        assert!(read("").is_none());
        assert!(read(&text[..text.len() / 2]).is_none());
        assert!(read(&text.replace("version = 1", "version = 999")).is_none());
        assert!(read(&text.replace("001_dead_pla", "000_gone")).is_none());
        assert!(read(&text.replace("\"U8\"", "\"U99\"")).is_none());
    }
}
