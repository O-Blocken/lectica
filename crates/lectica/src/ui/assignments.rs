//! The Assignments and Homework views (DESIGN §6.3): two separate lists, hand-ins under
//! Assignments and homework (mostly reading for a lesson) under Homework, never mixed. Each is
//! grouped by urgency (overdue, due today, this week, upcoming, earlier, done) and sorted by the
//! actual due date inside each group. Homework whose lesson has passed is Earlier, not Overdue:
//! it was reading for that lesson, and few students tick it off, so it would otherwise pile up
//! as red alarms all year. Each row says the class, the title, the due date (absolute and
//! relative, localized), the status and whether the item has attachments. A switch hides
//! finished work.
//!
//! The list is one roving group: a single Tab stop, arrows move between rows. A homework entry
//! linked to a lesson opens that lesson's slide-over. When nothing can be shown the view explains
//! why (not connected, session expired, sign-in pending, nothing due, everything hidden) and
//! offers the next step. All wording comes from the message catalogs.

use super::schedule::Size;
use super::theme::{Theme, radius, space, ty};
use super::widgets::{
    ButtonKind, Glyph, badge_sized, button, dot, glyph, linked_text, muted_badge_sized,
};
use crate::app::{App, MicrosoftStatus};
use crate::i18n::{self, I18n, k, p};
use crate::timeline;
use jiff::civil::{Date, DateTime};
use rune::{Align, El, ScrollSpec, col, el, row, text};
use studica_core::model::{Assignment, AssignmentStatus, Homework, LessonId};

/// How many items the Earlier and Done groups list before "Show N earlier".
pub const DONE_CAP: usize = 8;

/// Which list a view shows: the Assignments view lists hand-ins, the Homework view homework.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    HandIns,
    Homework,
}

impl Kind {
    /// The first part of the view's element keys (`assignments/list`, `homework-view/list`),
    /// apart from the row keys (`assignment/{id}`, `homework/{id}`) so an id cannot collide.
    pub fn prefix(self) -> &'static str {
        match self {
            Kind::HandIns => "assignments",
            Kind::Homework => "homework-view",
        }
    }

    fn title_key(self) -> i18n::Key {
        match self {
            Kind::HandIns => k::VIEW_ASSIGNMENTS,
            Kind::Homework => k::VIEW_HOMEWORK,
        }
    }

    /// Whether there is anything of this kind at all (before hiding finished work).
    fn any(self, s: &App) -> bool {
        match self {
            Kind::HandIns => !s.assignments.is_empty(),
            Kind::Homework => !s.homework.is_empty(),
        }
    }
}

/// Urgency groups, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Overdue,
    DueToday,
    ThisWeek,
    Upcoming,
    /// Homework for lessons that have passed, not ticked off.
    Earlier,
    Done,
}

impl Group {
    pub const ALL: [Group; 6] = [
        Group::Overdue,
        Group::DueToday,
        Group::ThisWeek,
        Group::Upcoming,
        Group::Earlier,
        Group::Done,
    ];

    /// Listed newest first and capped at [`DONE_CAP`] behind a "Show N earlier" button.
    fn looks_back(self) -> bool {
        matches!(self, Group::Earlier | Group::Done)
    }

    fn key(self) -> &'static str {
        match self {
            Group::Overdue => "overdue",
            Group::DueToday => "today",
            Group::ThisWeek => "week",
            Group::Upcoming => "upcoming",
            Group::Earlier => "earlier",
            Group::Done => "done",
        }
    }

    fn title(self, tr: &I18n) -> String {
        i18n::t(
            tr,
            match self {
                Group::Overdue => k::ASSIGNMENTS_OVERDUE,
                Group::DueToday => k::ASSIGNMENTS_DUE_TODAY,
                Group::ThisWeek => k::ASSIGNMENTS_THIS_WEEK,
                Group::Upcoming => k::ASSIGNMENTS_UPCOMING,
                Group::Earlier => k::ASSIGNMENTS_EARLIER,
                Group::Done => k::ASSIGNMENTS_DONE,
            },
        )
    }
}

/// One entry of the list: a hand-in or a homework item.
#[derive(Debug, Clone, Copy)]
pub enum Work<'a> {
    HandIn(&'a Assignment),
    Homework(&'a Homework),
}

impl Work<'_> {
    pub fn due(&self) -> Option<DateTime> {
        match self {
            Work::HandIn(a) => Some(a.due),
            Work::Homework(h) => h.due,
        }
    }

    /// Finished from the student's side: handed in, late, graded, or marked done.
    pub fn is_done(&self) -> bool {
        match self {
            Work::HandIn(a) => a.status != AssignmentStatus::NotHandedIn,
            Work::Homework(h) => h.completed,
        }
    }

    /// The element key of the row.
    pub fn key(&self) -> String {
        match self {
            Work::HandIn(a) => format!("assignment/{}", a.id.0),
            Work::Homework(h) => format!("homework/{}", h.id.0),
        }
    }

    fn class_name(&self) -> &str {
        match self {
            Work::HandIn(a) => &a.class_name,
            Work::Homework(h) => &h.class_name,
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Work::HandIn(a) => &a.title,
            Work::Homework(h) => &h.text,
        }
    }

    fn has_attachments(&self) -> bool {
        match self {
            Work::HandIn(a) => a.has_attachments(),
            Work::Homework(h) => !h.attachments.is_empty(),
        }
    }

    fn lesson(&self) -> Option<&LessonId> {
        match self {
            Work::HandIn(_) => None,
            Work::Homework(h) => h.lesson_id.as_ref(),
        }
    }

    /// The group this work is in at `now`: [`group_of`], except that homework past its lesson
    /// is [`Group::Earlier`] rather than overdue.
    pub fn group(&self, now: DateTime) -> Group {
        match group_of(self.is_done(), self.due(), now) {
            Group::Overdue if matches!(self, Work::Homework(_)) => Group::Earlier,
            group => group,
        }
    }

    fn matches(&self, kind: Kind) -> bool {
        matches!(
            (kind, self),
            (Kind::HandIns, Work::HandIn(_)) | (Kind::Homework, Work::Homework(_))
        )
    }
}

/// The group a piece of work belongs to at `now`. Finished work is Done; otherwise the due
/// moment decides: already past is Overdue, later today is Due today, up to Sunday is This week,
/// the rest (and work with no due date) is Upcoming.
pub fn group_of(done: bool, due: Option<DateTime>, now: DateTime) -> Group {
    if done {
        return Group::Done;
    }
    let Some(due) = due else {
        return Group::Upcoming;
    };
    if due < now {
        Group::Overdue
    } else if due.date() == now.date() {
        Group::DueToday
    } else if due.date() <= timeline::add_days(timeline::week_start(now.date()), 6) {
        Group::ThisWeek
    } else {
        Group::Upcoming
    }
}

/// Every item of `kind` (hand-ins or homework), grouped and sorted: ascending by due date inside
/// the open groups (no due date last), newest first inside Earlier and Done. Empty groups are left out, and
/// so is Done when `hide_done`.
pub fn grouped<'a>(
    assignments: &'a [Assignment],
    homework: &'a [Homework],
    now: DateTime,
    kind: Kind,
    hide_done: bool,
) -> Vec<(Group, Vec<Work<'a>>)> {
    let mut all: Vec<(Group, Work<'a>)> = assignments
        .iter()
        .map(Work::HandIn)
        .chain(homework.iter().map(Work::Homework))
        .filter(|w| w.matches(kind))
        .map(|w| (w.group(now), w))
        .filter(|(g, _)| !(hide_done && *g == Group::Done))
        .collect();
    all.sort_by(|(ga, a), (gb, b)| {
        ga.cmp(gb).then_with(|| {
            let by_due = match (a.due(), b.due()) {
                (Some(x), Some(y)) if ga.looks_back() => y.cmp(&x),
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            };
            by_due
                .then_with(|| a.class_name().cmp(b.class_name()))
                .then_with(|| a.title().cmp(b.title()))
        })
    });
    Group::ALL
        .into_iter()
        .filter_map(|g| {
            let items: Vec<Work<'a>> = all
                .iter()
                .filter(|(group, _)| *group == g)
                .map(|(_, w)| *w)
                .collect();
            (!items.is_empty()).then_some((g, items))
        })
        .collect()
}

/// Why the list is empty, which decides the explanation and its button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Empty {
    /// No Microsoft session was ever set up.
    Connect,
    /// The session ran out.
    Expired,
    /// A sign-in code is waiting.
    Pending,
    /// Connected, and genuinely nothing to do.
    Nothing,
    /// There is work, but all of it is done and finished work is hidden.
    Filtered,
}

/// The empty state for the `kind` list showing `visible` rows, or `None` when there is a list
/// to show.
pub fn empty_state(s: &App, kind: Kind, visible: usize) -> Option<Empty> {
    if visible > 0 {
        return None;
    }
    if !kind.any(s) {
        return Some(match &s.microsoft {
            MicrosoftStatus::AwaitingCode { .. } => Empty::Pending,
            MicrosoftStatus::SignedIn => Empty::Nothing,
            MicrosoftStatus::SignedOut if s.microsoft_expired => Empty::Expired,
            MicrosoftStatus::SignedOut => Empty::Connect,
        });
    }
    Some(Empty::Filtered)
}

/// Days from `from` to `to` (negative when `to` is earlier).
fn days_until(from: Date, to: Date) -> i32 {
    from.until(to).map_or(0, |span| span.get_days())
}

/// The due moment as `(when, relative)`: today, tomorrow and yesterday say a day word and the
/// time (no relative part); other days give the date and time plus "in 5 days" / "3 days ago".
pub fn due_parts(tr: &I18n, now: DateTime, due: DateTime) -> (String, Option<String>) {
    let time = timeline::clock(due);
    match days_until(now.date(), due.date()) {
        0 => (i18n::fmt(tr, k::STAMP_TODAY, &[("time", &time)]), None),
        1 => (
            i18n::fmt(tr, k::ASSIGNMENTS_STAMP_TOMORROW, &[("time", &time)]),
            None,
        ),
        -1 => (i18n::fmt(tr, k::STAMP_YESTERDAY, &[("time", &time)]), None),
        n => {
            let day = due.date();
            let when = i18n::fmt(
                tr,
                k::STAMP_DATE,
                &[
                    ("weekday", &timeline::short_weekday(tr, day)),
                    ("month", &timeline::short_month(tr, day)),
                    ("day", &day.day()),
                    ("time", &time),
                ],
            );
            let days = u64::from(n.unsigned_abs());
            let relative = if n > 0 {
                i18n::count(tr, p::ASSIGNMENTS_IN_DAYS, days, &[])
            } else {
                i18n::count(tr, p::ASSIGNMENTS_DAYS_AGO, days, &[])
            };
            (when, Some(relative))
        }
    }
}

/// The due line on one line: "Fri Dec 11, 12:00 · in 2 days".
/// The title a work row shows, and whether it is the placeholder: homework whose text is blank
/// (Teams allows that) reads "No description" instead of leaving an empty first line.
fn shown_title(tr: &I18n, work: &Work<'_>) -> (String, bool) {
    let title = work.title().trim();
    if title.is_empty() {
        (i18n::t(tr, k::HOMEWORK_NO_TEXT), true)
    } else {
        (title.to_owned(), false)
    }
}

pub fn due_line(tr: &I18n, now: DateTime, due: Option<DateTime>) -> String {
    let Some(due) = due else {
        return i18n::t(tr, k::ASSIGNMENTS_NO_DUE);
    };
    match due_parts(tr, now, due) {
        (when, Some(relative)) => i18n::fmt(
            tr,
            k::ASSIGNMENTS_DUE_WHEN,
            &[("when", &when), ("relative", &relative)],
        ),
        (when, None) => when,
    }
}

/// The status of a piece of work in words (`label`) plus how its chip looks.
struct Status {
    label: String,
    look: Look,
}

#[derive(Clone, Copy)]
enum Look {
    /// Needs doing, not urgent.
    Muted,
    /// Needs doing and the deadline passed.
    Alarm,
    Good,
    Warn,
    Graded,
}

fn status_of(tr: &I18n, work: &Work<'_>, overdue: bool) -> Status {
    let open_look = if overdue { Look::Alarm } else { Look::Muted };
    match work {
        Work::HandIn(a) => match a.status {
            AssignmentStatus::NotHandedIn => Status {
                label: i18n::t(tr, k::ASSIGNMENTS_STATUS_NOT_HANDED_IN),
                look: open_look,
            },
            AssignmentStatus::HandedIn => Status {
                label: i18n::t(tr, k::ASSIGNMENTS_STATUS_HANDED_IN),
                look: Look::Good,
            },
            AssignmentStatus::Late => Status {
                label: i18n::t(tr, k::ASSIGNMENTS_STATUS_LATE),
                look: Look::Warn,
            },
            AssignmentStatus::Graded => Status {
                label: match a.grade {
                    Some(grade) => {
                        i18n::fmt(tr, k::ASSIGNMENTS_STATUS_GRADED_GRADE, &[("grade", &grade)])
                    }
                    None => i18n::t(tr, k::ASSIGNMENTS_STATUS_GRADED),
                },
                look: Look::Graded,
            },
        },
        Work::Homework(h) if h.completed => Status {
            label: i18n::t(tr, k::ASSIGNMENTS_STATUS_DONE),
            look: Look::Good,
        },
        Work::Homework(_) => Status {
            label: i18n::t(tr, k::ASSIGNMENTS_STATUS_TODO),
            look: open_look,
        },
    }
}

fn chip(t: &Theme, status: &Status, px: f32) -> El {
    match status.look {
        Look::Muted => muted_badge_sized(t, &status.label, px),
        Look::Alarm => badge_sized(
            &status.label,
            t.status_cancelled,
            t.status_cancelled_text,
            px,
        ),
        Look::Good => badge_sized(&status.label, t.status_added, t.status_added_text, px),
        Look::Warn => badge_sized(&status.label, t.status_changed, t.status_changed_text, px),
        Look::Graded => badge_sized(&status.label, t.accent_primary, t.text_primary, px),
    }
}

/// Every size the view lays out with, from the window class and the room left for the list.
#[derive(Debug, Clone, Copy)]
struct Metrics {
    max_w: f32,
    pad_x: f32,
    gap: f32,
    title_px: f32,
    meta_px: f32,
    chip_px: f32,
    tile: f32,
    glyph: f32,
    row_py: f32,
    due_w: f32,
    status_w: f32,
    /// The list is too narrow for columns: due and status stack under the title.
    narrow: bool,
}

impl Metrics {
    fn of(window: (f32, f32), sidebar_w: f32) -> Metrics {
        let size = Size::of(window.0, window.1);
        let (max_w, title_px, meta_px, chip_px, tile, due_w, status_w, row_py) = match size {
            Size::Regular => (900.0, 14.0, 13.0, 12.0, 32.0, 168.0, 148.0, 12.0),
            Size::Large => (1040.0, 16.0, 14.0, 13.0, 36.0, 196.0, 164.0, 14.0),
            Size::Huge => (1240.0, 18.0, 16.0, 14.0, 40.0, 232.0, 184.0, 16.0),
        };
        let pad_x = if size == Size::Regular {
            space::S6
        } else {
            space::S6 + space::S4
        };
        let content = (window.0 - sidebar_w - 2.0 * pad_x).min(max_w);
        Metrics {
            max_w,
            pad_x,
            gap: space::S3,
            title_px,
            meta_px,
            chip_px,
            tile,
            glyph: (tile * 0.5).round(),
            row_py,
            due_w,
            status_w,
            narrow: content < 680.0,
        }
    }
}

/// The Assignments (`Kind::HandIns`) or Homework (`Kind::Homework`) view.
pub fn assignments(s: &App, t: &Theme, window: (f32, f32), sidebar_w: f32, kind: Kind) -> El {
    let tr = s.tr();
    let m = Metrics::of(window, sidebar_w);
    let groups = grouped(&s.assignments, &s.homework, s.now, kind, s.hide_done);
    let visible: usize = groups.iter().map(|(_, items)| items.len()).sum();
    let prefix = kind.prefix();

    let mut page = col()
        .key(format!("{prefix}/page"))
        .w_full()
        .grow(1.0)
        .max_w(m.max_w)
        .px(m.pad_x)
        .py(space::S4)
        .gap(space::S4);

    if kind.any(s) {
        page = page.child(toolbar(s, t, &m, kind));
        if s.microsoft_expired && s.microsoft == MicrosoftStatus::SignedOut {
            page = page.child(expired_banner(tr, t, kind));
        }
    }
    page = match empty_state(s, kind, visible) {
        Some(empty) => page.child(empty_view(s, t, empty, kind)),
        None => page.child(list(s, t, &m, &groups, kind)),
    };

    col()
        .key(prefix)
        .role("region")
        .label(i18n::t(tr, kind.title_key()))
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.bg_base)
        .scroll(ScrollSpec::default())
        .items_center()
        .child(page)
}

/// The hide-done switch (the only control: each view lists one kind of work).
fn toolbar(s: &App, t: &Theme, m: &Metrics, kind: Kind) -> El {
    let tr = s.tr();
    let prefix = kind.prefix();
    let on = s.hide_done;
    let box_edge = if on {
        t.accent_primary
    } else {
        t.text_secondary
    };
    let hide = row()
        .key(format!("{prefix}/hide-done"))
        .role("switch")
        .label(i18n::t(tr, k::ASSIGNMENTS_HIDE_DONE_LABEL))
        .checked(on)
        .focusable(true)
        .h(28.0)
        .px(space::S3)
        .center_y()
        .gap(space::S2)
        .radius(radius::MD)
        .border(
            1.0,
            if on {
                t.accent_primary
            } else {
                t.border_subtle
            },
        )
        .fill(if on {
            t.accent_primary.alpha(0.12)
        } else {
            rune::Color::TRANSPARENT
        })
        .hover_fill(t.bg_elevated)
        .press_fill(t.border_subtle)
        .on_press(|s: &mut App| s.hide_done = !s.hide_done)
        .child(
            row()
                .size(16.0, 16.0)
                .center()
                .radius(radius::SM)
                .border(1.0, box_edge)
                .fill(if on {
                    t.accent_solid
                } else {
                    rune::Color::TRANSPARENT
                })
                .a11y_hidden()
                .children(on.then(|| glyph(Glyph::Check, 12.0, t.on_accent))),
        )
        .child(
            text(i18n::t(tr, k::ASSIGNMENTS_HIDE_DONE))
                .a11y_hidden()
                .font(ty::sized(m.meta_px, 600.0))
                .color(t.text_primary),
        );

    row()
        .key(format!("{prefix}/toolbar"))
        .w_full()
        .gap(space::S3)
        .center_y()
        .justify_end()
        .flex_wrap()
        .child(hide)
}

fn expired_banner(tr: &I18n, t: &Theme, kind: Kind) -> El {
    let prefix = kind.prefix();
    row()
        .key(format!("{prefix}/expired-banner"))
        .w_full()
        .gap(space::S3)
        .center_y()
        .px(space::S4)
        .py(space::S3)
        .radius(radius::LG - 2.0)
        .fill(t.bg_surface.mix(t.status_changed, 0.1))
        .border(1.0, t.status_changed.alpha(0.4))
        .child(
            el().a11y_hidden()
                .child(glyph(Glyph::Alert, 16.0, t.status_changed_text)),
        )
        .child(
            text(i18n::t(tr, k::ASSIGNMENTS_EXPIRED_BANNER))
                .font(ty::sm(500.0))
                .color(t.text_primary)
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            button(
                t,
                &format!("{prefix}/reconnect"),
                &i18n::t(tr, k::ASSIGNMENTS_RECONNECT_BUTTON),
                ButtonKind::Ghost,
            )
            .border(1.0, t.border_subtle)
            .on_press(|s: &mut App| s.connect_microsoft()),
        )
}

fn list(s: &App, t: &Theme, m: &Metrics, groups: &[(Group, Vec<Work<'_>>)], kind: Kind) -> El {
    let tr = s.tr();
    let prefix = kind.prefix();
    let mut list = col()
        .key(format!("{prefix}/list"))
        .role("group")
        .label(i18n::t(
            tr,
            match kind {
                Kind::HandIns => k::ASSIGNMENTS_LIST_LABEL,
                Kind::Homework => k::HOMEWORK_LIST_LABEL,
            },
        ))
        // One Tab stop; the arrows rove between the rows, across the group boundaries.
        .focus_group()
        .w_full()
        .gap(space::S4);
    let mut first = true;
    for (group, items) in groups {
        let expanded = match group {
            Group::Earlier => s.assignments_earlier_expanded,
            _ => s.assignments_done_expanded,
        };
        let hidden = if group.looks_back() && !expanded {
            items.len().saturating_sub(DONE_CAP)
        } else {
            0
        };
        let mut rows = col()
            .key(format!("{prefix}/rows/{}", group.key()))
            .role("list")
            .label(group.title(tr))
            .w_full()
            .gap(space::S2);
        for work in items.iter().take(items.len() - hidden) {
            rows = rows.child(work_row(s, t, m, *work, *group, std::mem::take(&mut first)));
        }
        let mut section = col()
            .key(format!("{prefix}/group/{}", group.key()))
            .w_full()
            .gap(space::S2)
            .child(group_heading(tr, t, m, *group, items.len(), prefix))
            .child(rows);
        if group.looks_back() && items.len() > DONE_CAP {
            let label = if expanded {
                i18n::t(tr, k::ASSIGNMENTS_SHOW_FEWER)
            } else {
                i18n::count(tr, p::ASSIGNMENTS_SHOW_EARLIER, hidden as u64, &[])
            };
            let (more, toggle): (&str, fn(&mut App)) = match group {
                Group::Earlier => ("earlier-more", |s: &mut App| {
                    s.assignments_earlier_expanded = !s.assignments_earlier_expanded;
                }),
                _ => ("done-more", |s: &mut App| {
                    s.assignments_done_expanded = !s.assignments_done_expanded;
                }),
            };
            section = section.child(
                row().key(format!("{prefix}/{more}-row")).child(
                    button(t, &format!("{prefix}/{more}"), &label, ButtonKind::Ghost)
                        .border(1.0, t.border_subtle)
                        .on_press(toggle),
                ),
            );
        }
        list = list.child(section);
    }
    list
}

fn group_heading(
    tr: &I18n,
    t: &Theme,
    m: &Metrics,
    group: Group,
    count: usize,
    prefix: &str,
) -> El {
    let ink = match group {
        Group::Overdue => t.status_cancelled_text,
        Group::DueToday => t.status_changed_text,
        _ => t.text_secondary,
    };
    row()
        .key(format!("{prefix}/head/{}", group.key()))
        .gap(space::S2)
        .center_y()
        .px(space::S1)
        .child(
            text(group.title(tr))
                .key(format!("{prefix}/heading/{}", group.key()))
                .role("heading")
                .level(2)
                .font(ty::sized(m.meta_px, 650.0))
                .color(ink),
        )
        .child(
            text(count.to_string())
                .a11y_hidden()
                .font(ty::sized(m.meta_px - 1.0, 500.0))
                .color(t.text_secondary),
        )
}

fn work_row(s: &App, t: &Theme, m: &Metrics, work: Work<'_>, group: Group, first: bool) -> El {
    let tr = s.tr();
    let overdue = group == Group::Overdue;
    let done = group == Group::Done;
    let status = status_of(tr, &work, overdue);
    let (kind_key, kind_glyph, kind_color) = match work {
        Work::HandIn(_) => (
            k::ASSIGNMENTS_KIND_HAND_IN,
            Glyph::CheckSquare,
            t.accent_primary,
        ),
        Work::Homework(_) => (k::ASSIGNMENTS_KIND_HOMEWORK, Glyph::Book, t.homework),
    };
    let kind = i18n::t(tr, kind_key);
    let attachments = work.has_attachments();
    let due_text = due_line(tr, s.now, work.due());
    let linked = work
        .lesson()
        .filter(|id| s.snapshot.lessons.iter().any(|l| &l.id == *id))
        .cloned();

    let (title, untitled) = shown_title(tr, &work);
    // Web addresses in a homework text are links. Links take focus, so a title that has any stays
    // in the accessibility tree and speaks for itself; otherwise the row's label carries it.
    let has_links = matches!(work, Work::Homework(_)) && !crate::links::find(&title).is_empty();

    // The row in words, for assistive technology: kind and title, class, due, status, extras.
    let mut spoken = vec![
        if has_links {
            kind.clone()
        } else {
            format!("{kind}: {title}")
        },
        work.class_name().to_owned(),
        match work.due() {
            Some(_) => i18n::fmt(
                tr,
                k::ASSIGNMENTS_A11Y_DUE,
                &[("when", &timeline::speakable(tr, &due_text))],
            ),
            None => i18n::t(tr, k::ASSIGNMENTS_NO_DUE),
        },
        status.label.clone(),
    ];
    if attachments {
        spoken.push(i18n::t(tr, k::ASSIGNMENTS_A11Y_ATTACHMENTS));
    }
    if linked.is_some() {
        spoken.push(i18n::t(tr, k::ASSIGNMENTS_A11Y_OPENS_LESSON));
    }

    let tile = row()
        .size(m.tile, m.tile)
        .min_w(m.tile)
        .center()
        .radius(radius::LG - 2.0)
        .fill(kind_color.alpha(0.16))
        .a11y_hidden()
        .child(glyph(kind_glyph, m.glyph, kind_color));

    let class = row()
        .gap(space::S2)
        .center_y()
        .a11y_hidden()
        .child(dot(8.0, t.subject_hue(work.class_name())))
        .child(
            text(work.class_name().to_owned())
                .font(ty::sized(m.meta_px, 500.0))
                .color(t.text_secondary),
        );
    // Homework titles are the whole homework text: a few lines here, the rest in the detail. A
    // pasted link has no spaces to wrap at, so it breaks anywhere instead of leaving the card.
    let title = if has_links {
        linked_text(t, title)
    } else {
        text(title).a11y_hidden()
    };
    let title = title
        .font(ty::sized(
            m.title_px,
            if done || untitled { 500.0 } else { 650.0 },
        ))
        .color(if done || untitled {
            t.text_secondary
        } else {
            t.text_primary
        })
        .wrap_anywhere()
        .max_lines(3);

    // Overdue and due-today dates are tinted so the urgency reads before the words do.
    let due_ink = match group {
        Group::Overdue => t.status_cancelled_text,
        Group::DueToday => t.status_changed_text,
        _ => t.text_secondary,
    };
    let clip = el()
        .size(16.0, 16.0)
        .min_w(16.0)
        .a11y_hidden()
        .children(attachments.then(|| glyph(Glyph::Paperclip, 16.0, t.text_secondary)));

    let mut body = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::S1)
        .child(title)
        .child(class);
    let mut trailing = None;
    if m.narrow {
        // Narrow lists stack the date and the status under the title.
        body = body.child(
            row()
                .a11y_hidden()
                .gap(space::S2)
                .center_y()
                .flex_wrap()
                .child(
                    text(due_text)
                        .font(ty::sized(m.meta_px, 500.0))
                        .color(due_ink)
                        .wrap(),
                )
                .child(row().child(chip(t, &status, m.chip_px)))
                .child(clip),
        );
    } else {
        let (when, relative) = match work.due() {
            Some(due) => due_parts(tr, s.now, due),
            None => (i18n::t(tr, k::ASSIGNMENTS_NO_DUE), None),
        };
        let mut due_col = col().w(m.due_w).min_w(m.due_w).gap(2.0).child(
            text(when)
                .font(ty::tabular(ty::sized(m.meta_px, 500.0)))
                .color(t.text_primary)
                .wrap(),
        );
        if let Some(relative) = relative {
            due_col = due_col.child(
                text(relative)
                    .font(ty::sized(m.meta_px - 1.0, 500.0))
                    .color(due_ink)
                    .wrap(),
            );
        }
        trailing = Some(
            row()
                .a11y_hidden()
                .gap(space::S3)
                .center_y()
                .child(due_col)
                .child(
                    row()
                        .w(m.status_w)
                        .min_w(m.status_w)
                        .justify_end()
                        .child(chip(t, &status, m.chip_px)),
                )
                .child(clip),
        );
    }

    let mut card = row()
        .key(work.key())
        .role(if linked.is_some() {
            "button"
        } else {
            "listitem"
        })
        .label(spoken.join(". "))
        .focusable(true)
        .focus_selected(first)
        .w_full()
        .gap(m.gap)
        .px(space::S4)
        .py(m.row_py)
        .center_y()
        .radius(radius::LG - 2.0)
        .fill(t.bg_surface)
        .border(1.0, t.border_subtle)
        .hover_fill(t.bg_elevated)
        .press_fill(t.border_subtle)
        .child(tile)
        .child(body);
    if let Some(trailing) = trailing {
        card = card.child(trailing);
    }
    if let Some(id) = linked {
        card = card.on_press(move |s: &mut App| s.select(id.clone()));
    }
    // A thin accent bar on the rows that need attention.
    match group {
        Group::Overdue => card.child(accent_bar(t.status_cancelled)),
        Group::DueToday => card.child(accent_bar(t.status_changed)),
        _ => card,
    }
}

fn accent_bar(color: rune::Color) -> El {
    el().pin(Some(0.0), Some(10.0), None, Some(10.0))
        .w(3.0)
        .radius(1.5)
        .fill(color)
}

/// Icon, title, body, optional hint and optional button (label and key) of an empty state.
struct EmptyText {
    glyph: Glyph,
    title: String,
    body: String,
    hint: Option<String>,
    action: Option<(String, &'static str)>,
}

fn empty_text(tr: &I18n, empty: Empty, kind: Kind) -> EmptyText {
    let connect_hint = || Some(i18n::t(tr, k::ASSIGNMENTS_CONNECT_HINT));
    match empty {
        Empty::Connect => EmptyText {
            glyph: Glyph::CheckSquare,
            title: i18n::t(tr, k::ASSIGNMENTS_CONNECT_TITLE),
            body: i18n::t(tr, k::ASSIGNMENTS_CONNECT_BODY),
            hint: connect_hint(),
            action: Some((i18n::t(tr, k::ASSIGNMENTS_CONNECT_BUTTON), "connect")),
        },
        Empty::Expired => EmptyText {
            glyph: Glyph::Alert,
            title: i18n::t(tr, k::ASSIGNMENTS_EXPIRED_TITLE),
            body: i18n::t(tr, k::ASSIGNMENTS_EXPIRED_BODY),
            hint: connect_hint(),
            action: Some((i18n::t(tr, k::ASSIGNMENTS_RECONNECT_BUTTON), "connect")),
        },
        Empty::Pending => EmptyText {
            glyph: Glyph::Lock,
            title: i18n::t(tr, k::ASSIGNMENTS_PENDING_TITLE),
            body: i18n::t(tr, k::ASSIGNMENTS_PENDING_BODY),
            hint: None,
            action: Some((i18n::t(tr, k::ASSIGNMENTS_PENDING_BUTTON), "connect")),
        },
        Empty::Nothing => EmptyText {
            glyph: Glyph::CheckCircle,
            title: i18n::t(
                tr,
                match kind {
                    Kind::HandIns => k::ASSIGNMENTS_NOTHING_TITLE,
                    Kind::Homework => k::HOMEWORK_NOTHING_TITLE,
                },
            ),
            body: i18n::t(
                tr,
                match kind {
                    Kind::HandIns => k::ASSIGNMENTS_NOTHING_BODY,
                    Kind::Homework => k::HOMEWORK_NOTHING_BODY,
                },
            ),
            hint: None,
            action: None,
        },
        Empty::Filtered => EmptyText {
            glyph: Glyph::CheckSquare,
            title: i18n::t(tr, k::ASSIGNMENTS_FILTERED_TITLE),
            body: i18n::t(tr, k::ASSIGNMENTS_FILTERED_BODY),
            hint: None,
            action: Some((i18n::t(tr, k::ASSIGNMENTS_SHOW_ALL), "show-all")),
        },
    }
}

fn empty_view(s: &App, t: &Theme, empty: Empty, kind: Kind) -> El {
    let text_of = empty_text(s.tr(), empty, kind);
    let prefix = kind.prefix();
    let mut card = col()
        .key(format!("{prefix}/empty"))
        .w_full()
        .max_w(520.0)
        .items_center()
        .gap(space::S3)
        .py(space::S6)
        .child(
            row()
                .size(64.0, 64.0)
                .center()
                .radius(radius::LG + 6.0)
                .fill(t.bg_surface)
                .border(1.0, t.border_subtle)
                .a11y_hidden()
                .child(glyph(text_of.glyph, 28.0, t.text_secondary)),
        )
        .child(
            text(text_of.title)
                .key(format!("{prefix}/empty-title"))
                .role("heading")
                .level(2)
                .font(ty::lg(650.0))
                .color(t.text_primary)
                .align(Align::Center)
                .w_full()
                .wrap()
                .mt(space::S2),
        )
        .child(
            text(text_of.body)
                .font(ty::base(400.0))
                .color(t.text_secondary)
                .align(Align::Center)
                .w_full()
                .wrap(),
        );
    if let Some((label, key)) = text_of.action {
        let primary =
            button(t, &format!("{prefix}/{key}"), &label, ButtonKind::Primary).mt(space::S2);
        card = card.child(match empty {
            Empty::Filtered => primary.on_press(|s: &mut App| s.hide_done = false),
            Empty::Pending => primary.on_press(|s: &mut App| s.show_microsoft_code()),
            _ => primary.on_press(|s: &mut App| s.connect_microsoft()),
        });
    }
    if let Some(hint) = text_of.hint {
        card = card.child(
            text(hint)
                .font(ty::sm(400.0))
                .color(t.text_secondary.alpha(0.85))
                .align(Align::Center)
                .w_full()
                .wrap()
                .mt(space::S1),
        );
    }
    // Vertically centred in the room below the toolbar.
    col().w_full().grow(1.0).min_h(320.0).center().child(card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;
    use jiff::civil::datetime;
    use studica_core::model::{AssignmentId, HomeworkId};

    fn now() -> DateTime {
        datetime(2026, 12, 9, 10, 20, 0, 0)
    }

    fn at(day: i8, h: i8, m: i8) -> DateTime {
        datetime(2026, 12, day, h, m, 0, 0)
    }

    fn hand_in(id: &str, due: DateTime, status: AssignmentStatus) -> Assignment {
        Assignment {
            id: AssignmentId(id.to_owned()),
            class_name: "Matematik A".to_owned(),
            title: format!("Aflevering {id}"),
            due,
            status,
            grade: None,
            attachments: Vec::new(),
        }
    }

    fn homework(id: &str, due: Option<DateTime>, completed: bool) -> Homework {
        Homework {
            id: HomeworkId(id.to_owned()),
            class_name: "Fysik B".to_owned(),
            text: format!("Lektie {id}"),
            completed,
            lesson_id: None,
            due,
            attachments: Vec::new(),
        }
    }

    #[test]
    fn groups_follow_the_due_moment() {
        let n = now();
        // Wednesday 10:20: Monday and 10:05 today are overdue, 14:00 today is due today,
        // Friday and Sunday are this week, the next Monday on is upcoming, no date is upcoming.
        assert_eq!(group_of(false, Some(at(7, 16, 0)), n), Group::Overdue);
        assert_eq!(group_of(false, Some(at(9, 10, 5)), n), Group::Overdue);
        assert_eq!(group_of(false, Some(at(9, 14, 0)), n), Group::DueToday);
        assert_eq!(group_of(false, Some(at(11, 12, 0)), n), Group::ThisWeek);
        assert_eq!(group_of(false, Some(at(13, 23, 59)), n), Group::ThisWeek);
        assert_eq!(group_of(false, Some(at(14, 8, 0)), n), Group::Upcoming);
        assert_eq!(group_of(false, None, n), Group::Upcoming);
        // Finished work is Done whatever its date.
        assert_eq!(group_of(true, Some(at(7, 16, 0)), n), Group::Done);
        assert_eq!(group_of(true, None, n), Group::Done);
    }

    #[test]
    fn homework_past_its_lesson_is_earlier_not_overdue() {
        let assignments = vec![hand_in("late", at(7, 16, 0), AssignmentStatus::NotHandedIn)];
        let homework = vec![
            homework("aug", Some(datetime(2026, 8, 20, 8, 0, 0, 0)), false),
            homework("mon", Some(at(7, 8, 0)), false),
            homework("this-morning", Some(at(9, 8, 0)), false),
            homework("later", Some(at(9, 12, 0)), false),
        ];
        let groups = |kind| -> Vec<(Group, Vec<String>)> {
            grouped(&assignments, &homework, now(), kind, false)
                .into_iter()
                .map(|(g, items)| (g, items.iter().map(|w| w.title().to_owned()).collect()))
                .collect()
        };
        // A hand-in not handed in on time is still overdue.
        assert_eq!(
            groups(Kind::HandIns),
            [(Group::Overdue, vec!["Aflevering late".to_owned()])]
        );
        // Homework for a lesson that has passed, even this morning, is Earlier, newest first.
        assert_eq!(
            groups(Kind::Homework),
            [
                (Group::DueToday, vec!["Lektie later".to_owned()]),
                (
                    Group::Earlier,
                    vec![
                        "Lektie this-morning".to_owned(),
                        "Lektie mon".to_owned(),
                        "Lektie aug".to_owned()
                    ]
                ),
            ]
        );
    }

    #[test]
    fn each_list_is_sorted_by_actual_due_date_and_never_mixes_kinds() {
        let assignments = vec![
            hand_in("late-fri", at(11, 12, 0), AssignmentStatus::NotHandedIn),
            hand_in("early-fri", at(11, 8, 0), AssignmentStatus::NotHandedIn),
        ];
        let homework = vec![
            homework("thu", Some(at(10, 13, 55)), false),
            homework("none", None, false),
        ];
        let titles = |kind: Kind, group: Group| -> Vec<String> {
            grouped(&assignments, &homework, now(), kind, false)
                .iter()
                .find(|(g, _)| *g == group)
                .map(|(_, items)| items.iter().map(|w| w.title().to_owned()).collect())
                .unwrap_or_default()
        };
        assert_eq!(
            titles(Kind::HandIns, Group::ThisWeek),
            ["Aflevering early-fri", "Aflevering late-fri"],
            "hand-ins by date, without homework"
        );
        assert_eq!(
            titles(Kind::Homework, Group::ThisWeek),
            ["Lektie thu"],
            "homework without hand-ins"
        );
        assert_eq!(
            titles(Kind::Homework, Group::Upcoming),
            ["Lektie none"],
            "no due date lands in Upcoming"
        );
    }

    #[test]
    fn done_is_newest_first_and_hide_done_applies() {
        let assignments = vec![
            hand_in("old", at(1, 12, 0), AssignmentStatus::Graded),
            hand_in("new", at(4, 12, 0), AssignmentStatus::HandedIn),
            hand_in("todo", at(12, 12, 0), AssignmentStatus::NotHandedIn),
        ];
        let homework = vec![homework("h", Some(at(3, 8, 0)), true)];
        let all = grouped(&assignments, &homework, now(), Kind::HandIns, false);
        let done: Vec<&str> = all
            .iter()
            .filter(|(g, _)| *g == Group::Done)
            .flat_map(|(_, items)| items.iter().map(Work::title))
            .collect();
        assert_eq!(done, ["Aflevering new", "Aflevering old"]);
        let count =
            |groups: &[(Group, Vec<Work<'_>>)]| groups.iter().map(|(_, i)| i.len()).sum::<usize>();
        assert_eq!(
            count(&grouped(
                &assignments,
                &homework,
                now(),
                Kind::HandIns,
                false
            )),
            3
        );
        assert_eq!(
            count(&grouped(
                &assignments,
                &homework,
                now(),
                Kind::Homework,
                false
            )),
            1
        );
        let open = grouped(&assignments, &homework, now(), Kind::HandIns, true);
        assert!(open.iter().all(|(g, _)| *g != Group::Done));
        assert_eq!(count(&open), 1);
    }

    #[test]
    fn the_demo_work_fills_the_groups_of_both_lists() {
        let work = demo::work(demo::fixed_monday(), now());
        let seen = |kind| -> Vec<Group> {
            grouped(&work.assignments, &work.homework, now(), kind, false)
                .iter()
                .map(|(g, _)| *g)
                .collect()
        };
        // Homework fills every group but Overdue (past homework is Earlier); the demo has no
        // hand-in due later this week, and hand-ins are never Earlier.
        assert_eq!(
            seen(Kind::Homework),
            [
                Group::DueToday,
                Group::ThisWeek,
                Group::Upcoming,
                Group::Earlier,
                Group::Done
            ]
        );
        assert_eq!(
            seen(Kind::HandIns),
            [
                Group::Overdue,
                Group::DueToday,
                Group::Upcoming,
                Group::Done
            ]
        );
    }

    #[test]
    fn due_dates_read_in_both_languages() {
        let n = now();
        let en = i18n::translator();
        let da = i18n::translator();
        da.set_locale(da.find_locale("da").unwrap_or(0));
        assert_eq!(
            due_parts(&en, n, at(11, 12, 0)),
            ("Fri Dec 11, 12:00".to_owned(), Some("in 2 days".to_owned()))
        );
        assert_eq!(
            due_parts(&da, n, at(11, 12, 0)),
            (
                "fre. 11. dec., 12:00".to_owned(),
                Some("om 2 dage".to_owned())
            )
        );
        assert_eq!(
            due_parts(&en, n, at(4, 12, 0)).1.as_deref(),
            Some("5 days ago")
        );
        assert_eq!(
            due_parts(&da, n, at(4, 12, 0)).1.as_deref(),
            Some("for 5 dage siden")
        );
        assert_eq!(
            due_parts(&en, n, at(9, 14, 0)),
            ("Today 14:00".to_owned(), None)
        );
        assert_eq!(
            due_parts(&en, n, at(10, 8, 15)),
            ("Tomorrow 08:15".to_owned(), None)
        );
        assert_eq!(
            due_parts(&da, n, at(10, 8, 15)),
            ("i morgen 08:15".to_owned(), None)
        );
        assert_eq!(due_parts(&en, n, at(8, 23, 59)).0, "Yesterday 23:59");
        assert_eq!(due_parts(&da, n, at(8, 23, 59)).0, "i går 23:59");
    }
}
