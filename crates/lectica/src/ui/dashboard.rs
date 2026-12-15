//! The Dashboard (DESIGN §6.0), the start view and key `1`: a fixed set of cards that answer
//! "where do I need to be, and is anything coming up?" at a glance. Customising it (the "Your
//! Space" grid of DESIGN §4) is v1.1+.
//!
//! * **Now and next**: the lesson running now and the next one, with time and room; a press
//!   opens the lesson's slide-over.
//! * **Rest of today**: today's later lessons, cancelled ones marked.
//! * **Upcoming deadlines**: the open hand-ins, soonest first (Microsoft account needed).
//! * **Recent changes**: the newest high-priority schedule changes.
//! * **Upcoming tests and exams**: from the Studica schedule.
//! * **Sync**: the last sync, the Studica session and the school Microsoft account.
//!
//! Every card's heading row ends in a link to its full view. Two columns on a wide window, one
//! on a narrow one and on the phone. The pure selection rules are unit tested below; all wording
//! comes from the message catalogs.

use super::absence;
use super::assignments::due_line;
use super::changes::describe;
use super::schedule::{Size, a11y_label, change_badges};
use super::theme::{Theme, radius, space, ty};
use super::widgets::{ButtonKind, Glyph, button_icon, dot, glyph, muted_badge_sized};
use crate::app::{App, MicrosoftStatus, Session, SyncStatus, View};
use crate::i18n::{self, I18n, k, p};
use crate::timeline::{self, Marks};
use jiff::civil::DateTime;
use rune::{Color, Direction, El, ScrollSpec, Tx, col, el, row, text};
use studica_core::model::{
    Assignment, AssignmentStatus, Lesson, Priority, ScheduleEvent, ScheduleSnapshot,
};

/// Rows a list card shows before "+N more".
const LIST_MAX: usize = 5;
/// Hand-ins the deadline card lists.
const DEADLINES_MAX: usize = 4;
/// Changes the change card lists.
const CHANGES_MAX: usize = 3;
/// Exams the exam card lists.
const EXAMS_MAX: usize = 3;
/// Below this content width the cards stack in one column.
const TWO_COLUMNS_MIN: f32 = 700.0;

// --- selection rules (pure) -----------------------------------------------------------------

/// Whether `lesson` counts as cancelled: by its status or by a change the poller saw.
fn cancelled(tr: &I18n, lesson: &Lesson, events: &[ScheduleEvent]) -> bool {
    lesson.is_cancelled() || Marks::for_lesson(tr, &lesson.id, events).cancelled
}

/// The lesson running at `now` and the next one to start after it (or after `now`), both
/// not cancelled. The next one may be on a later day of the synced window.
pub fn now_and_next(
    snapshot: &ScheduleSnapshot,
    now: DateTime,
    is_cancelled: impl Fn(&Lesson) -> bool,
) -> (Option<&Lesson>, Option<&Lesson>) {
    let mut lessons: Vec<&Lesson> = snapshot
        .lessons
        .iter()
        .filter(|l| !is_cancelled(l))
        .collect();
    lessons.sort_by_key(|l| (l.time.start, l.time.end));
    let current = lessons
        .iter()
        .copied()
        .find(|l| l.time.start <= now && now < l.time.end);
    let next = lessons
        .iter()
        .copied()
        .find(|l| l.time.start > now && current.is_none_or(|c| l.id != c.id));
    (current, next)
}

/// Today's lessons that have not ended, in time order, without those in `shown` (the Now and
/// next card). Cancelled lessons stay: the list says they are off.
pub fn rest_of_today<'a>(
    snapshot: &'a ScheduleSnapshot,
    now: DateTime,
    shown: &[&Lesson],
) -> Vec<&'a Lesson> {
    let mut today: Vec<&Lesson> = snapshot
        .lessons
        .iter()
        .filter(|l| l.time.date() == now.date() && l.time.end > now)
        .filter(|l| !shown.iter().any(|s| s.id == l.id))
        .collect();
    today.sort_by_key(|l| (l.time.start, l.time.end));
    today
}

/// Hand-ins not handed in yet, the soonest (and the overdue) first.
pub fn open_deadlines(assignments: &[Assignment]) -> Vec<&Assignment> {
    let mut open: Vec<&Assignment> = assignments
        .iter()
        .filter(|a| a.status == AssignmentStatus::NotHandedIn)
        .collect();
    open.sort_by(|a, b| a.due.cmp(&b.due).then_with(|| a.title.cmp(&b.title)));
    open
}

// --- metrics ----------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct Metrics {
    max_w: f32,
    pad_x: f32,
    /// The width of one card in the two-column grid; `None` stacks them.
    col_w: Option<f32>,
    title_px: f32,
    meta_px: f32,
    hero_px: f32,
    chip_px: f32,
}

impl Metrics {
    fn of(window: (f32, f32), sidebar_w: f32, phone: bool) -> Metrics {
        let size = Size::of(window.0, window.1);
        let (max_w, title_px, meta_px, hero_px, chip_px) = match size {
            Size::Regular => (1040.0, 14.0, 13.0, 22.0, 12.0),
            Size::Large => (1200.0, 16.0, 14.0, 26.0, 13.0),
            Size::Huge => (1440.0, 18.0, 16.0, 30.0, 14.0),
        };
        let pad_x = if phone {
            space::S4
        } else if size == Size::Regular {
            space::S6
        } else {
            space::S6 + space::S4
        };
        let content = (window.0 - sidebar_w - 2.0 * pad_x).min(max_w);
        let col_w =
            (!phone && content >= TWO_COLUMNS_MIN).then(|| ((content - space::S4) / 2.0).floor());
        Metrics {
            max_w,
            pad_x,
            col_w,
            title_px,
            meta_px,
            hero_px,
            chip_px,
        }
    }
}

// --- the page -----------------------------------------------------------------------------------

pub fn dashboard(s: &App, t: &Theme, window: (f32, f32), sidebar_w: f32, phone: bool) -> El {
    let tr = s.tr();
    let m = Metrics::of(window, sidebar_w, phone);
    let events = s.events();
    let is_cancelled = |l: &Lesson| cancelled(tr, l, &events);
    let (current, next) = now_and_next(&s.snapshot, s.now, is_cancelled);
    let shown: Vec<&Lesson> = current.into_iter().chain(next).collect();

    let lessons = lesson_card(s, t, &m, current, next, &events);
    let today = today_card(s, t, &m, &shown, &events);
    let deadlines = deadlines_card(s, t, &m);
    let changes = changes_card(s, t, &m);
    let exams = exams_card(s, t, &m);
    let sync = sync_card(s, t, &m);

    let mut page = col()
        .key("dashboard/page")
        .w_full()
        .grow(1.0)
        .max_w(m.max_w)
        .px(m.pad_x)
        .py(space::S4)
        .gap(space::S4);
    page = match m.col_w {
        // Two columns: what is happening today on the left, what is coming on the right.
        Some(w) => page.child(
            row()
                .key("dashboard/grid")
                .w_full()
                .gap(space::S4)
                .items_start()
                .child(
                    col()
                        .w(w)
                        .gap(space::S4)
                        .child(lessons)
                        .child(today)
                        .child(sync),
                )
                .child(
                    col()
                        .w(w)
                        .gap(space::S4)
                        .child(deadlines)
                        .child(changes)
                        .child(exams),
                ),
        ),
        // One column, in order of urgency.
        None => page
            .child(lessons)
            .child(today)
            .child(deadlines)
            .child(changes)
            .child(exams)
            .child(sync),
    };

    col()
        .key("dashboard")
        .role("region")
        .label(i18n::t(tr, k::VIEW_DASHBOARD))
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.bg_base)
        .scroll(ScrollSpec::default())
        .items_center()
        .child(page)
}

/// What a card's heading row shows: its key, glyph and title, and the view its link opens.
struct Head<'a> {
    key: &'a str,
    glyph: Glyph,
    title: String,
    view: View,
}

/// A card: a heading row (glyph, title, link to the full view) over `body`. The card is a group
/// named by its title.
fn card(s: &App, t: &Theme, m: &Metrics, head: Head<'_>, body: El) -> El {
    let Head {
        key,
        glyph: g,
        title,
        view,
    } = head;
    let tr = s.tr();
    let view_name = i18n::t(tr, view.title_key());
    let link_label = i18n::fmt(tr, k::DASHBOARD_OPEN, &[("view", &view_name)]);
    let link = row()
        .key(format!("{key}/open"))
        .role("link")
        .label(link_label)
        .focusable(true)
        .min_h(28.0)
        .px(space::S2)
        .gap(space::S1)
        .center_y()
        .radius(radius::MD)
        .hover_fill(t.bg_elevated)
        .press_fill(t.border_subtle)
        .on_press_tx(move |s: &mut App, tx: &mut Tx| {
            if view == View::Settings {
                s.open_settings();
            } else {
                s.set_view(view);
            }
            if view == View::Schedule {
                s.go_today();
            }
            tx.focus_when_shown(view.key(), false);
        })
        .child(
            text(view_name)
                .a11y_hidden()
                .font(ty::sized(m.meta_px, 600.0))
                .color(t.accent_primary),
        )
        .child(
            el().a11y_hidden()
                .child(glyph(Glyph::ChevronRight, 14.0, t.accent_primary)),
        );
    let heading = row()
        .w_full()
        .gap(space::S2)
        .center_y()
        .child(
            row()
                .size(28.0, 28.0)
                .min_w(28.0)
                .center()
                .radius(radius::MD)
                .fill(t.accent_primary.alpha(0.12))
                .a11y_hidden()
                .child(glyph(g, 15.0, t.accent_primary)),
        )
        .child(
            text(title.clone())
                .key(format!("{key}/heading"))
                .role("heading")
                .level(2)
                .font(ty::sized(m.title_px + 1.0, 650.0))
                .color(t.text_primary)
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
        )
        .child(link);
    col()
        .key(key)
        .role("group")
        .label(title)
        .w_full()
        .padding(space::S4)
        .gap(space::S3)
        .radius(radius::LG)
        .fill(t.bg_surface)
        .border(1.0, t.border_subtle)
        .child(heading)
        .child(body)
}

/// A short line saying a card has nothing to list.
fn quiet(t: &Theme, m: &Metrics, key: &str, message: String) -> El {
    text(message)
        .key(key)
        .font(ty::sized(m.meta_px, 400.0))
        .color(t.text_secondary)
        .wrap()
}

/// "+3 more" under a capped list.
fn more_line(tr: &I18n, t: &Theme, m: &Metrics, key: &str, hidden: usize) -> Option<El> {
    (hidden > 0).then(|| {
        text(i18n::count(tr, p::DASHBOARD_MORE, hidden as u64, &[]))
            .key(key)
            .font(ty::sized(m.meta_px, 500.0))
            .color(t.text_secondary)
    })
}

/// When a lesson is, relative to today: `Today 10:05–11:35`, `Tomorrow …`, or the date.
fn lesson_when(tr: &I18n, now: DateTime, lesson: &Lesson) -> String {
    let time = timeline::ltr(tr, timeline::clock_range(&lesson.time));
    let day = lesson.time.date();
    if day == now.date() {
        i18n::fmt(tr, k::STAMP_TODAY, &[("time", &time)])
    } else if now.date().tomorrow().ok() == Some(day) {
        i18n::fmt(tr, k::ASSIGNMENTS_STAMP_TOMORROW, &[("time", &time)])
    } else {
        i18n::fmt(
            tr,
            k::STAMP_DATE,
            &[
                ("weekday", &timeline::short_weekday(tr, day)),
                ("month", &timeline::short_month(tr, day)),
                ("day", &day.day()),
                ("time", &time),
            ],
        )
    }
}

// --- now and next ---------------------------------------------------------------------------------

fn lesson_card(
    s: &App,
    t: &Theme,
    m: &Metrics,
    current: Option<&Lesson>,
    next: Option<&Lesson>,
    events: &[ScheduleEvent],
) -> El {
    let tr = s.tr();
    let mut body = col().w_full().gap(space::S3);
    if let Some(lesson) = current {
        body = body.child(hero_lesson(s, t, m, lesson, events, true));
    }
    if let Some(lesson) = next {
        body = body.child(hero_lesson(s, t, m, lesson, events, false));
    }
    if current.is_none() && next.is_none() {
        body = body.child(quiet(
            t,
            m,
            "dashboard/next/none",
            i18n::t(tr, k::DASHBOARD_NO_LESSONS),
        ));
    }
    card(
        s,
        t,
        m,
        Head {
            key: "dashboard/next",
            glyph: Glyph::Clock,
            title: i18n::t(tr, k::DASHBOARD_LESSON_HEADING),
            view: View::Schedule,
        },
        body,
    )
}

/// The current or next lesson, large: eyebrow (Now / Next), subject, time and room, the change
/// badges. A press opens its slide-over.
fn hero_lesson(
    s: &App,
    t: &Theme,
    m: &Metrics,
    lesson: &Lesson,
    events: &[ScheduleEvent],
    now: bool,
) -> El {
    let tr = s.tr();
    let marks = Marks::for_lesson(tr, &lesson.id, events);
    let eyebrow = if now {
        i18n::fmt(
            tr,
            k::DASHBOARD_NOW_UNTIL,
            &[("time", &timeline::clock(lesson.time.end))],
        )
    } else {
        i18n::t(tr, k::DASHBOARD_NEXT)
    };
    let when = lesson_when(tr, s.now, lesson);
    let rooms = timeline::rooms(&lesson.rooms);
    let mut meta = vec![when];
    if !rooms.is_empty() {
        meta.push(i18n::fmt(tr, k::DASHBOARD_ROOM, &[("rooms", &rooms)]));
    }
    let teachers = timeline::teachers(&lesson.teachers);
    if !teachers.is_empty() {
        meta.push(teachers);
    }
    let label = format!("{eyebrow}. {}", a11y_label(s, lesson, &marks, false));
    let mut badges = row().gap(space::S2).flex_wrap().a11y_hidden();
    for (badge, _) in change_badges(tr, t, &marks, false, true, m.chip_px) {
        badges = badges.child(badge);
    }
    let id = lesson.id.clone();
    row()
        .key(format!("lesson/{}", lesson.id.0))
        .role("button")
        .label(label)
        .focusable(true)
        .w_full()
        .gap(space::S3)
        .padding(space::S3)
        .radius(radius::MD)
        .fill(if now {
            t.accent_primary.alpha(0.10)
        } else {
            t.bg_elevated
        })
        .border(
            1.0,
            if now {
                t.accent_primary.alpha(0.45)
            } else {
                t.border_subtle
            },
        )
        .hover_fill(t.bg_elevated.mix(t.border_subtle, 0.5))
        .press_fill(t.border_subtle)
        .on_press(move |s: &mut App| s.select(id.clone()))
        .child(
            el().w(4.0)
                .h_full()
                .min_h(48.0)
                .radius(2.0)
                .fill(t.subject_hue(&lesson.subject))
                .a11y_hidden(),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(space::S1)
                .a11y_hidden()
                .child(
                    text(eyebrow)
                        .font(ty::sized(m.meta_px - 1.0, 650.0))
                        .color(if now {
                            t.accent_primary
                        } else {
                            t.text_secondary
                        }),
                )
                .child(
                    text(lesson.subject.clone())
                        .font(ty::sized(m.hero_px, 700.0))
                        .color(t.text_primary)
                        .wrap(),
                )
                .child(
                    text(meta.join(" · "))
                        .font(ty::sized(m.meta_px + 1.0, 500.0))
                        .color(t.text_primary.mix(t.text_secondary, 0.4))
                        .wrap(),
                )
                .child(badges),
        )
}

// --- rest of today ----------------------------------------------------------------------------

fn today_card(s: &App, t: &Theme, m: &Metrics, shown: &[&Lesson], events: &[ScheduleEvent]) -> El {
    let tr = s.tr();
    let lessons = rest_of_today(&s.snapshot, s.now, shown);
    let body = if lessons.is_empty() {
        quiet(
            t,
            m,
            "dashboard/today/none",
            i18n::t(tr, k::DASHBOARD_TODAY_NONE),
        )
    } else {
        let mut list = col()
            .key("dashboard/today/list")
            .role("list")
            .w_full()
            .gap(space::S1);
        for lesson in lessons.iter().take(LIST_MAX) {
            list = list.child(today_row(s, t, m, lesson, events));
        }
        list.children(more_line(
            tr,
            t,
            m,
            "dashboard/today/more",
            lessons.len().saturating_sub(LIST_MAX),
        ))
    };
    card(
        s,
        t,
        m,
        Head {
            key: "dashboard/today",
            glyph: Glyph::Calendar,
            title: i18n::t(tr, k::DASHBOARD_TODAY_HEADING),
            view: View::Schedule,
        },
        body,
    )
}

fn today_row(s: &App, t: &Theme, m: &Metrics, lesson: &Lesson, events: &[ScheduleEvent]) -> El {
    let tr = s.tr();
    let marks = Marks::for_lesson(tr, &lesson.id, events);
    let off = lesson.is_cancelled() || marks.cancelled;
    let ink = if off {
        t.text_secondary
    } else {
        t.text_primary
    };
    let mut line = row()
        .w_full()
        .gap(space::S3)
        .center_y()
        .a11y_hidden()
        .child(
            // Times read left to right in every language (DESIGN §2a).
            text(timeline::clock_range(&lesson.time))
                .dir(Direction::Ltr)
                .font(ty::tabular(ty::sized(m.meta_px, 600.0)))
                .color(ink)
                .min_w(88.0),
        )
        .child(dot(8.0, t.subject_hue(&lesson.subject)));
    // The subject gets the row's whole width and the room and change marks go on a muted line
    // under it, like the deadlines below: side by side, a long room ("CAR-C304-stort lokale")
    // squeezed a long subject ("SOP - info om mundtlig eksamen") down to a word per line.
    let mut meta = row().w_full().min_w(0.0).gap(space::S2).center_y().wrap();
    let rooms = timeline::rooms(&lesson.rooms);
    let has_rooms = !rooms.is_empty();
    if has_rooms {
        meta = meta.child(
            text(rooms)
                .font(ty::sized(m.meta_px, 500.0))
                .color(t.text_secondary)
                .min_w(0.0)
                .shrink()
                .truncate(),
        );
    }
    let badges = change_badges(tr, t, &marks, off, false, m.chip_px);
    let has_badges = !badges.is_empty();
    for (badge, _) in badges {
        meta = meta.child(badge);
    }
    let mut what = col().grow(1.0).min_w(0.0).gap(2.0).child(
        text(lesson.subject.clone())
            .font(ty::sized(m.meta_px + 1.0, 600.0))
            .color(ink)
            .w_full()
            .wrap()
            .max_lines(2),
    );
    if has_rooms || has_badges {
        what = what.child(meta);
    }
    line = line.child(what);
    let id = lesson.id.clone();
    col().role("listitem").w_full().child(
        row()
            .key(format!("lesson/{}", lesson.id.0))
            .role("button")
            .label(a11y_label(s, lesson, &marks, off))
            .focusable(true)
            .w_full()
            .min_h(32.0)
            .px(space::S2)
            .center_y()
            .radius(radius::MD)
            .hover_fill(t.bg_elevated)
            .press_fill(t.border_subtle)
            .on_press(move |s: &mut App| s.select(id.clone()))
            .child(line),
    )
}

// --- deadlines ----------------------------------------------------------------------------------

fn deadlines_card(s: &App, t: &Theme, m: &Metrics) -> El {
    let tr = s.tr();
    let open = open_deadlines(&s.assignments);
    let body = if s.assignments.is_empty() && s.microsoft != MicrosoftStatus::SignedIn {
        // Hand-ins come from the school Microsoft account; the link opens the view that
        // connects it.
        quiet(
            t,
            m,
            "dashboard/deadlines/connect",
            i18n::t(tr, k::DASHBOARD_DEADLINES_CONNECT),
        )
    } else if open.is_empty() {
        quiet(
            t,
            m,
            "dashboard/deadlines/none",
            i18n::t(tr, k::DASHBOARD_DEADLINES_NONE),
        )
    } else {
        let mut list = col()
            .key("dashboard/deadlines/list")
            .role("list")
            .w_full()
            .gap(space::S1);
        for assignment in open.iter().take(DEADLINES_MAX) {
            list = list.child(deadline_row(s, t, m, assignment));
        }
        list.children(more_line(
            tr,
            t,
            m,
            "dashboard/deadlines/more",
            open.len().saturating_sub(DEADLINES_MAX),
        ))
    };
    card(
        s,
        t,
        m,
        Head {
            key: "dashboard/deadlines",
            glyph: Glyph::CheckSquare,
            title: i18n::t(tr, k::DASHBOARD_DEADLINES_HEADING),
            view: View::Assignments,
        },
        body,
    )
}

fn deadline_row(s: &App, t: &Theme, m: &Metrics, assignment: &Assignment) -> El {
    let tr = s.tr();
    let overdue = assignment.due < s.now;
    let today = !overdue && assignment.due.date() == s.now.date();
    let due = due_line(tr, s.now, Some(assignment.due));
    let due_ink = if overdue {
        t.status_cancelled_text
    } else if today {
        t.status_changed_text
    } else {
        t.text_secondary
    };
    let label = i18n::fmt(
        tr,
        k::DASHBOARD_DEADLINE_A11Y,
        &[
            ("title", &assignment.title),
            ("class", &assignment.class_name),
            ("when", &timeline::speakable(tr, &due)),
        ],
    );
    let key = format!("assignment/{}", assignment.id.0);
    col().role("listitem").w_full().child(
        row()
            .key(format!("dashboard/deadline/{}", assignment.id.0))
            .role("button")
            .label(label)
            .focusable(true)
            .w_full()
            .min_h(32.0)
            .px(space::S2)
            .py(space::S1)
            .gap(space::S3)
            .center_y()
            .radius(radius::MD)
            .hover_fill(t.bg_elevated)
            .press_fill(t.border_subtle)
            // Opens the hand-in in the Assignments view, focused.
            .on_press_tx(move |s: &mut App, tx: &mut Tx| {
                s.set_view(View::Assignments);
                s.hide_done = false;
                tx.scroll_into_view(key.clone());
                tx.focus_when_shown(key.clone(), true);
            })
            .child(dot(8.0, t.subject_hue(&assignment.class_name)).a11y_hidden())
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .a11y_hidden()
                    .child(
                        text(assignment.title.clone())
                            .font(ty::sized(m.meta_px + 1.0, 600.0))
                            .color(t.text_primary)
                            .wrap(),
                    )
                    // Class, then the due date tinted by urgency; they wrap apart when tight.
                    .child(
                        row()
                            .gap(space::S2)
                            .flex_wrap()
                            .child(
                                text(assignment.class_name.clone())
                                    .font(ty::sized(m.meta_px - 1.0, 500.0))
                                    .color(t.text_secondary),
                            )
                            .child(
                                text(due)
                                    .font(ty::sized(m.meta_px - 1.0, 650.0))
                                    .color(due_ink),
                            ),
                    ),
            ),
    )
}

// --- changes ------------------------------------------------------------------------------------

fn changes_card(s: &App, t: &Theme, m: &Metrics) -> El {
    let tr = s.tr();
    let recent: Vec<_> = s
        .changes
        .iter()
        .filter(|c| c.event.priority() == Priority::High)
        .collect();
    let body = if recent.is_empty() {
        quiet(
            t,
            m,
            "dashboard/changes/none",
            i18n::t(tr, k::DASHBOARD_CHANGES_NONE),
        )
    } else {
        let mut list = col()
            .key("dashboard/changes/list")
            .role("list")
            .w_full()
            .gap(space::S2);
        for (index, entry) in recent.iter().take(CHANGES_MAX).enumerate() {
            let d = describe(tr, t, &entry.event);
            let lesson = entry.event.lesson();
            let unseen = !entry.seen;
            let mut label = format!("{}, {}. {}", lesson.subject, d.title, d.spoken);
            if unseen {
                label = format!("{label}. {}", i18n::t(tr, k::DASHBOARD_UNSEEN));
            }
            let mut line = row()
                .key(format!("dashboard/change/{index}"))
                .role("listitem")
                .label(label)
                .w_full()
                .gap(space::S3)
                .center_y()
                .child(
                    row()
                        .size(24.0, 24.0)
                        .min_w(24.0)
                        .center()
                        .radius(radius::MD)
                        .fill(d.color.alpha(0.16))
                        .a11y_hidden()
                        .child(glyph(d.glyph, 13.0, d.ink)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .a11y_hidden()
                        .child(
                            text(format!("{} · {}", lesson.subject, d.title))
                                .font(ty::sized(m.meta_px + 1.0, 600.0))
                                .color(t.text_primary)
                                .wrap(),
                        )
                        .child(
                            text(d.detail)
                                .font(ty::sized(m.meta_px - 1.0, 500.0))
                                .color(t.text_secondary)
                                .wrap(),
                        ),
                );
            if unseen {
                line = line.child(dot(7.0, t.status_changed).a11y_hidden());
            }
            list = list.child(line);
        }
        list.children(more_line(
            tr,
            t,
            m,
            "dashboard/changes/more",
            recent.len().saturating_sub(CHANGES_MAX),
        ))
    };
    card(
        s,
        t,
        m,
        Head {
            key: "dashboard/changes",
            glyph: Glyph::Swap,
            title: i18n::t(tr, k::DASHBOARD_CHANGES_HEADING),
            view: View::Changes,
        },
        body,
    )
}

// --- exams ----------------------------------------------------------------------------------------

fn exams_card(s: &App, t: &Theme, m: &Metrics) -> El {
    let tr = s.tr();
    let exams = absence::upcoming(&s.snapshot.exams, s.now);
    let body = if exams.is_empty() {
        quiet(
            t,
            m,
            "dashboard/exams/none",
            i18n::t(tr, k::DASHBOARD_EXAMS_NONE),
        )
    } else {
        let mut list = col()
            .key("dashboard/exams/list")
            .role("list")
            .w_full()
            .gap(space::S2);
        for exam in exams.iter().take(EXAMS_MAX) {
            let (subject, kind) = absence::exam_heading(tr, exam);
            let form = absence::exam_form_label(tr, exam);
            let next = absence::next_slot(exam, s.now);
            let when = next.map(|slot| absence::slot_text(tr, slot));
            let relative = next.map(|slot| absence::relative_text(tr, s.now, slot));
            let mut spoken = vec![subject.clone()];
            spoken.extend(kind.clone());
            spoken.extend(form.clone());
            spoken.extend(when.iter().map(|w| timeline::speakable(tr, w)));
            spoken.extend(relative.clone());
            let mut badges = row().gap(space::S1).flex_wrap();
            for label in kind.iter().chain(form.iter()) {
                badges = badges.child(muted_badge_sized(t, label, m.chip_px - 1.0));
            }
            list = list.child(
                row()
                    .key(format!("dashboard/exam/{}", exam.id.0))
                    .role("listitem")
                    .label(spoken.join(". "))
                    .w_full()
                    .gap(space::S3)
                    .center_y()
                    .child(dot(8.0, t.subject_hue(&subject)).a11y_hidden())
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .a11y_hidden()
                            .child(
                                row()
                                    .gap(space::S2)
                                    .center_y()
                                    .flex_wrap()
                                    .child(
                                        text(subject)
                                            .font(ty::sized(m.meta_px + 1.0, 600.0))
                                            .color(t.text_primary),
                                    )
                                    .child(badges),
                            )
                            .children(when.map(|w| {
                                text(w)
                                    .font(ty::sized(m.meta_px - 1.0, 500.0))
                                    .color(t.text_secondary)
                                    .wrap()
                            })),
                    )
                    .children(relative.map(|r| {
                        text(r)
                            .a11y_hidden()
                            .font(ty::sized(m.meta_px, 650.0))
                            .color(t.status_changed_text)
                    })),
            );
        }
        list.children(more_line(
            tr,
            t,
            m,
            "dashboard/exams/more",
            exams.len().saturating_sub(EXAMS_MAX),
        ))
    };
    card(
        s,
        t,
        m,
        Head {
            key: "dashboard/exams",
            glyph: Glyph::ClipboardList,
            title: i18n::t(tr, k::ABSENCE_EXAMS_HEADING),
            view: View::Grades,
        },
        body,
    )
}

// --- sync -----------------------------------------------------------------------------------------

/// One line of the sync card: a glyph in its colour and the words.
fn status_line(t: &Theme, m: &Metrics, key: &str, g: Glyph, ink: Color, words: String) -> El {
    row()
        .key(key)
        .w_full()
        .gap(space::S2)
        .center_y()
        .child(el().a11y_hidden().child(glyph(g, 14.0, ink)))
        .child(
            text(words)
                .font(ty::sized(m.meta_px, 500.0))
                .color(t.text_primary)
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
        )
}

fn sync_card(s: &App, t: &Theme, m: &Metrics) -> El {
    let tr = s.tr();
    let synced = match s.last_sync {
        Some(at) => i18n::fmt(tr, k::SYNC_SYNCED, &[("time", &timeline::clock(at))]),
        None => i18n::t(tr, k::SYNC_NEVER),
    };
    let (sync_glyph, sync_ink, sync_words) = match s.sync_status {
        SyncStatus::Syncing => (
            Glyph::Refresh,
            t.accent_primary,
            i18n::t(tr, k::SYNC_SYNCING),
        ),
        SyncStatus::Failed | SyncStatus::Paused => (
            Glyph::Alert,
            t.status_changed_text,
            match &s.last_error {
                Some(error) => format!("{synced}. {error}"),
                None => synced,
            },
        ),
        SyncStatus::Idle => (Glyph::CheckCircle, t.status_added_text, synced),
    };
    let (session_glyph, session_ink, session_words) = match s.session {
        Session::Active => (
            Glyph::User,
            t.text_secondary,
            i18n::t(tr, k::DASHBOARD_SESSION_ACTIVE),
        ),
        Session::Expired => (
            Glyph::Alert,
            t.status_changed_text,
            i18n::t(tr, k::SESSION_A11Y_EXPIRED),
        ),
        Session::SignedOut => (
            Glyph::Alert,
            t.status_changed_text,
            i18n::t(tr, k::SESSION_A11Y_SIGNED_OUT),
        ),
    };
    let (ms_glyph, ms_ink, ms_key) = match &s.microsoft {
        MicrosoftStatus::SignedIn => (
            Glyph::CheckCircle,
            t.status_added_text,
            k::DASHBOARD_MS_CONNECTED,
        ),
        MicrosoftStatus::AwaitingCode { .. } => {
            (Glyph::Lock, t.text_secondary, k::DASHBOARD_MS_PENDING)
        }
        MicrosoftStatus::SignedOut if s.microsoft_expired => {
            (Glyph::Alert, t.status_changed_text, k::DASHBOARD_MS_EXPIRED)
        }
        MicrosoftStatus::SignedOut => (Glyph::Info, t.text_secondary, k::DASHBOARD_MS_DISCONNECTED),
    };
    let body = col()
        .w_full()
        .gap(space::S2)
        .child(status_line(
            t,
            m,
            "dashboard/sync/state",
            sync_glyph,
            sync_ink,
            sync_words,
        ))
        .child(status_line(
            t,
            m,
            "dashboard/sync/session",
            session_glyph,
            session_ink,
            session_words,
        ))
        .child(status_line(
            t,
            m,
            "dashboard/sync/microsoft",
            ms_glyph,
            ms_ink,
            i18n::t(tr, ms_key),
        ))
        .child(
            row().pt(space::S1).child(
                button_icon(
                    t,
                    "dashboard/sync/now",
                    &i18n::t(tr, k::PHONE_SYNC),
                    ButtonKind::Ghost,
                    Glyph::Refresh,
                )
                .border(1.0, t.border_subtle)
                .on_press(|s: &mut App| s.request_sync()),
            ),
        );
    card(
        s,
        t,
        m,
        Head {
            key: "dashboard/sync",
            glyph: Glyph::Refresh,
            title: i18n::t(tr, k::DASHBOARD_SYNC_HEADING),
            view: View::Settings,
        },
        body,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;
    use jiff::civil::datetime;
    use studica_core::model::{AssignmentId, LessonId, LessonStatus, TimeRange};

    fn lesson(id: &str, day: i8, from: (i8, i8), to: (i8, i8)) -> Lesson {
        Lesson {
            id: LessonId(id.to_owned()),
            subject: format!("Fag {id}"),
            time: TimeRange::new(
                datetime(2026, 12, day, from.0, from.1, 0, 0),
                datetime(2026, 12, day, to.0, to.1, 0, 0),
            ),
            rooms: Vec::new(),
            teachers: Vec::new(),
            status: LessonStatus::Normal,
            note: None,
            has_homework: false,
        }
    }

    fn snapshot(lessons: Vec<Lesson>) -> ScheduleSnapshot {
        let mut snap = demo::build(demo::fixed_monday(), demo::fixed_now()).snapshot;
        snap.lessons = lessons;
        snap
    }

    #[test]
    fn now_is_the_running_lesson_and_next_the_one_after_it() {
        let snap = snapshot(vec![
            lesson("a", 9, (8, 0), (9, 30)),
            lesson("b", 9, (10, 0), (11, 30)),
            lesson("c", 10, (8, 0), (9, 30)),
        ]);
        let ids = |(now, next): (Option<&Lesson>, Option<&Lesson>)| {
            (now.map(|l| l.id.0.clone()), next.map(|l| l.id.0.clone()))
        };
        let at = |h, m| datetime(2026, 12, 9, h, m, 0, 0);
        assert_eq!(
            ids(now_and_next(&snap, at(8, 30), |_| false)),
            (Some("a".into()), Some("b".into()))
        );
        assert_eq!(
            ids(now_and_next(&snap, at(9, 45), |_| false)),
            (None, Some("b".into())),
            "between lessons only the next"
        );
        assert_eq!(
            ids(now_and_next(&snap, at(12, 0), |_| false)),
            (None, Some("c".into())),
            "after the last lesson, the next school day's first"
        );
        assert_eq!(
            ids(now_and_next(&snap, at(8, 30), |l| l.id.0 == "b")),
            (Some("a".into()), Some("c".into())),
            "a cancelled lesson is never next"
        );
        assert_eq!(
            ids(now_and_next(
                &snap,
                datetime(2026, 12, 11, 8, 0, 0, 0),
                |_| false
            )),
            (None, None)
        );
    }

    #[test]
    fn rest_of_today_leaves_out_ended_and_shown_lessons() {
        let snap = snapshot(vec![
            lesson("a", 9, (8, 0), (9, 30)),
            lesson("b", 9, (10, 0), (11, 30)),
            lesson("c", 9, (12, 0), (13, 30)),
            lesson("d", 10, (8, 0), (9, 30)),
        ]);
        let now = datetime(2026, 12, 9, 9, 45, 0, 0);
        let b = snap.lessons[1].clone();
        let rest: Vec<&str> = rest_of_today(&snap, now, &[&b])
            .iter()
            .map(|l| l.id.0.as_str())
            .collect();
        assert_eq!(rest, ["c"]);
    }

    #[test]
    fn open_deadlines_are_soonest_first_without_finished_work() {
        let hand_in = |id: &str, day: i8, status| Assignment {
            id: AssignmentId(id.to_owned()),
            class_name: "Matematik A".to_owned(),
            title: format!("Opgave {id}"),
            due: datetime(2026, 12, day, 12, 0, 0, 0),
            status,
            grade: None,
            attachments: Vec::new(),
        };
        let list = vec![
            hand_in("late", 14, AssignmentStatus::NotHandedIn),
            hand_in("done", 8, AssignmentStatus::HandedIn),
            hand_in("overdue", 7, AssignmentStatus::NotHandedIn),
            hand_in("soon", 10, AssignmentStatus::NotHandedIn),
        ];
        let titles: Vec<&str> = open_deadlines(&list)
            .iter()
            .map(|a| a.title.as_str())
            .collect();
        assert_eq!(titles, ["Opgave overdue", "Opgave soon", "Opgave late"]);
    }
}
