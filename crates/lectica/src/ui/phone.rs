//! Phone layout (Android only): a bottom tab bar instead of the sidebar, and the schedule as an
//! agenda (one card per lesson, in time order) instead of the hour grid.
//!
//! It is used only when [`App::phone`] is set, which the Android build does and the desktop
//! never does, and only while the window is phone-sized ([`active`]): a tablet, or a phone in a
//! large landscape window, keeps the regular layout. Phone scenes set the flag to render it
//! headless.

use super::schedule::{a11y_label, change_badges, day_label, look, unavailable_banner};
use super::shell::nav_glyph;
use super::theme::{Theme, radius, space, ty};
use super::widgets::{Glyph, dot, glyph};
use crate::app::{App, Mode, Session, View};
use crate::backend::WindowState;
use crate::i18n::{self, k, p};
use crate::timeline::{self, Marks};
use jiff::civil::Date;
use rune::tok::TextStyle;
use rune::{
    Align, Color, Current, Direction, Drag, El, Haptic, Phase, ScrollSpec, Tx, col, el, row, text,
};
use studica_core::model::{Lesson, ScheduleEvent};

/// A window whose shorter side is below this (layout points) is a phone, in either orientation.
/// Android's own phone/tablet line is a smallest width of 600 dp.
pub const PHONE_SHORT_SIDE: f32 = 600.0;
/// Height of the bottom tab bar, above the system navigation bar's inset.
pub const TAB_BAR_H: f32 = 64.0;
/// Width of the agenda's time column.
const TIME_W: f32 = 50.0;

/// Whether to lay the app out for a phone: only where the phone layout is allowed (Android) and
/// the window is phone-sized.
pub fn active(s: &App, win: (f32, f32)) -> bool {
    s.phone && win.0.min(win.1) < PHONE_SHORT_SIDE
}

// --- tab bar -------------------------------------------------------------------------------

/// The views with a tab of their own: the first four in sidebar order. The rest (and Settings)
/// sit in the More sheet, so every view stays one or two taps away.
pub const TABS: [View; 4] = [
    View::Dashboard,
    View::Schedule,
    View::Assignments,
    View::Homework,
];

/// The views the More sheet lists, in sidebar order, then Settings.
pub const MORE: [View; 4] = [View::Changes, View::Absence, View::Grades, View::Settings];

/// Key of the More tab (focus returns to it when the sheet closes).
pub const MORE_KEY: &str = "tab/more";

/// The first four views and More, as a bottom tab bar within thumb reach.
pub fn tab_bar(s: &App, t: &Theme) -> El {
    let tr = s.tr();
    let mut bar = row()
        .key("tabbar")
        .role("navigation")
        .label(i18n::t(tr, k::NAV_PRIMARY_VIEWS))
        .w_full()
        .h(TAB_BAR_H)
        .px(space::S1)
        .fill(t.bg_surface)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border_subtle);
    for view in TABS {
        bar = bar.child(tab(s, t, view));
    }
    bar.child(more_tab(s, t))
}

/// What a view's entry has to say beyond its name: unread high-priority changes on Changes, a
/// session that needs signing in again on Settings. `None` when there is nothing.
fn notice(s: &App, view: View) -> Option<String> {
    let tr = s.tr();
    let name = i18n::t(tr, view.title_key());
    let alerts = if view == View::Changes {
        s.unseen_high_priority_count()
    } else {
        0
    };
    if alerts > 0 {
        return Some(i18n::fmt(
            tr,
            k::PHONE_TAB_ALERTS,
            &[("view", &name), ("count", &alerts)],
        ));
    }
    if view == View::Settings && s.session != Session::Active {
        let status = match s.session {
            Session::Expired => i18n::t(tr, k::SESSION_A11Y_EXPIRED),
            _ => i18n::t(tr, k::SESSION_A11Y_SIGNED_OUT),
        };
        return Some(i18n::fmt(
            tr,
            k::PHONE_TAB_STATUS,
            &[("view", &name), ("status", &status)],
        ));
    }
    None
}

/// The pill with the icon of a tab, with an amber dot when `alert`.
fn tab_icon(t: &Theme, g: Glyph, active: bool, alert: Option<String>) -> El {
    let ink = if active {
        t.accent_primary
    } else {
        t.text_secondary
    };
    let mut icon = row()
        .w(52.0)
        .h(28.0)
        .center()
        .radius(14.0)
        .fill(if active {
            t.accent_primary.alpha(0.16)
        } else {
            Color::TRANSPARENT
        })
        .child(glyph(g, 19.0, ink));
    if let Some(key) = alert {
        icon = icon.child(dot(7.0, t.status_changed).key(key).pin(
            None,
            Some(3.0),
            Some(12.0),
            None,
        ));
    }
    icon
}

/// A tab's column: icon over the (visual only) name.
fn tab_shell(t: &Theme, key: String, label: String, name: String, active: bool, icon: El) -> El {
    let mut item = col()
        .key(key)
        .role("link")
        .label(label)
        .focusable(true)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        // Pinned to the top rather than centred: a two-line name must not lift its icon out of
        // line with the other tabs.
        .items_center()
        .pt(7.0)
        .gap(3.0)
        .radius(radius::MD)
        .press_fill(t.bg_elevated)
        .child(icon)
        .child(
            text(name)
                .font(ty::sized(11.0, if active { 650.0 } else { 500.0 }))
                .color(if active {
                    t.text_primary
                } else {
                    t.text_secondary
                })
                // Five tabs share a phone's width: a long name (Somali "Shaqada guriga") takes
                // a second line rather than being cut.
                .align(Align::Center)
                .max_lines(2)
                .a11y_hidden(),
        );
    if active {
        item = item.current(Current::Page);
    }
    item
}

fn tab(s: &App, t: &Theme, view: View) -> El {
    let tr = s.tr();
    let active = s.view == view;
    let notice = notice(s, view);
    let label = notice
        .clone()
        .unwrap_or_else(|| i18n::t(tr, view.title_key()));
    let icon = tab_icon(
        t,
        nav_glyph(view),
        active,
        notice.map(|_| format!("{}/alert", view.key())),
    );
    tab_shell(
        t,
        format!("tab/{}", view.key()),
        label,
        i18n::t(tr, view.nav_key()),
        active,
        icon,
    )
    .on_press_tx(move |s: &mut App, tx: &mut Tx| {
        if s.view != view {
            tx.haptic(Haptic::Selection);
        }
        s.set_view(view);
    })
}

/// More: opens the sheet with the remaining views. It reads as the current tab while one of
/// them is shown, and carries their alert dot (unread changes, a session to renew).
fn more_tab(s: &App, t: &Theme) -> El {
    let tr = s.tr();
    let active = MORE.contains(&s.view);
    let notices: Vec<String> = MORE.iter().filter_map(|v| notice(s, *v)).collect();
    let more = i18n::t(tr, k::PHONE_MORE);
    let mut label = if notices.is_empty() {
        i18n::t(tr, k::PHONE_MORE_A11Y)
    } else {
        i18n::fmt(tr, k::PHONE_MORE_NOTICE, &[("notice", &notices.join(", "))])
    };
    if active {
        // The current view is behind More: say which one.
        label = i18n::fmt(
            tr,
            k::PHONE_MORE_CURRENT,
            &[("more", &label), ("view", &i18n::t(tr, s.view.title_key()))],
        );
    }
    let icon = tab_icon(
        t,
        Glyph::More,
        active || s.more_open,
        (!notices.is_empty()).then(|| "tab/more/alert".to_owned()),
    );
    tab_shell(t, MORE_KEY.to_owned(), label, more, active, icon)
        .expanded(s.more_open)
        .on_press_tx(|s: &mut App, tx: &mut Tx| {
            tx.haptic(Haptic::Selection);
            s.toggle_more();
        })
}

/// The More sheet: a bottom sheet over a scrim with one 52 pt row per remaining view. Back,
/// Escape and a tap on the scrim close it, and focus returns to the More tab.
pub fn more_sheet(s: &App, t: &Theme) -> Option<El> {
    if !s.more_open {
        return None;
    }
    let tr = s.tr();
    let mut list = col().key("more/list").role("list").w_full().gap(2.0);
    for (index, view) in MORE.into_iter().enumerate() {
        let active = s.view == view;
        let notice = notice(s, view);
        let name = i18n::t(tr, view.title_key());
        let mut item = row()
            .key(format!("more/{}", view.key()))
            .role("link")
            .label(notice.clone().unwrap_or_else(|| name.clone()))
            .focusable(true)
            .w_full()
            .h(52.0)
            .px(space::S3)
            .gap(space::S3)
            .center_y()
            .radius(radius::MD)
            .fill(if active {
                t.accent_primary.alpha(0.12)
            } else {
                Color::TRANSPARENT
            })
            .press_fill(t.border_subtle)
            .on_press_tx(move |s: &mut App, tx: &mut Tx| {
                tx.haptic(Haptic::Selection);
                if view == View::Settings {
                    s.open_settings();
                } else {
                    s.set_view(view);
                }
            })
            .child(glyph(
                nav_glyph(view),
                20.0,
                if active {
                    t.accent_primary
                } else {
                    t.text_secondary
                },
            ))
            .child(
                text(name)
                    .a11y_hidden()
                    .font(ty::base(if active { 650.0 } else { 500.0 }))
                    .color(t.text_primary)
                    .grow(1.0)
                    .min_w(0.0)
                    .wrap(),
            );
        if notice.is_some() {
            item = item.child(dot(8.0, t.status_changed).key(format!("more/{}/alert", view.key())));
        }
        if active {
            item = item.current(Current::Page);
        }
        if index == 0 {
            item = item.autofocus();
        }
        list = list.child(col().role("listitem").w_full().child(item));
    }
    let header = row()
        .w_full()
        .center_y()
        .gap(space::S2)
        .child(
            text(i18n::t(tr, k::PHONE_MORE_TITLE))
                .key("more/title")
                .role("heading")
                .level(2)
                .font(ty::lg(650.0))
                .color(t.text_primary)
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            row()
                .key("more/close")
                .role("button")
                .label(i18n::t(tr, k::PHONE_MORE_CLOSE))
                .focusable(true)
                .size(44.0, 44.0)
                .center()
                .radius(22.0)
                .press_fill(t.bg_elevated)
                .on_press(|s: &mut App| s.more_open = false)
                .child(glyph(Glyph::Close, 20.0, t.text_secondary)),
        );
    let sheet = col()
        .key("more")
        .role("dialog")
        .label(i18n::t(tr, k::PHONE_MORE_TITLE))
        .focus_return(MORE_KEY)
        .modal(true, |s: &mut App| s.more_open = false)
        .pin(Some(0.0), None, Some(0.0), Some(0.0))
        .w_full()
        .px(space::S4)
        .pt(space::S3)
        .pb(space::S4)
        .gap(space::S2)
        .radius(radius::LG)
        .fill(t.bg_elevated)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border_subtle)
        .shadow(0.0, -8.0, rune::Color::BLACK.alpha(0.45))
        .child(header)
        .child(list);
    Some(
        el().key("more/overlay")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .child(
                el().key("more/scrim")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .fill(t.scrim),
            )
            .child(sheet),
    )
}

// --- agenda --------------------------------------------------------------------------------

/// The schedule as an agenda: Day shows a strip of the week's days over that day's lessons;
/// Week lists every school day with its lessons under a heading.
pub fn agenda(s: &App, t: &Theme) -> El {
    let shown = s.view_snapshot();
    let events = s.events();
    let lessons_of = |d: Date| -> Vec<&Lesson> {
        let mut day: Vec<&Lesson> = shown
            .lessons
            .iter()
            .filter(|l| l.time.date() == d)
            .collect();
        day.sort_by_key(|l| (l.time.start, l.time.end));
        day
    };
    let unavailable = s.window_state() == Some(WindowState::Unavailable);

    let mut list = col()
        .key("agenda")
        .w_full()
        .px(space::S3)
        .pt(space::S3)
        .pb(space::S6)
        .gap(space::S2);
    match s.mode {
        Mode::Day => {
            let day = s.anchor;
            list = list.child(day_lessons(
                s,
                t,
                day,
                &lessons_of(day),
                &events,
                unavailable,
            ));
        }
        Mode::Week => {
            for d in timeline::week_days(s.anchor) {
                list = list.child(day_heading(s, t, d)).child(day_lessons(
                    s,
                    t,
                    d,
                    &lessons_of(d),
                    &events,
                    unavailable,
                ));
            }
        }
    }

    // A sideways swipe anywhere on the agenda turns to the next or previous day (Day mode) or
    // week; a vertical one still scrolls the list.
    let mut root = col()
        .key("schedule")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.bg_base)
        .claims_drag_axis(true)
        .on_drag(swipe);
    if s.mode == Mode::Day {
        root = root.child(day_strip(s, t));
    }
    if unavailable {
        root = root.child(unavailable_banner(s, t));
    }
    root.child(
        col()
            .key("schedule/scroll")
            .busy(s.window_state() == Some(WindowState::Loading))
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(list),
    )
}

/// How far a sideways swipe travels before it turns the page, in points.
pub const SWIPE_MIN: f32 = 56.0;

/// Ends a sideways swipe on the agenda: against the reading direction is forward in time (right
/// to left in English, left to right in Arabic).
fn swipe(s: &mut App, d: &mut Drag, tx: &mut Tx) {
    if d.phase != Phase::Up || d.cancelled() {
        return;
    }
    if d.dx.abs() >= SWIPE_MIN && d.dx.abs() > d.dy.abs() * 1.5 {
        let toward_start = (d.dx < 0.0) != (d.direction() == Direction::Rtl);
        s.step(if toward_start { 1 } else { -1 });
        tx.haptic(Haptic::Selection);
    }
}

/// Day mode: the week's five school days as tappable chips, the shown day filled.
fn day_strip(s: &App, t: &Theme) -> El {
    let tr = s.tr();
    let today = s.now.date();
    let mut strip = row()
        .key("agenda/days")
        .role("group")
        .w_full()
        .px(space::S2)
        .py(space::S2)
        .gap(space::S1)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle);
    for d in timeline::week_days(s.anchor) {
        let selected = d == s.anchor;
        let is_today = d == today;
        let number_ink = if selected {
            t.on_accent
        } else if is_today {
            t.accent_primary
        } else {
            t.text_primary
        };
        let mut chip = col()
            .key(format!("agenda/day/{d}"))
            .role("button")
            .label(day_label(tr, d, is_today))
            .focusable(true)
            .grow(1.0)
            .min_w(0.0)
            .py(space::S1)
            .center()
            .gap(2.0)
            .radius(radius::LG)
            .press_fill(t.bg_elevated)
            .on_press_tx(move |s: &mut App, tx: &mut Tx| {
                if s.anchor != d {
                    tx.haptic(Haptic::Selection);
                }
                s.pick_date(d);
            })
            .child(
                text(timeline::short_weekday(tr, d).to_uppercase())
                    .font(TextStyle::new(11.0, 600.0).tracking(0.6))
                    .color(if is_today {
                        t.accent_primary
                    } else {
                        t.text_secondary
                    })
                    .a11y_hidden(),
            )
            .child(
                row()
                    .size(34.0, 34.0)
                    .center()
                    .radius(17.0)
                    .fill(if selected {
                        t.accent_solid
                    } else {
                        Color::TRANSPARENT
                    })
                    .a11y_hidden()
                    .child(
                        text(d.day().to_string())
                            .font(ty::tabular(ty::sized(15.0, 650.0)))
                            .color(number_ink),
                    ),
            );
        if selected {
            chip = chip.current(Current::Date);
        }
        strip = strip.child(chip);
    }
    strip
}

/// Week mode: `MON 7 Dec`, today in the accent, plus the day's exams.
fn day_heading(s: &App, t: &Theme, d: Date) -> El {
    let tr = s.tr();
    let is_today = d == s.now.date();
    let exams = super::absence::exam_subjects_on(tr, &s.view_snapshot().exams, d);
    let mut heading = row()
        .key(format!("agenda-day/{d}"))
        .role("heading")
        .level(2)
        .label(day_label(tr, d, is_today))
        .w_full()
        .pt(space::S4)
        .pb(space::S1)
        .center_y()
        .gap(space::S2)
        .child(
            text(timeline::short_weekday(tr, d).to_uppercase())
                .font(TextStyle::new(12.0, 650.0).tracking(0.6))
                .color(if is_today {
                    t.accent_primary
                } else {
                    t.text_secondary
                })
                .a11y_hidden(),
        )
        .child(
            text(format!("{} {}", d.day(), timeline::short_month(tr, d)))
                .font(ty::sized(15.0, 650.0))
                .color(if is_today {
                    t.accent_primary
                } else {
                    t.text_primary
                })
                .a11y_hidden(),
        );
    if !exams.is_empty() {
        heading = heading.child(el().grow(1.0)).child(
            row()
                .center_y()
                .gap(space::S1)
                .min_w(0.0)
                .child(glyph(Glyph::ClipboardList, 14.0, t.status_changed_text))
                .child(
                    text(i18n::fmt(
                        tr,
                        k::SCHEDULE_EXAM_MARKER,
                        &[("subjects", &exams.join(", "))],
                    ))
                    .font(ty::sized(12.0, 600.0))
                    .color(t.status_changed_text)
                    .truncate()
                    .min_w(0.0),
                ),
        );
    }
    heading
}

/// One day's lessons as a list, with a "Now" line between lessons on today, or a quiet
/// "No lessons" (never claimed for a week that could not be loaded).
fn day_lessons(
    s: &App,
    t: &Theme,
    d: Date,
    lessons: &[&Lesson],
    events: &[ScheduleEvent],
    unavailable: bool,
) -> El {
    let tr = s.tr();
    let name = day_label(tr, d, d == s.now.date());
    if lessons.is_empty() {
        let mut empty = col().key(format!("agenda/{d}/empty")).w_full();
        if !unavailable {
            empty = empty.py(space::S4).center().child(
                text(i18n::t(tr, k::SCHEDULE_NO_LESSONS))
                    .font(ty::sized(14.0, 500.0))
                    .color(t.text_secondary),
            );
        }
        return empty.role("group").label(name);
    }
    let count = i18n::count(tr, p::COUNT_LESSON, lessons.len() as u64, &[]);
    let mut list = col()
        .key(format!("agenda/{d}"))
        .role("list")
        .label(i18n::fmt(
            tr,
            k::SCHEDULE_DAY_COL,
            &[("day", &name), ("lessons", &count)],
        ))
        .w_full()
        .gap(space::S2);
    // The "Now" line goes before the first lesson still to start, unless a lesson is in
    // progress (its card is highlighted instead) or the day is over.
    let now = s.now;
    let now_at = (d == now.date()
        && !lessons
            .iter()
            .any(|l| l.time.start <= now && now < l.time.end))
    .then(|| lessons.iter().position(|l| l.time.start > now))
    .flatten();
    for (i, lesson) in lessons.iter().enumerate() {
        if now_at == Some(i) {
            list = list.child(now_line(s, t));
        }
        let marks = Marks::for_lesson(tr, &lesson.id, events);
        list = list.child(lesson_row(s, t, lesson, &marks));
    }
    list
}

fn now_line(s: &App, t: &Theme) -> El {
    let tr = s.tr();
    let label = format!("{} {}", i18n::t(tr, k::PHONE_NOW), timeline::clock(s.now));
    row()
        .key("agenda/now")
        .role("text")
        .label(&label)
        .w_full()
        .center_y()
        .gap(space::S2)
        .child(
            row()
                .w(TIME_W)
                .h(20.0)
                .center()
                .radius(radius::SM)
                .fill(t.accent_solid)
                .child(
                    text(timeline::clock(s.now))
                        .font(ty::tabular(ty::sized(12.0, 700.0)))
                        .color(t.on_accent),
                ),
        )
        .child(dot(8.0, t.accent_primary))
        .child(el().grow(1.0).h(2.0).fill(t.accent_primary).a11y_hidden())
}

/// A lesson: its start and end on the left, a card with the subject, room, teacher, changes,
/// the note and homework on the right. Tapping it opens the detail panel.
fn lesson_row(s: &App, t: &Theme, lesson: &Lesson, marks: &Marks) -> El {
    let tr = s.tr();
    let cancelled = lesson.is_cancelled() || marks.cancelled;
    let look = look(s, t, lesson, marks, cancelled);
    let id = lesson.id.clone();
    let time_ink = if marks.time_delta.is_some() && !cancelled {
        t.status_changed
    } else {
        t.text_primary
    };

    let times = col()
        .w(TIME_W)
        .pt(space::S3)
        .gap(2.0)
        .a11y_hidden()
        .child(
            text(timeline::clock(lesson.time.start))
                .font(ty::tabular(ty::sized(14.0, 650.0)))
                .color(time_ink),
        )
        .child(
            text(timeline::clock(lesson.time.end))
                .font(ty::tabular(ty::sized(12.0, 500.0)))
                .color(t.text_secondary),
        );

    let mut subject = text(lesson.subject.clone())
        .font(ty::sized(16.0, 650.0))
        .color(if cancelled {
            t.text_secondary
        } else {
            t.text_primary
        })
        .max_lines(2)
        .grow(1.0)
        .min_w(0.0);
    if cancelled {
        subject = subject.strike(0, lesson.subject.len(), Some(t.status_cancelled));
    }
    let mut head = row().w_full().gap(space::S2).child(subject);
    if !lesson.rooms.is_empty() {
        head = head.child(
            text(timeline::rooms(&lesson.rooms))
                .font(ty::sized(14.0, 550.0))
                .color(t.text_secondary)
                .max_w(140.0)
                .max_lines(2),
        );
    }

    let mut content = col()
        .grow(1.0)
        .min_w(0.0)
        .ml(6.0)
        .gap(space::S1)
        .child(head);
    if !lesson.teachers.is_empty() {
        content = content.child(
            text(timeline::teachers(&lesson.teachers))
                .font(ty::sized(13.0, 500.0))
                .color(t.text_secondary)
                .truncate()
                .min_w(0.0),
        );
    }
    let badges = change_badges(tr, t, marks, cancelled, true, 12.0);
    if !badges.is_empty() {
        let mut line = row().w_full().gap(space::S1).wrap();
        for (badge, _) in badges {
            line = line.child(badge);
        }
        content = content.child(line.mt(2.0));
    }
    if let Some(note) = &lesson.note {
        content = content.child(
            text(note.clone())
                .dir(Direction::Auto)
                .font(ty::sized(14.0, 400.0))
                .color(t.text_primary.mix(t.text_secondary, 0.35))
                .max_lines(3)
                .min_w(0.0)
                .mt(2.0),
        );
    }
    if lesson.has_homework {
        content = content.child(
            row()
                .center_y()
                .gap(space::S1)
                .mt(2.0)
                .child(glyph(Glyph::Book, 14.0, t.homework))
                .child(
                    text(i18n::t(tr, k::LESSON_HOMEWORK))
                        .font(ty::sized(12.0, 600.0))
                        .color(t.homework_text),
                ),
        );
    }

    let card = col()
        .grow(1.0)
        .min_w(0.0)
        .px(space::S3)
        .py(space::S3)
        .radius(radius::MD)
        .fill(look.fill)
        .border(look.border_w, look.border)
        .child(
            el().pin(Some(5.0), Some(8.0), None, Some(8.0))
                .w(3.0)
                .radius(1.5)
                .fill(look.bar),
        )
        .child(content);

    row()
        .key(format!("lesson/{}", id.0))
        .role("button")
        .label(a11y_label(s, lesson, marks, cancelled))
        .focusable(true)
        .w_full()
        .gap(space::S2)
        .radius(radius::MD)
        .press_fill(t.bg_elevated)
        .on_press(move |s: &mut App| s.select(id.clone()))
        .child(times)
        .child(card)
}
