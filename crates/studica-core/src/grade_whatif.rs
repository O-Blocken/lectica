//! The grade-average "what if" calculator: the current average on the Danish 7-step scale, the
//! average once some hypothetical grades are added, and the inverse (what the next grades must
//! average to reach a target). Pure arithmetic; nothing here touches the network or the disk.
//!
//! # What the data says, and what is assumed
//!
//! * Studica's grades carry a label on the 7-step scale and a kind (term, annual, exam) but
//!   **no weights** (no ECTS, no exam-versus-year factor). Callers therefore pass every real
//!   grade with weight `1.0`: an unweighted mean in which each grade counts once. The maths
//!   still honours any weight a caller supplies, so a future source that does carry weights
//!   needs no change here.
//! * The average is `sum(value * weight) / sum(weight)` over the **valid** entries. An entry is
//!   valid when its value is on the scale ([`STEPS`]) and its weight is finite and positive;
//!   anything else is skipped rather than poisoning the result, and never panics.
//! * Per-subject averages use the same rule over that subject's entries (names compared
//!   ignoring case and surrounding space).
//! * Every figure is an **estimate**: the school's own rules for the final mark (rounding,
//!   which grades count) are not known to the app.
//!
//! The inverse is [`needed`]: the lowest average the next `count` grades must reach for the
//! overall average to land on or above a target, rounded **up** to the next step of the scale.

/// The Danish 7-step scale, lowest first.
pub const STEPS: [i32; 7] = [-3, 0, 2, 4, 7, 10, 12];

/// Tolerance when comparing a float to a step, so `6.999999999` still means 7.
const EPS: f64 = 1e-9;

/// Whether `value` is a step of the scale.
pub fn on_scale(value: i32) -> bool {
    STEPS.contains(&value)
}

/// The lowest step that is at least `x`; `None` when `x` is not a finite number or lies above
/// the top step.
pub fn round_up_to_step(x: f64) -> Option<i32> {
    if !x.is_finite() {
        return None;
    }
    STEPS.iter().copied().find(|&s| f64::from(s) >= x - EPS)
}

/// One grade, real or hypothetical.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub subject: String,
    /// A step of the scale.
    pub value: i32,
    /// Positive and finite; `1.0` when the source supplies no weights.
    pub weight: f64,
}

impl Entry {
    /// An unweighted entry (weight `1.0`).
    pub fn new(subject: impl Into<String>, value: i32) -> Self {
        Self::weighted(subject, value, 1.0)
    }

    /// An entry with an explicit weight.
    pub fn weighted(subject: impl Into<String>, value: i32, weight: f64) -> Self {
        Self {
            subject: subject.into(),
            value,
            weight,
        }
    }

    fn valid(&self) -> bool {
        on_scale(self.value) && self.weight.is_finite() && self.weight > 0.0
    }
}

/// Sum of `value * weight`, total weight and count of the valid entries.
fn totals<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> (f64, f64, usize) {
    entries
        .into_iter()
        .filter(|e| e.valid())
        .fold((0.0, 0.0, 0), |(sum, weight, n), e| {
            (
                sum + f64::from(e.value) * e.weight,
                weight + e.weight,
                n + 1,
            )
        })
}

/// The weighted mean of the valid entries; `None` when there are none.
pub fn mean<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Option<f64> {
    let (sum, weight, _) = totals(entries);
    (weight > 0.0).then(|| sum / weight)
}

fn same_subject(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// One subject's averages.
#[derive(Debug, Clone, PartialEq)]
pub struct SubjectAverage {
    /// The subject as first seen (real grades first, then hypothetical-only subjects).
    pub subject: String,
    /// Valid real grades counted.
    pub grades: usize,
    /// Valid hypothetical grades counted.
    pub added: usize,
    /// Average of the real grades; `None` without any.
    pub current: Option<f64>,
    /// Average with the hypothetical grades; `None` without any grade at all.
    pub with_added: Option<f64>,
}

/// The whole projection.
#[derive(Debug, Clone, PartialEq)]
pub struct Projection {
    /// Valid real grades counted.
    pub grades: usize,
    /// Valid hypothetical grades counted.
    pub added: usize,
    pub current: Option<f64>,
    pub with_added: Option<f64>,
    /// `with_added - current`, when both exist.
    pub delta: Option<f64>,
    /// Per subject, in first-seen order.
    pub subjects: Vec<SubjectAverage>,
}

/// The average of `current` alone and of `current` plus `added`, overall and per subject.
/// Invalid entries are skipped.
pub fn project(current: &[Entry], added: &[Entry]) -> Projection {
    let mut names: Vec<&str> = Vec::new();
    for e in current.iter().chain(added).filter(|e| e.valid()) {
        if !names.iter().any(|n| same_subject(n, &e.subject)) {
            names.push(e.subject.trim());
        }
    }
    let subjects = names
        .into_iter()
        .map(|name| {
            let mine = |e: &&Entry| same_subject(&e.subject, name);
            let real: Vec<&Entry> = current.iter().filter(mine).collect();
            let extra: Vec<&Entry> = added.iter().filter(mine).collect();
            SubjectAverage {
                subject: name.to_owned(),
                grades: totals(real.iter().copied()).2,
                added: totals(extra.iter().copied()).2,
                current: mean(real.iter().copied()),
                with_added: mean(real.iter().copied().chain(extra.iter().copied())),
            }
        })
        .collect();
    let now = mean(current);
    let with = mean(current.iter().chain(added));
    Projection {
        grades: totals(current).2,
        added: totals(added).2,
        current: now,
        with_added: with,
        delta: now.zip(with).map(|(a, b)| b - a),
        subjects,
    }
}

/// The answer to "what do the next grades need to average?".
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Need {
    /// Whatever the next grades are, even all -3, the average stays at or above the target.
    Met,
    /// The next grades must average at least `exact`; `step` is that rounded up to the scale.
    Needed { exact: f64, step: i32 },
    /// Even all 12 would not reach the target.
    Unreachable,
    /// The target is not a number, `count` is zero, or `weight` is not positive and finite.
    /// Unreachable from Lectica's calculator, which clamps the target to the scale, keeps
    /// `count` at one or more and passes weight `1.0`; the variant exists for callers that
    /// pass their own parameters.
    Invalid,
}

/// The least average the next `count` grades (each of `weight`) must reach for the overall
/// average of `current` plus those grades to be at least `target`.
///
/// `x = (target * (W + count * weight) - S) / (count * weight)` where `S` and `W` are the sum
/// and total weight of the valid current grades; with no current grades that is `target`.
pub fn needed(current: &[Entry], target: f64, count: u32, weight: f64) -> Need {
    if !target.is_finite() || count == 0 || !weight.is_finite() || weight <= 0.0 {
        return Need::Invalid;
    }
    let (sum, have, _) = totals(current);
    let add = f64::from(count) * weight;
    let exact = (target * (have + add) - sum) / add;
    if !exact.is_finite() {
        return Need::Invalid;
    }
    if exact <= f64::from(STEPS[0]) + EPS {
        return Need::Met;
    }
    match round_up_to_step(exact) {
        Some(step) => Need::Needed { exact, step },
        None => Need::Unreachable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(subject: &str, value: i32) -> Entry {
        Entry::new(subject, value)
    }

    fn close(a: Option<f64>, b: f64) {
        let a = a.unwrap_or(f64::NAN);
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    fn needed_step(n: Need) -> (f64, i32) {
        match n {
            Need::Needed { exact, step } => (exact, step),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn no_data_has_no_average() {
        let p = project(&[], &[]);
        assert_eq!((p.current, p.with_added, p.delta), (None, None, None));
        assert_eq!((p.grades, p.added), (0, 0));
        assert!(p.subjects.is_empty());
        assert_eq!(mean(&[]), None);
    }

    #[test]
    fn a_single_grade_is_its_own_average() {
        let p = project(&[e("Dansk", 10)], &[]);
        close(p.current, 10.0);
        close(p.with_added, 10.0);
        close(p.delta, 0.0);
        assert_eq!(p.subjects.len(), 1);
        close(p.subjects[0].current, 10.0);
    }

    #[test]
    fn an_unweighted_mean_counts_every_grade_once() {
        let grades = [e("A", 12), e("A", 4), e("B", 7)];
        close(mean(&grades), 23.0 / 3.0);
        let p = project(&grades, &[]);
        close(p.subjects[0].current, 8.0);
        close(p.subjects[1].current, 7.0);
        assert_eq!(p.subjects[0].grades, 2);
    }

    #[test]
    fn weights_are_honoured() {
        let grades = [Entry::weighted("A", 12, 3.0), Entry::weighted("A", 0, 1.0)];
        close(mean(&grades), 9.0);
        // A hypothetical double-weight -3: (36 - 6) / 6 = 5.
        let p = project(&grades, &[Entry::weighted("A", -3, 2.0)]);
        close(p.with_added, 5.0);
        close(p.delta, -4.0);
    }

    #[test]
    fn hypothetical_grades_move_the_average_overall_and_per_subject() {
        let current = [e("Dansk", 10), e("Dansk", 12), e("Mat", 4)];
        let p = project(&current, &[e("Mat", 12), e(" dansk ", 7)]);
        close(p.current, 26.0 / 3.0);
        close(p.with_added, 45.0 / 5.0);
        assert!(p.delta.is_some_and(|d| d > 0.0));
        assert_eq!(p.subjects.len(), 2);
        let dansk = &p.subjects[0];
        assert_eq!((dansk.grades, dansk.added), (2, 1));
        close(dansk.current, 11.0);
        close(dansk.with_added, 29.0 / 3.0);
        close(p.subjects[1].with_added, 8.0);
    }

    #[test]
    fn a_subject_with_only_hypothetical_grades_has_no_current_average() {
        let p = project(&[e("A", 7)], &[e("B", 12)]);
        assert_eq!(p.subjects[1].subject, "B");
        assert_eq!(p.subjects[1].current, None);
        close(p.subjects[1].with_added, 12.0);
        close(p.with_added, 9.5);
    }

    #[test]
    fn invalid_entries_are_skipped_not_fatal() {
        let bad = [
            e("A", 5),
            e("A", 11),
            Entry::weighted("A", 7, f64::NAN),
            Entry::weighted("A", 7, 0.0),
            Entry::weighted("A", 7, -1.0),
            Entry::weighted("A", 7, f64::INFINITY),
            e("A", 10),
        ];
        close(mean(&bad), 10.0);
        let p = project(&bad, &bad);
        assert_eq!((p.grades, p.added), (1, 1));
        close(p.with_added, 10.0);
        assert_eq!(project(&bad[..2], &[]).current, None);
    }

    #[test]
    fn rounding_up_lands_on_the_next_step() {
        assert_eq!(round_up_to_step(-5.0), Some(-3));
        assert_eq!(round_up_to_step(-3.0), Some(-3));
        assert_eq!(round_up_to_step(-0.5), Some(0));
        assert_eq!(round_up_to_step(0.1), Some(2));
        assert_eq!(round_up_to_step(3.0), Some(4));
        assert_eq!(round_up_to_step(4.0), Some(4));
        assert_eq!(round_up_to_step(4.0 + 1e-12), Some(4));
        assert_eq!(round_up_to_step(7.01), Some(10));
        assert_eq!(round_up_to_step(10.5), Some(12));
        assert_eq!(round_up_to_step(12.0), Some(12));
        assert_eq!(round_up_to_step(12.1), None);
        assert_eq!(round_up_to_step(f64::NAN), None);
        assert_eq!(round_up_to_step(f64::INFINITY), None);
    }

    #[test]
    fn a_reachable_target_gives_the_minimum_average_rounded_up() {
        let current = [e("A", 7), e("A", 10)]; // S 17, W 2
        // One more grade to reach 9: 27 - 17 = 10.
        let (exact, step) = needed_step(needed(&current, 9.0, 1, 1.0));
        assert!((exact - 10.0).abs() < 1e-9);
        assert_eq!(step, 10);
        // Two more to reach 9: (36 - 17) / 2 = 9.5 -> 10.
        let (exact, step) = needed_step(needed(&current, 9.0, 2, 1.0));
        assert!((exact - 9.5).abs() < 1e-9);
        assert_eq!(step, 10);
        // From nothing the target itself is the need: 5.5 rounds up to 7.
        let (exact, step) = needed_step(needed(&[], 5.5, 3, 1.0));
        assert!((exact - 5.5).abs() < 1e-9);
        assert_eq!(step, 7);
    }

    #[test]
    fn the_need_is_the_minimum_step_that_really_reaches_the_target() {
        let current = [e("A", 7), e("A", 4), e("B", 10)];
        let avg_with = |count: u32, step: i32| {
            let add: Vec<Entry> = (0..count).map(|_| e("X", step)).collect();
            project(&current, &add).with_added.unwrap_or(f64::NAN)
        };
        for target in [3.0, 5.0, 6.5, 7.0, 8.0, 9.0, 10.5] {
            for count in 1..=4u32 {
                if let Need::Needed { step, .. } = needed(&current, target, count, 1.0) {
                    assert!(avg_with(count, step) >= target - 1e-9);
                    if let Some(&lower) = STEPS.iter().rev().find(|&&s| s < step) {
                        assert!(avg_with(count, lower) < target, "{target} {count}");
                    }
                }
            }
        }
    }

    #[test]
    fn an_unreachable_target_says_so() {
        let current = [e("A", 4), e("A", 4)];
        // Even a 12 as the only extra grade: (8 + 12) / 3 = 6.67 < 9.
        assert_eq!(needed(&current, 9.0, 1, 1.0), Need::Unreachable);
        assert_eq!(needed(&[], 12.5, 2, 1.0), Need::Unreachable);
        assert_eq!(needed(&current, 13.0, 50, 1.0), Need::Unreachable);
    }

    #[test]
    fn the_top_step_is_reachable_exactly() {
        // (10 + x) / 2 >= 11 needs x = 12.
        assert_eq!(
            needed(&[e("A", 10)], 11.0, 1, 1.0),
            Need::Needed {
                exact: 12.0,
                step: 12
            }
        );
    }

    #[test]
    fn an_already_met_target_needs_nothing() {
        let current = [e("A", 12), e("A", 12), e("A", 12)];
        assert_eq!(needed(&current, -3.0, 1, 1.0), Need::Met);
        assert_eq!(needed(&current, -10.0, 2, 1.0), Need::Met);
        assert_eq!(needed(&[], -3.0, 1, 1.0), Need::Met);
        // (36 + x) / 4 >= 8 needs x >= -4: any grade will do.
        assert_eq!(needed(&current, 8.0, 1, 1.0), Need::Met);
        // (36 + x) / 4 >= 10 needs x >= 4: a floor, though the average is already above 10.
        assert_eq!(
            needed(&current, 10.0, 1, 1.0),
            Need::Needed {
                exact: 4.0,
                step: 4
            }
        );
        // (12 + x) / 2 >= 5.5 needs x >= -1: below 00 but above -3, so a -3 would miss it.
        assert_eq!(
            needed(&[e("A", 12)], 5.5, 1, 1.0),
            Need::Needed {
                exact: -1.0,
                step: 0
            }
        );
    }

    #[test]
    fn weights_change_the_need() {
        let current = [Entry::weighted("A", 7, 2.0)];
        // (14 + 2x) / 4 >= 10 needs x >= 13: out of reach.
        assert_eq!(needed(&current, 10.0, 1, 2.0), Need::Unreachable);
        // (14 + 6x) / 8 >= 10 needs x >= 11 -> 12.
        let (exact, step) = needed_step(needed(&current, 10.0, 1, 6.0));
        assert!((exact - 11.0).abs() < 1e-9);
        assert_eq!(step, 12);
    }

    #[test]
    fn nan_and_invalid_input_never_panic() {
        let current = [e("A", 7)];
        assert_eq!(needed(&current, f64::NAN, 1, 1.0), Need::Invalid);
        assert_eq!(needed(&current, f64::INFINITY, 1, 1.0), Need::Invalid);
        assert_eq!(needed(&current, f64::NEG_INFINITY, 1, 1.0), Need::Invalid);
        assert_eq!(needed(&current, 7.0, 0, 1.0), Need::Invalid);
        assert_eq!(needed(&current, 7.0, 1, 0.0), Need::Invalid);
        assert_eq!(needed(&current, 7.0, 1, -2.0), Need::Invalid);
        assert_eq!(needed(&current, 7.0, 1, f64::NAN), Need::Invalid);
        assert_eq!(needed(&current, 7.0, 1, f64::INFINITY), Need::Invalid);
        assert_eq!(needed(&current, 7.0, u32::MAX, f64::MAX), Need::Invalid);
        // Invalid current grades are ignored by the inverse as well.
        let junk = [Entry::weighted("A", 7, f64::NAN), e("A", 99)];
        assert_eq!(needed(&junk, 7.0, 1, 1.0), needed(&[], 7.0, 1, 1.0));
    }
}
