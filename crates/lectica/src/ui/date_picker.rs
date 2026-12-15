//! The Schedule's calendar popover: a month grid opened from the period control that jumps the
//! schedule to any week (Week mode) or school day (Day mode).
//!
//! The model ([`Picker`], [`month_grid`]) is pure date arithmetic and unit tested without a
//! window. The view is one modal dialog anchored under its trigger: Escape and an outside click
//! close it and focus goes back to the trigger. The grid is a single Tab stop; the arrows move
//! by day or week, Home and End to the ends of the week, Page Up and Page Down by month, and
//! Return or Space picks. Every label comes from the message catalogs.

use super::theme::{Theme, radius, space, ty};
use super::widgets::{Glyph, icon_button};
use crate::app::{App, Mode, Screen, View};
use crate::i18n::{self, Key, k};
use crate::timeline;
use jiff::Span;
use jiff::civil::Date;
use rune::{
    Align, El, HasPopup, Key as RKey, KeyEvent, LiveRegion, Mods, ScrollSpec, Side, Tx, col, el,
    row, text,
};
use rune_i18n::I18n;

/// Key of the button in the period control that opens the popover (and gets focus back).
pub const TRIGGER_KEY: &str = "period/calendar";
/// Key of the popover dialog.
pub const PANEL_KEY: &str = "picker";
/// Rows of the month grid: six always, so the popover keeps its height from month to month.
const WEEKS: usize = 6;
const CELL_W: f32 = 38.0;
const CELL_H: f32 = 34.0;
/// A phone's day cell height and header buttons: Android's 48 dp touch target. The cells share
/// the sheet's width (about 54 dp each at 412 dp).
const PHONE_CELL_H: f32 = 48.0;
const PHONE_BUTTON: f32 = 48.0;
/// Width of the popover: seven cells and its padding.
pub const PANEL_W: f32 = CELL_W * 7.0 + 2.0 * space::S3;

/// The popover's state: whether it is open, the month it shows and the day the keyboard is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Picker {
    pub open: bool,
    /// The first day of the month shown.
    pub month: Date,
    /// The day that holds the grid's Tab stop. Always inside the grid (the shown month's weeks).
    pub focus: Date,
}

impl Picker {
    pub fn closed(today: Date) -> Self {
        Self {
            open: false,
            month: first_of_month(today),
            focus: today,
        }
    }

    /// Opens on the month of `anchor`, with `anchor` focused.
    pub fn open_on(&mut self, anchor: Date) {
        self.open = true;
        self.month = first_of_month(anchor);
        self.focus = anchor;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// Moves the focus by `days` (the arrows: one day or seven); the month follows the focus.
    pub fn move_focus_days(&mut self, days: i32) {
        self.focus = timeline::add_days(self.focus, days);
        self.month = first_of_month(self.focus);
    }

    /// Moves the focus to Monday (`false`) or Sunday (`true`) of its week.
    pub fn focus_week_edge(&mut self, end: bool) {
        let monday = timeline::week_start(self.focus);
        self.focus = if end {
            timeline::add_days(monday, 6)
        } else {
            monday
        };
        self.month = first_of_month(self.focus);
    }

    /// Shows the previous (`-1`) or next (`1`) month and keeps the same day of the month on
    /// focus where it exists (the 31st lands on the last day of a shorter month).
    pub fn move_months(&mut self, dir: i32) {
        self.focus = shift_months(self.focus, dir);
        self.month = first_of_month(self.focus);
    }
}

/// The first day of the month of `date`.
pub fn first_of_month(date: Date) -> Date {
    date.first_of_month()
}

/// `date` moved by `months`, keeping the day of the month and clamping it to the new month's
/// length. Saturates at the ends of the calendar instead of failing.
pub fn shift_months(date: Date, months: i32) -> Date {
    date.checked_add(Span::new().months(months)).unwrap_or(date)
}

/// The weeks the grid shows for the month of `month`: [`WEEKS`] rows of seven days, Monday first,
/// starting with the week that holds the 1st.
pub fn month_grid(month: Date) -> [[Date; 7]; WEEKS] {
    let start = timeline::week_start(first_of_month(month));
    std::array::from_fn(|week| {
        std::array::from_fn(|day| timeline::add_days(start, (week * 7 + day) as i32))
    })
}

/// Whether `date` is what the schedule currently shows: the anchor's school week in Week mode,
/// exactly the anchor's day in Day mode.
pub fn is_selected(app: &App, date: Date) -> bool {
    match app.mode {
        Mode::Week => timeline::week_start(date) == timeline::week_start(app.anchor),
        Mode::Day => date == app.anchor,
    }
}

const MONTH_LONG: [Key; 12] = [
    k::MO_JAN_LONG,
    k::MO_FEB_LONG,
    k::MO_MAR_LONG,
    k::MO_APR_LONG,
    k::MO_MAY_LONG,
    k::MO_JUN_LONG,
    k::MO_JUL_LONG,
    k::MO_AUG_LONG,
    k::MO_SEP_LONG,
    k::MO_OCT_LONG,
    k::MO_NOV_LONG,
    k::MO_DEC_LONG,
];

/// `December 2026` / `december 2026`.
pub fn month_title(tr: &I18n, month: Date) -> String {
    let index = usize::try_from(month.month() - 1).unwrap_or(0).min(11);
    i18n::fmt(
        tr,
        k::DATE_MONTH_YEAR,
        &[
            ("month", &i18n::t(tr, MONTH_LONG[index])),
            ("year", &month.year()),
        ],
    )
}

fn cell_key(date: Date) -> String {
    format!("picker/day/{date}")
}

/// The calendar button of the period control.
pub fn trigger(s: &App, t: &Theme) -> El {
    let tr = s.tr();
    let label = i18n::t(
        tr,
        match s.mode {
            Mode::Week => k::PICKER_OPEN_WEEK,
            Mode::Day => k::PICKER_OPEN_DAY,
        },
    );
    icon_button(t, TRIGGER_KEY, &label, Glyph::Calendar, 28.0)
        .has_popup(HasPopup::Dialog)
        .expanded(s.picker.open)
        .controls(PANEL_KEY)
        .on_press(|s: &mut App| s.toggle_picker())
}

/// The dialog, or nothing while the picker is closed. Mount it at the root so no ancestor
/// clips it. `phone`: the phone layout, where it is a full-width bottom sheet with large touch
/// targets instead of a popover under the trigger; `window_h` is the (text-zoomed) window height
/// the sheet is capped to.
pub fn popover(s: &App, t: &Theme, phone: bool, window_h: f32) -> Option<El> {
    if !s.picker.open || s.screen != Screen::Main || s.view != View::Schedule {
        return None;
    }
    let tr = s.tr();
    let picker = s.picker;
    let title = month_title(tr, picker.month);
    let dialog_label = i18n::t(
        tr,
        match s.mode {
            Mode::Week => k::PICKER_TITLE_WEEK,
            Mode::Day => k::PICKER_TITLE_DAY,
        },
    );

    let button = if phone { PHONE_BUTTON } else { 28.0 };
    let header = row()
        .w_full()
        .center_y()
        .justify_between()
        .child(
            icon_button(
                t,
                "picker/prev",
                &i18n::t(tr, k::PICKER_PREV_MONTH),
                Glyph::ChevronLeft,
                button,
            )
            .on_press(|s: &mut App| s.picker_show_month(-1)),
        )
        .child(
            text(title.clone())
                .key("picker/title")
                .role("heading")
                .level(2)
                // A new month is announced; focus stays on the button that changed it.
                .live_region(LiveRegion::Polite)
                .font(ty::base(650.0))
                .color(t.text_primary),
        )
        .child(
            icon_button(
                t,
                "picker/next",
                &i18n::t(tr, k::PICKER_NEXT_MONTH),
                Glyph::ChevronRight,
                button,
            )
            .on_press(|s: &mut App| s.picker_show_month(1)),
        );

    let weeks = month_grid(picker.month);
    let mut weekdays = row().role("row").w_full();
    for date in weeks[0] {
        weekdays = weekdays.child(
            row()
                .role("columnheader")
                .label(timeline::long_weekday(tr, date))
                .w(if phone { 0.0 } else { CELL_W })
                .grow(if phone { 1.0 } else { 0.0 })
                .min_w(if phone { 0.0 } else { CELL_W })
                .h(if phone { 28.0 } else { 22.0 })
                .center()
                .child(
                    text(timeline::short_weekday(tr, date))
                        .font(ty::xs(600.0))
                        .color(t.text_secondary),
                ),
        );
    }

    let mut grid = col()
        .key("picker/grid")
        .role("grid")
        .label(title)
        .w_full()
        .on_key(grid_key)
        .child(weekdays);
    for (index, week) in weeks.iter().enumerate() {
        let mut line = row().key(format!("picker/week/{index}")).role("row");
        for &date in week {
            line = line.child(day_cell(s, t, date, phone));
        }
        grid = grid.child(line);
    }

    if phone {
        return Some(phone_sheet(t, dialog_label, header, grid, window_h));
    }
    let panel = col()
        .key(PANEL_KEY)
        .role("dialog")
        .label(dialog_label)
        .focus_return(TRIGGER_KEY)
        .modal(true, |s: &mut App| s.close_picker())
        .w(PANEL_W)
        .padding(space::S3)
        .gap(space::S2)
        .radius(radius::LG)
        .fill(t.bg_elevated)
        .border(1.0, t.border_subtle)
        .shadow(0.0, 16.0, rune::Color::BLACK.alpha(0.45))
        .child(header)
        .child(grid);
    Some(panel.anchored(TRIGGER_KEY, Side::Bottom, Align::End, 6.0))
}

/// The share of the window height the phone's sheet may take before its grid scrolls.
const SHEET_MAX_SHARE: f32 = 0.9;
/// The sheet's own chrome around the grid's scroll area: the header's buttons, its padding and
/// the gap between header and grid.
const SHEET_CHROME: f32 = PHONE_BUTTON + space::S3 + space::S4 + space::S2;

/// The phone's calendar: a dimmed backdrop and a bottom sheet across the full width. A tap on the
/// backdrop, Escape and Android's Back close it like the popover. The month header stays put
/// and the grid scrolls when the window is short (landscape) or the text size is large, so the
/// header never leaves the screen.
fn phone_sheet(t: &Theme, label: String, header: El, grid: El, window_h: f32) -> El {
    let sheet = col()
        .key(PANEL_KEY)
        .role("dialog")
        .label(label)
        .focus_return(TRIGGER_KEY)
        .modal(true, |s: &mut App| s.close_picker())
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
        .child(
            // Up to the room the window leaves, the grid's own height otherwise.
            col()
                .key("picker/scroll")
                .w_full()
                .max_h((window_h * SHEET_MAX_SHARE - SHEET_CHROME).max(PHONE_CELL_H))
                .scroll(ScrollSpec::default())
                .child(grid),
        );
    el().key("picker/overlay")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(
            el().key("picker/scrim")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .fill(t.scrim),
        )
        .child(sheet)
}

/// The accessible name of a day: the weekday and date as the schedule names them, then what
/// the picker knows about it.
fn day_label(s: &App, date: Date, today: bool, selected: bool) -> String {
    let tr = s.tr();
    let base = i18n::fmt(
        tr,
        if today {
            k::DAY_LABEL_TODAY
        } else {
            k::DAY_LABEL
        },
        &[
            ("weekday", &timeline::long_weekday(tr, date)),
            ("month", &timeline::short_month(tr, date)),
            ("day", &date.day()),
        ],
    );
    if !selected {
        return base;
    }
    i18n::fmt(
        tr,
        match s.mode {
            Mode::Week => k::PICKER_SELECTED_WEEK,
            Mode::Day => k::PICKER_SELECTED_DAY,
        },
        &[("label", &base)],
    )
}

fn day_cell(s: &App, t: &Theme, date: Date, phone: bool) -> El {
    let picker = s.picker;
    let today = s.now.date() == date;
    let selected = is_selected(s, date);
    let in_month = (date.year(), date.month()) == (picker.month.year(), picker.month.month());
    let focused = picker.focus == date;
    let ink = if in_month {
        t.text_primary
    } else {
        t.text_secondary
    };
    // The selected week reads as a band, the selected day as a filled cell; today carries a
    // ring so it stays findable inside either.
    let (fill, number_ink) = match (selected, s.mode) {
        (true, Mode::Day) => (t.accent_solid, t.on_accent),
        (true, Mode::Week) => (t.accent_primary.alpha(0.18), t.text_primary),
        (false, _) => (rune::Color::TRANSPARENT, ink),
    };
    let ring = if today {
        t.accent_primary
    } else {
        rune::Color::TRANSPARENT
    };
    let mut cell = row()
        .key(cell_key(date))
        .role("gridcell")
        .label(day_label(s, date, today, selected))
        .focusable(true)
        .focus_selected(selected)
        // The grid is one Tab stop: only the keyboard's day is in the Tab order.
        .tab_index(if focused { 0 } else { -1 })
        .w(if phone { 0.0 } else { CELL_W })
        .grow(if phone { 1.0 } else { 0.0 })
        .min_w(if phone { 0.0 } else { CELL_W })
        .h(if phone { PHONE_CELL_H } else { CELL_H })
        .center()
        .radius(radius::MD)
        .fill(fill)
        .border(1.0, ring)
        .hover_fill(if selected && s.mode == Mode::Day {
            t.accent_solid
        } else {
            t.border_subtle
        })
        .press_fill(t.border_subtle)
        .press_on_return()
        .on_press(move |s: &mut App| s.pick_date(date))
        .child(
            text(date.day().to_string())
                .font(ty::tabular(ty::sm(if today || selected {
                    700.0
                } else {
                    500.0
                })))
                .color(number_ink),
        );
    if today {
        cell = cell.current(rune::Current::Date);
    }
    if focused {
        cell = cell.autofocus();
    }
    cell
}

/// The grid's keyboard: arrows, Home/End, Page Up/Down. Return and Space press the focused day
/// as for any button; Escape belongs to the modal. Left and Right follow what is on screen: the
/// grid mirrors in right-to-left languages, so there Left is the following day.
fn grid_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.mods != Mods::default() {
        return false;
    }
    let rtl = i18n::is_rtl(s.tr());
    match ev.key {
        RKey::Left | RKey::Right => {
            let back = (ev.key == RKey::Left) != rtl;
            s.picker.move_focus_days(if back { -1 } else { 1 });
        }
        RKey::Up => s.picker.move_focus_days(-7),
        RKey::Down => s.picker.move_focus_days(7),
        RKey::Home => s.picker.focus_week_edge(false),
        RKey::End => s.picker.focus_week_edge(true),
        RKey::PageUp => s.picker.move_months(-1),
        RKey::PageDown => s.picker.move_months(1),
        _ => return false,
    }
    tx.focus_when_shown(cell_key(s.picker.focus), true);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenes;
    use crate::ui::view;
    use jiff::civil::date;
    use rune::{ElementInfo, Env, Runtime};

    fn phone_sheet_at(size: (f32, f32), zoom: f32) -> Runtime<App> {
        let mut app = App::fixed_demo();
        scenes::phone_picker(&mut app);
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(app, view, size, env);
        rt.on_key = Some(crate::app::on_key);
        rt.poll = Some(crate::app::poll);
        rt.set_system_text_scale(zoom);
        for _ in 0..6 {
            rt.frame(1.0 / 60.0);
        }
        rt
    }

    fn find(rt: &Runtime<App>, key: &str) -> ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap_or_else(|| panic!("no {key}"))
    }

    #[test]
    fn the_phone_sheet_keeps_its_header_on_screen_in_landscape_and_zoomed() {
        // A phone on its side is 412 pt tall; text zoom shrinks the layout further.
        for (size, zoom) in [
            ((915.0_f32, 412.0_f32), 1.0_f32),
            ((915.0, 412.0), 1.5),
            ((412.0, 915.0), 2.0),
            ((360.0, 640.0), 1.0),
        ] {
            let rt = phone_sheet_at(size, zoom);
            let window = (size.0 / zoom, size.1 / zoom);
            let sheet = find(&rt, PANEL_KEY).rect;
            assert!(
                sheet[1] >= -0.5 && sheet[1] + sheet[3] <= window.1 + 0.5,
                "{size:?} at {zoom}: the sheet {sheet:?} leaves the {window:?} window"
            );
            for key in ["picker/prev", "picker/title", "picker/next"] {
                let r = find(&rt, key).rect;
                assert!(
                    r[1] >= sheet[1] - 0.5 && r[1] + r[3] <= window.1 + 0.5,
                    "{size:?} at {zoom}: {key} {r:?} is off screen"
                );
            }
        }
        // On a tall phone the sheet still hugs its content and docks to the bottom.
        let rt = phone_sheet_at((412.0, 915.0), 1.0);
        let sheet = find(&rt, PANEL_KEY).rect;
        assert!((sheet[1] + sheet[3] - 915.0).abs() < 1.0 && sheet[1] > 915.0 * 0.3);
        let grid = find(&rt, "picker/grid").rect;
        let scroll = find(&rt, "picker/scroll").rect;
        assert!(
            grid[3] <= scroll[3] + 0.5,
            "{grid:?} {scroll:?}: no scrolling needed"
        );
    }

    #[test]
    fn a_short_phone_sheet_scrolls_its_grid() {
        let rt = phone_sheet_at((915.0, 412.0), 1.0);
        let grid = find(&rt, "picker/grid").rect;
        let scroll = find(&rt, "picker/scroll").rect;
        assert!(
            grid[3] > scroll[3] + 1.0,
            "the grid overflows: {grid:?} in {scroll:?}"
        );
    }

    #[test]
    fn the_grid_starts_on_the_monday_of_the_week_with_the_first() {
        let grid = month_grid(date(2026, 12, 15));
        assert_eq!(grid[0][0], date(2026, 11, 30), "1 Dec 2026 is a Tuesday");
        assert_eq!(grid[0][1], date(2026, 12, 1));
        assert_eq!(grid[5][6], date(2027, 1, 10));
        for week in grid {
            assert_eq!(week[0].weekday(), jiff::civil::Weekday::Monday);
            assert_eq!(week[6].weekday(), jiff::civil::Weekday::Sunday);
        }
        // A month whose 1st is a Monday starts on it, and six rows are still drawn.
        assert_eq!(month_grid(date(2026, 6, 20))[0][0], date(2026, 6, 1));
    }

    #[test]
    fn the_grid_holds_every_day_of_its_month_once_in_order() {
        for (year, month) in [(2026, 2), (2024, 2), (2026, 12), (2027, 1), (2026, 3)] {
            let grid = month_grid(date(year, month, 1));
            let flat: Vec<Date> = grid.iter().flatten().copied().collect();
            assert!(
                flat.windows(2)
                    .all(|pair| pair[1] == pair[0].tomorrow().unwrap())
            );
            let in_month = flat
                .iter()
                .filter(|day| day.month() == month && day.year() == year)
                .count();
            assert_eq!(
                in_month,
                usize::try_from(date(year, month, 1).days_in_month()).unwrap(),
                "{year}-{month}"
            );
        }
    }

    #[test]
    fn months_shift_with_the_day_clamped_to_the_new_length() {
        assert_eq!(shift_months(date(2026, 1, 31), 1), date(2026, 2, 28));
        assert_eq!(shift_months(date(2026, 3, 31), -1), date(2026, 2, 28));
        assert_eq!(shift_months(date(2026, 12, 15), 1), date(2027, 1, 15));
        assert_eq!(shift_months(date(2026, 1, 15), -1), date(2025, 12, 15));
        assert_eq!(shift_months(date(2024, 1, 31), 1), date(2024, 2, 29));
    }

    #[test]
    fn the_keyboard_day_carries_the_month_with_it() {
        let mut picker = Picker::closed(date(2026, 12, 9));
        picker.open_on(date(2026, 12, 31));
        assert!(picker.open);
        assert_eq!(picker.month, date(2026, 12, 1));
        picker.move_focus_days(1);
        assert_eq!(picker.focus, date(2027, 1, 1));
        assert_eq!(picker.month, date(2027, 1, 1), "the grid follows the focus");
        picker.move_focus_days(-7);
        assert_eq!(
            (picker.focus, picker.month),
            (date(2026, 12, 25), date(2026, 12, 1))
        );
        picker.focus_week_edge(false);
        assert_eq!(picker.focus, date(2026, 12, 21));
        picker.focus_week_edge(true);
        assert_eq!(picker.focus, date(2026, 12, 27));
        picker.move_months(1);
        assert_eq!(picker.focus, date(2027, 1, 27));
        picker.move_months(-2);
        assert_eq!(picker.focus, date(2026, 11, 27));
        picker.close();
        assert!(!picker.open);
    }
}
