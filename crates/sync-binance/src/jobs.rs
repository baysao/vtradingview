//! Schedule entries for the symbols the catalog selected. Pure: the caller passes the current
//! jobs and the desired symbols, and gets back what was added and removed.

use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub symbol: String,
    pub tf: &'static str,
    pub next_at: i64,
    pub retried: bool,
    /// Set by the demand reconciler: only demanded jobs are fetched (15-05 AC-3).
    pub demanded: bool,
}

/// Brings `jobs` in line with `desired` x `tfs`. Jobs for symbols no longer selected are dropped;
/// new pairs start due now and not demanded (the demand reconciler turns them on). Returns (added, removed).
pub fn reconcile(jobs: &mut Vec<Job>, desired: &[String], tfs: &[&'static str], now: i64) -> (usize, usize) {
    let want: HashSet<(String, &'static str)> =
        desired.iter().flat_map(|s| tfs.iter().map(move |tf| (s.clone(), *tf))).collect();
    let before = jobs.len();
    jobs.retain(|j| want.contains(&(j.symbol.clone(), j.tf)));
    let removed = before - jobs.len();

    let have: HashSet<(String, &'static str)> = jobs.iter().map(|j| (j.symbol.clone(), j.tf)).collect();
    let mut added = 0;
    for symbol in desired {
        for tf in tfs {
            if !have.contains(&(symbol.clone(), *tf)) {
                jobs.push(Job { symbol: symbol.clone(), tf, next_at: now, retried: false, demanded: false });
                added += 1;
            }
        }
    }
    (added, removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn adds_new_pairs_due_now_and_not_demanded() {
        let mut jobs = Vec::new();
        assert_eq!(reconcile(&mut jobs, &s(&["AAA", "BBB"]), &["M1", "M5"], 100), (4, 0));
        assert_eq!(jobs.len(), 4);
        assert!(jobs.iter().all(|j| j.next_at == 100 && !j.demanded));
    }

    #[test]
    fn drops_symbols_no_longer_selected_and_keeps_the_rest() {
        let mut jobs = Vec::new();
        reconcile(&mut jobs, &s(&["AAA", "BBB"]), &["M1"], 100);
        jobs[0].demanded = true;
        jobs[0].next_at = 555;
        assert_eq!(reconcile(&mut jobs, &s(&["AAA"]), &["M1"], 200), (0, 1));
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].symbol, "AAA");
        assert_eq!(jobs[0].next_at, 555, "an existing job keeps its schedule");
    }

    #[test]
    fn an_empty_selection_drops_everything() {
        let mut jobs = Vec::new();
        reconcile(&mut jobs, &s(&["AAA"]), &["M1"], 100);
        assert_eq!(reconcile(&mut jobs, &[], &["M1"], 200), (0, 1));
        assert!(jobs.is_empty());
    }
}
