//! The grade "What if I get…" calculator (IDEA "Grade What-If"): the student adds hypothetical
//! grades on the 7-step scale and sees the new average, overall and per subject, next to the
//! current one; the inverse answers "what must my next grades average to reach a target?".
//!
//! It is local to the screen: the hypothetical grades live in [`App::grade_whatif`], are never
//! stored or sent, and are cleared when the student leaves the view. The arithmetic and its
//! assumptions are in `studica_core::grade_whatif`. Real grades count as the exam diploma does,
//! weighted by level; the screen says so and labels every figure as an estimate.

use super::{DASH, Metrics, card, grade_text, number, section_heading, surface};
use crate::app::{App, GradeWhatIf};
use crate::i18n::{self, I18n, k, p};
use crate::ui::theme::{Theme, space, ty};
use crate::ui::widgets::{ButtonKind, button, muted_badge_sized, segment, segmented_keyed};
use rune::{Direction, El, col, row, text};
use studica_core::grade_whatif::{self, Entry, Need, STEPS};

/// The real grades the calculator starts from: those the exam diploma would count, weighted by
/// level (`grade_whatif::diploma_entries`).
pub fn current_entries(s: &App) -> Vec<Entry> {
    grade_whatif::diploma_entries(&s.grades)
}

/// The hypothetical grades, each with its subject's weight.
fn added_entries(s: &App) -> Vec<Entry> {
    s.grade_whatif
        .added
        .iter()
        .map(|(subject, value)| {
            Entry::weighted(
                subject.clone(),
                *value,
                grade_whatif::weight_in(&s.grades, subject),
            )
        })
        .collect()
}

/// The subjects a grade can be added to, alphabetical (as the grade list shows them). One entry
/// per subject exactly as `grade_whatif::project` groups them — case and surrounding space do
/// not split a subject — and spelled as the projection's rows spell it, so a picked subject and
/// the results rows always name the same thing.
pub fn subjects(s: &App) -> Vec<String> {
    let mut names: Vec<String> = grade_whatif::project(&current_entries(s), &[])
        .subjects
        .into_iter()
        .map(|a| a.subject)
        .filter(|name| !name.is_empty())
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// The subject the next grade goes to: the chosen one when it still exists, else the first.
pub fn chosen_subject(w: &GradeWhatIf, subjects: &[String]) -> Option<String> {
    w.subject
        .as_ref()
        .filter(|name| subjects.contains(name))
        .or_else(|| subjects.first())
        .cloned()
}

/// A figure to one decimal, or a dash.
fn avg(tr: &I18n, v: Option<f64>) -> String {
    v.filter(|v| v.is_finite())
        .map_or_else(|| DASH.to_owned(), |v| number(tr, v, 1))
}

fn avg_spoken(tr: &I18n, v: Option<f64>) -> String {
    v.filter(|v| v.is_finite()).map_or_else(
        || i18n::t(tr, k::GRADES_WHATIF_UNAVAILABLE),
        |v| number(tr, v, 1),
    )
}

/// The section, or `None` when there are no grades at all.
pub fn section(s: &App, t: &Theme, m: &Metrics) -> Option<El> {
    if s.grades.is_empty() {
        return None;
    }
    let tr = s.tr();
    let names = subjects(s);
    let chosen = chosen_subject(&s.grade_whatif, &names);
    let current = current_entries(s);
    let added = added_entries(s);
    let projection = grade_whatif::project(&current, &added);

    let builder = builder_card(s, t, m, &names, chosen.as_deref());
    let results = results_card(s, t, m, &projection);
    let inverse = inverse_card(s, t, m, &current);
    let body = if m.narrow {
        col()
            .w_full()
            .gap(space::S4)
            .child(builder)
            .child(results)
            .child(inverse)
    } else {
        row()
            .w_full()
            .gap(space::S4)
            .items_start()
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(space::S4)
                    .child(builder)
                    .child(inverse),
            )
            .child(results.w(380.0).min_w(300.0))
    };
    Some(
        col()
            .key("grades/whatif")
            .w_full()
            .gap(space::S3)
            .child(section_heading(
                t,
                m,
                "grades/whatif-heading",
                &i18n::t(tr, k::GRADES_WHATIF_HEADING),
            ))
            .child(
                text(i18n::t(tr, k::GRADES_WHATIF_INTRO))
                    .key("grades/whatif/intro")
                    .font(ty::sized(m.meta_px, 400.0))
                    .color(t.text_secondary)
                    .wrap(),
            )
            .child(body),
    )
}

fn label(t: &Theme, m: &Metrics, words: String) -> El {
    text(words)
        .font(ty::sized(m.meta_px, 650.0))
        .color(t.text_secondary)
        .wrap()
}

// --- adding grades ---------------------------------------------------------------------------------

fn builder_card(s: &App, t: &Theme, m: &Metrics, names: &[String], chosen: Option<&str>) -> El {
    let tr = s.tr();
    let w = &s.grade_whatif;
    let subject_label = i18n::t(tr, k::GRADES_WHATIF_SUBJECT);
    let value_label = i18n::t(tr, k::GRADES_WHATIF_VALUE);

    let subject_segments = names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let pick = name.clone();
            segment(
                t,
                &format!("grades/whatif/subject/{i}"),
                name,
                chosen == Some(name.as_str()),
            )
            .dir(Direction::Auto)
            .on_press(move |s: &mut App| s.grade_whatif.subject = Some(pick.clone()))
        })
        .collect();
    let value_segments = STEPS
        .iter()
        .map(|&v| {
            let text = grade_text(&v.to_string());
            segment(t, &format!("grades/whatif/value/{v}"), &text, w.value == v)
                .dir(Direction::Ltr)
                .on_press(move |s: &mut App| s.grade_whatif.value = v)
        })
        .collect();

    // "Add grade" only does something when a subject is chosen and the list has room: at the
    // cap or without a subject the button is disabled and says why.
    let reason = if w.added.len() >= GradeWhatIf::MAX_ADDED {
        Some(i18n::t(tr, k::GRADES_WHATIF_ADD_FULL))
    } else if chosen.is_none() {
        Some(i18n::t(tr, k::GRADES_WHATIF_ADD_NO_SUBJECT))
    } else {
        None
    };
    let mut add = button(
        t,
        "grades/whatif/add",
        &i18n::t(tr, k::GRADES_WHATIF_ADD),
        ButtonKind::Primary,
    );
    if reason.is_none() {
        if let Some(subject) = chosen.map(str::to_owned) {
            add = add.on_press(move |s: &mut App| {
                let value = s.grade_whatif.value;
                s.grade_whatif.add(subject.clone(), value);
            });
        }
    } else {
        add = add.disabled(true);
    }
    let mut actions = col().w_full().gap(space::S2);
    if let Some(reason) = reason {
        actions = actions.child(
            text(reason)
                .key("grades/whatif/add-note")
                .font(ty::sized(m.meta_px, 500.0))
                .color(t.text_secondary)
                .wrap(),
        );
    }
    let actions = actions.child(row().w_full().justify_end().child(add));

    let mut card_el = card()
        .key("grades/whatif/builder")
        .role("group")
        .label(i18n::t(tr, k::GRADES_WHATIF_BUILDER_LABEL))
        .py(space::S4)
        .gap(space::S3);
    if !names.is_empty() {
        // No named subject at all: the picker would be an empty radio group, so it is left out.
        card_el =
            card_el.child(label(t, m, subject_label.clone()).key("grades/whatif/subject-label"));
        card_el = card_el.child(
            segmented_keyed(
                t,
                "grades/whatif/subjects",
                &subject_label,
                subject_segments,
            )
            .flex_wrap(),
        );
    }
    card_el = card_el
        .child(label(t, m, value_label.clone()).key("grades/whatif/value-label"))
        .child(segmented_keyed(t, "grades/whatif/values", &value_label, value_segments).flex_wrap())
        .child(actions.key("grades/whatif/actions"));

    card_el = card_el.child(
        text(i18n::t(tr, k::GRADES_WHATIF_ADDED_HEADING))
            .key("grades/whatif/added-heading")
            .role("heading")
            .level(3)
            .font(ty::sized(m.meta_px, 650.0))
            .color(t.text_secondary),
    );
    if w.added.is_empty() {
        card_el = card_el.child(
            text(i18n::t(tr, k::GRADES_WHATIF_ADDED_NONE))
                .key("grades/whatif/added-none")
                .font(ty::sized(m.meta_px, 500.0))
                .color(t.text_secondary)
                .wrap(),
        );
    } else {
        let mut list = col()
            .key("grades/whatif/added")
            .role("list")
            .label(i18n::t(tr, k::GRADES_WHATIF_ADDED_HEADING))
            .w_full()
            .gap(space::S2);
        for (i, (subject, value)) in w.added.iter().enumerate() {
            list = list.child(added_row(s, t, m, i, subject, *value));
        }
        card_el = card_el.child(list).child(
            row()
                .key("grades/whatif/clear-row")
                .w_full()
                .justify_end()
                .child(
                    button(
                        t,
                        "grades/whatif/clear",
                        &i18n::t(tr, k::GRADES_WHATIF_CLEAR),
                        ButtonKind::Ghost,
                    )
                    .border(1.0, t.border_subtle)
                    .on_press(|s: &mut App| s.grade_whatif.added.clear()),
                ),
        );
    }
    surface(t, card_el)
}

fn added_row(s: &App, t: &Theme, m: &Metrics, index: usize, subject: &str, value: i32) -> El {
    let tr = s.tr();
    let grade = grade_text(&value.to_string());
    let spoken = i18n::fmt(
        tr,
        k::GRADES_WHATIF_REMOVE_SPOKEN,
        &[("grade", &grade), ("subject", &subject)],
    );
    row()
        .key(format!("grades/whatif/added/{index}"))
        .role("listitem")
        .label(i18n::fmt(
            tr,
            k::GRADES_WHATIF_ADDED_SPOKEN,
            &[("grade", &grade), ("subject", &subject)],
        ))
        .w_full()
        .gap(space::S3)
        .center_y()
        .child(
            text(grade)
                .a11y_hidden()
                .dir(Direction::Ltr)
                .font(ty::tabular(ty::sized(m.title_px, 700.0)))
                .color(t.text_primary),
        )
        .child(
            text(subject.to_owned())
                .a11y_hidden()
                .font(ty::sized(m.meta_px, 500.0))
                .color(t.text_primary)
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            button(
                t,
                &format!("grades/whatif/remove/{index}"),
                &i18n::t(tr, k::GRADES_WHATIF_REMOVE),
                ButtonKind::Ghost,
            )
            .label(spoken)
            .border(1.0, t.border_subtle)
            .on_press(move |s: &mut App| s.grade_whatif.remove(index)),
        )
}

// --- the result --------------------------------------------------------------------------------------

fn figure_block(t: &Theme, m: &Metrics, key: &str, words: String, value: String) -> El {
    col()
        .gap(2.0)
        .child(
            text(words)
                .font(ty::sized(m.meta_px, 500.0))
                .color(t.text_secondary),
        )
        .child(
            text(value)
                .key(key.to_owned())
                .dir(Direction::Ltr)
                .font(ty::tabular(ty::sized(m.stat_px, 700.0)))
                .color(t.text_primary),
        )
}

/// `Up 0.5 on your current average` / `Down …` / `No change …`, from the two figures as the
/// card shows them (both rounded to a decimal before they are compared).
fn delta_text(tr: &I18n, current: Option<f64>, with_added: Option<f64>) -> String {
    match current
        .zip(with_added)
        .and_then(|(now, with)| super::whatif::delta(now, with))
    {
        Some(d) if d > 0.0 => i18n::fmt(tr, k::GRADES_WHATIF_UP, &[("value", &number(tr, d, 1))]),
        Some(d) => i18n::fmt(tr, k::GRADES_WHATIF_DOWN, &[("value", &number(tr, -d, 1))]),
        None => i18n::t(tr, k::GRADES_WHATIF_SAME),
    }
}

fn results_card(s: &App, t: &Theme, m: &Metrics, p_: &grade_whatif::Projection) -> El {
    let tr = s.tr();
    let any = p_.added > 0;
    let mut card_el = card()
        .key("grades/whatif/results")
        .role("group")
        .label(i18n::t(tr, k::GRADES_WHATIF_RESULTS_LABEL))
        .py(space::S4)
        .gap(space::S3)
        .child(row().child(muted_badge_sized(
            t,
            &i18n::t(tr, k::GRADES_WHATIF_ESTIMATE),
            m.chip_px,
        )));

    // The polite live region: the overall figures in one sentence that changes as grades are
    // added and removed.
    let now = avg(tr, p_.current);
    let with = avg(tr, p_.with_added);
    let delta = delta_text(tr, p_.current, p_.with_added);
    let overall_name = i18n::t(tr, k::GRADES_WHATIF_OVERALL);
    let now_name = i18n::t(tr, k::GRADES_WHATIF_NOW);
    let with_name = i18n::t(tr, k::GRADES_WHATIF_WITH);
    let spoken = if any && p_.current.is_some() {
        format!(
            "{overall_name}. {now_name} {}, {with_name} {}. {delta}",
            avg_spoken(tr, p_.current),
            avg_spoken(tr, p_.with_added),
        )
    } else if any {
        format!(
            "{overall_name}. {with_name} {}",
            avg_spoken(tr, p_.with_added)
        )
    } else {
        format!(
            "{overall_name}. {now_name} {}. {}",
            avg_spoken(tr, p_.current),
            i18n::t(tr, k::GRADES_WHATIF_HINT)
        )
    };
    let mut live = col()
        .key("grades/whatif/overall")
        .role("status")
        .label(spoken)
        .w_full()
        .gap(space::S3)
        .child(
            text(overall_name)
                .a11y_hidden()
                .font(ty::sized(m.meta_px, 600.0))
                .color(t.text_secondary),
        )
        .child(
            row()
                .a11y_hidden()
                .gap(space::S6)
                .flex_wrap()
                .child(figure_block(
                    t,
                    m,
                    "grades/whatif/now",
                    now_name,
                    now.clone(),
                ))
                .children(any.then(|| {
                    figure_block(t, m, "grades/whatif/with", with_name.clone(), with.clone())
                })),
        );
    live = live.child(if any && p_.current.is_some() {
        text(delta)
            .key("grades/whatif/delta")
            .a11y_hidden()
            .font(ty::sized(m.meta_px, 600.0))
            .color(t.text_primary)
            .wrap()
    } else {
        text(if p_.current.is_none() {
            i18n::t(tr, k::GRADES_WHATIF_NO_GRADES)
        } else {
            i18n::t(tr, k::GRADES_WHATIF_HINT)
        })
        .key("grades/whatif/hint")
        .a11y_hidden()
        .font(ty::sized(m.meta_px, 500.0))
        .color(t.text_secondary)
        .wrap()
    });
    card_el = card_el.child(live);

    if !p_.subjects.is_empty() {
        let mut list = col()
            .key("grades/whatif/subjects-list")
            .role("list")
            .label(i18n::t(tr, k::GRADES_WHATIF_SUBJECTS_HEADING))
            .w_full()
            .gap(space::S2);
        for (i, sub) in p_.subjects.iter().enumerate() {
            list = list.child(subject_row(s, t, m, i, sub));
        }
        card_el = card_el
            .child(
                text(i18n::t(tr, k::GRADES_WHATIF_SUBJECTS_HEADING))
                    .key("grades/whatif/subjects-heading")
                    .role("heading")
                    .level(3)
                    .font(ty::sized(m.meta_px, 650.0))
                    .color(t.text_secondary),
            )
            .child(list);
    }

    card_el = card_el
        .child(
            text(i18n::count(
                tr,
                p::GRADES_WHATIF_BASIS,
                p_.grades as u64,
                &[],
            ))
            .key("grades/whatif/basis")
            .font(ty::sized(m.meta_px - 1.0, 400.0))
            .color(t.text_secondary)
            .wrap(),
        )
        .child(
            text(i18n::t(tr, k::GRADES_WHATIF_NOTE))
                .font(ty::sized(m.meta_px - 1.0, 400.0))
                .color(t.text_secondary)
                .wrap(),
        );
    surface(t, card_el)
}

fn subject_row(
    s: &App,
    t: &Theme,
    m: &Metrics,
    index: usize,
    sub: &grade_whatif::SubjectAverage,
) -> El {
    let tr = s.tr();
    let changed = sub.added > 0;
    let spoken = if changed {
        i18n::fmt(
            tr,
            k::GRADES_WHATIF_SUBJECT_SPOKEN,
            &[
                ("subject", &sub.subject),
                ("now", &avg_spoken(tr, sub.current)),
                ("with", &avg_spoken(tr, sub.with_added)),
            ],
        )
    } else {
        i18n::fmt(
            tr,
            k::GRADES_WHATIF_SUBJECT_NOW_SPOKEN,
            &[
                ("subject", &sub.subject),
                ("now", &avg_spoken(tr, sub.current)),
            ],
        )
    };
    let mut figures = row().a11y_hidden().gap(space::S4).flex_wrap().child(
        text(format!(
            "{} {}",
            i18n::t(tr, k::GRADES_WHATIF_NOW),
            avg(tr, sub.current)
        ))
        .font(ty::sized(m.meta_px, 500.0))
        .color(t.text_secondary),
    );
    if changed {
        figures = figures.child(
            text(format!(
                "{} {}",
                i18n::t(tr, k::GRADES_WHATIF_WITH),
                avg(tr, sub.with_added)
            ))
            .key(format!("grades/whatif/subject-with/{index}"))
            .font(ty::sized(m.meta_px, 650.0))
            .color(t.text_primary),
        );
    }
    col()
        .key(format!("grades/whatif/subject-row/{index}"))
        .role("listitem")
        .label(spoken)
        .w_full()
        .gap(2.0)
        .child(
            text(sub.subject.clone())
                .a11y_hidden()
                .font(ty::sized(m.meta_px, 600.0))
                .color(t.text_primary)
                .wrap(),
        )
        .child(figures)
}

// --- what do I need ------------------------------------------------------------------------------------

/// `8.0` for 80 tenths.
fn tenths_text(tr: &I18n, tenths: i32) -> String {
    number(tr, f64::from(tenths) / 10.0, 1)
}

/// The least average the next grades need, rounded up to a tenth so "at least" stays true.
fn ceil_tenth(x: f64) -> f64 {
    (x * 10.0 - 1e-9).ceil() / 10.0
}

/// The inverse's sentence for `need`.
pub fn need_text(tr: &I18n, need: Need, target_tenths: i32, count: u32) -> String {
    let target = tenths_text(tr, target_tenths);
    match need {
        Need::Met => i18n::fmt(tr, k::GRADES_WHATIF_MET, &[("target", &target)]),
        Need::Needed { exact, step } => i18n::count(
            tr,
            p::GRADES_WHATIF_NEED,
            u64::from(count),
            &[
                ("target", &target),
                ("exact", &number(tr, ceil_tenth(exact), 1)),
                ("step", &grade_text(&step.to_string())),
            ],
        ),
        Need::Unreachable => i18n::count(
            tr,
            p::GRADES_WHATIF_UNREACHABLE,
            u64::from(count),
            &[
                ("target", &target),
                ("top", &grade_text(&STEPS[STEPS.len() - 1].to_string())),
            ],
        ),
        Need::Invalid => i18n::t(tr, k::GRADES_WHATIF_INVALID),
    }
}

/// A `−` / `+` stepper button with a spoken name.
fn nudge(
    t: &Theme,
    key: &str,
    face: &str,
    spoken: String,
    apply: impl Fn(&mut GradeWhatIf) + 'static,
) -> El {
    button(t, key, face, ButtonKind::Ghost)
        .label(spoken)
        .border(1.0, t.border_subtle)
        .on_press(move |s: &mut App| apply(&mut s.grade_whatif))
}

fn inverse_card(s: &App, t: &Theme, m: &Metrics, current: &[Entry]) -> El {
    let tr = s.tr();
    let w = &s.grade_whatif;
    // `Need::Invalid` cannot come out of this call: the target is clamped to the 7-step scale,
    // `count` to 1..=MAX_COUNT and the weight is positive. The next grades belong to no subject
    // yet, so each counts like a C-level one.
    let need = grade_whatif::needed(
        current,
        f64::from(w.target_tenths) / 10.0,
        w.count,
        grade_whatif::WEIGHT_C,
    );
    let sentence = need_text(tr, need, w.target_tenths, w.count);
    let one = number(tr, 1.0, 0);
    let tenth = number(tr, 0.1, 1);
    let minus = "\u{2212}";

    let target = row()
        .gap(space::S2)
        .center_y()
        .flex_wrap()
        .child(nudge(
            t,
            "grades/whatif/target-down-1",
            &format!("{minus}{one}"),
            i18n::fmt(tr, k::GRADES_WHATIF_TARGET_LOWER, &[("step", &one)]),
            |w| w.nudge_target(-10),
        ))
        .child(nudge(
            t,
            "grades/whatif/target-down-tenth",
            &format!("{minus}{tenth}"),
            i18n::fmt(tr, k::GRADES_WHATIF_TARGET_LOWER, &[("step", &tenth)]),
            |w| w.nudge_target(-1),
        ))
        .child(
            text(tenths_text(tr, w.target_tenths))
                .key("grades/whatif/target")
                .dir(Direction::Ltr)
                .font(ty::tabular(ty::sized(m.stat_px, 700.0)))
                .color(t.text_primary),
        )
        .child(nudge(
            t,
            "grades/whatif/target-up-tenth",
            &format!("+{tenth}"),
            i18n::fmt(tr, k::GRADES_WHATIF_TARGET_RAISE, &[("step", &tenth)]),
            |w| w.nudge_target(1),
        ))
        .child(nudge(
            t,
            "grades/whatif/target-up-1",
            &format!("+{one}"),
            i18n::fmt(tr, k::GRADES_WHATIF_TARGET_RAISE, &[("step", &one)]),
            |w| w.nudge_target(10),
        ));
    let count = row()
        .gap(space::S2)
        .center_y()
        .child(nudge(
            t,
            "grades/whatif/count-down",
            minus,
            i18n::t(tr, k::GRADES_WHATIF_COUNT_LOWER),
            |w| w.nudge_count(-1),
        ))
        .child(
            text(w.count.to_string())
                .key("grades/whatif/count")
                .dir(Direction::Ltr)
                .font(ty::tabular(ty::sized(m.stat_px, 700.0)))
                .color(t.text_primary),
        )
        .child(nudge(
            t,
            "grades/whatif/count-up",
            "+",
            i18n::t(tr, k::GRADES_WHATIF_COUNT_RAISE),
            |w| w.nudge_count(1),
        ));

    surface(
        t,
        card()
            .key("grades/whatif/inverse")
            .role("group")
            .label(i18n::t(tr, k::GRADES_WHATIF_INVERSE_HEADING))
            .py(space::S4)
            .gap(space::S3)
            .child(
                text(i18n::t(tr, k::GRADES_WHATIF_INVERSE_HEADING))
                    .key("grades/whatif/inverse-heading")
                    .role("heading")
                    .level(3)
                    .font(ty::sized(m.meta_px + 1.0, 650.0))
                    .color(t.text_primary),
            )
            .child(
                text(i18n::t(tr, k::GRADES_WHATIF_INVERSE_INTRO))
                    .font(ty::sized(m.meta_px, 400.0))
                    .color(t.text_secondary)
                    .wrap(),
            )
            .child(label(t, m, i18n::t(tr, k::GRADES_WHATIF_TARGET_LABEL)))
            .child(target)
            .child(label(t, m, i18n::t(tr, k::GRADES_WHATIF_COUNT_LABEL)))
            .child(count)
            .child(
                text(sentence)
                    .key("grades/whatif/need")
                    .role("status")
                    .font(ty::sized(m.meta_px + 1.0, 600.0))
                    .color(t.text_primary)
                    .wrap(),
            )
            .child(row().child(muted_badge_sized(
                t,
                &i18n::t(tr, k::GRADES_WHATIF_ESTIMATE),
                m.chip_px,
            ))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use studica_core::model::{Grade, GradeKind};

    fn grade(subject: &str, label: &str) -> Grade {
        Grade {
            class_name: subject.to_owned(),
            subject: subject.to_owned(),
            grade_label: label.to_owned(),
            kind: GradeKind::Term,
            exam_type: None,
            given_at: None,
            comment: None,
            level: None,
        }
    }

    #[test]
    fn the_picker_subjects_follow_the_projection_s_normalisation() {
        let mut app = App::fixed_demo();
        app.grades = vec![
            grade("Dansk A", "10"),
            grade("dansk a", "7"),
            grade(" Matematik B ", "4"),
        ];
        // Case and surrounding space do not split a subject; the picker lists exactly the
        // projection's subjects, spelled as the projection spells them.
        assert_eq!(subjects(&app), ["Dansk A", "Matematik B"]);
        let rows = &grade_whatif::project(&current_entries(&app), &[]).subjects;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].subject, "Dansk A");
        // One standing grade per subject counts, as on the exam diploma.
        assert_eq!((rows[0].grades, rows[0].added), (1, 0));
        assert_eq!(rows[1].subject, "Matematik B");
    }

    #[test]
    fn the_delta_reads_off_the_figures_as_displayed() {
        let tr = i18n::translator();
        // 7.96 and 8.04 both show as 8.0: no change, not "Up 0.1" off the raw difference.
        assert_eq!(
            delta_text(&tr, Some(7.96), Some(8.04)),
            i18n::t(&tr, k::GRADES_WHATIF_SAME)
        );
        // 7.94 and 8.06 show as 7.9 and 8.1: up 0.2, not the raw 0.12 rounded to 0.1.
        assert_eq!(
            delta_text(&tr, Some(7.94), Some(8.06)),
            i18n::fmt(&tr, k::GRADES_WHATIF_UP, &[("value", &"0.2")])
        );
        // Odd input says no change rather than a made-up number.
        assert_eq!(
            delta_text(&tr, Some(f64::NAN), Some(1.0)),
            i18n::t(&tr, k::GRADES_WHATIF_SAME)
        );
        assert_eq!(
            delta_text(&tr, None, Some(8.0)),
            i18n::t(&tr, k::GRADES_WHATIF_SAME)
        );
    }

    #[test]
    fn the_need_rounds_up_to_a_tenth() {
        assert_eq!(ceil_tenth(9.5), 9.5);
        assert_eq!(ceil_tenth(9.51), 9.6);
        assert_eq!(ceil_tenth(7.0000000001), 7.0);
        assert_eq!(ceil_tenth(-1.2), -1.2);
    }

    #[test]
    fn the_chosen_subject_falls_back_to_the_first() {
        let names = vec!["Dansk A".to_owned(), "Kemi C".to_owned()];
        let mut w = GradeWhatIf::default();
        assert_eq!(chosen_subject(&w, &names).as_deref(), Some("Dansk A"));
        w.subject = Some("Kemi C".to_owned());
        assert_eq!(chosen_subject(&w, &names).as_deref(), Some("Kemi C"));
        w.subject = Some("Gone".to_owned());
        assert_eq!(chosen_subject(&w, &names).as_deref(), Some("Dansk A"));
        assert_eq!(chosen_subject(&w, &[]), None);
    }

    #[test]
    fn the_state_stays_within_bounds() {
        let mut w = GradeWhatIf::default();
        for _ in 0..500 {
            w.nudge_target(10);
            w.nudge_count(1);
        }
        assert_eq!((w.target_tenths, w.count), (120, GradeWhatIf::MAX_COUNT));
        for _ in 0..500 {
            w.nudge_target(-10);
            w.nudge_count(-1);
        }
        assert_eq!((w.target_tenths, w.count), (-30, 1));
        for _ in 0..40 {
            w.add("A".to_owned(), 7);
        }
        assert_eq!(w.added.len(), GradeWhatIf::MAX_ADDED);
        w.remove(99);
        w.remove(0);
        assert_eq!(w.added.len(), GradeWhatIf::MAX_ADDED - 1);
    }
}
