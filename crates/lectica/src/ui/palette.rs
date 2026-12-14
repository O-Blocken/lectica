//! The command palette's view: a modal dialog with a search field over a list of results.
//!
//! The field is an ARIA combobox that keeps keyboard focus; the results are a listbox of options
//! that never take focus, so typing continues while the arrows move the highlight, which the
//! field names as its active descendant (a screen reader reads the highlighted result as it
//! changes). Enter runs it, Escape closes the dialog and focus returns to where it was, Tab
//! cycles between the field and the close button. A press on a result runs it. On the phone
//! layout the dialog fills the screen and a search button in the top bar opens it.
//!
//! What matches and what choosing does lives in [`crate::palette`]; every word here comes from
//! the message catalogs.

use super::theme::{Theme, ThemeMode, radius, space, ty};
use super::widgets::{Glyph, glyph, icon_button, keycap};
use crate::app::{App, Screen, is_palette_shortcut};
use crate::i18n::{self, I18n, Key, k, p};
use crate::palette::{Entry, Kind, option_key};
use rune::{
    Align, AutoComplete, El, HasPopup, Key as RKey, KeyEvent, LiveRegion, Mods, ScrollSpec, Tx,
    col, el, row, text, text_input,
};

/// Key of the dialog.
pub const PANEL_KEY: &str = "palette";
/// Key of the search field.
pub const INPUT_KEY: &str = "palette/input";
/// Key of the results listbox.
pub const LIST_KEY: &str = "palette/list";
/// Key of the close button.
pub const CLOSE_KEY: &str = "palette/close";
/// Key of the phone top bar's search button.
pub const OPEN_KEY: &str = "palette/open";
/// Width of the dialog on a desktop window.
pub const CARD_W: f32 = 560.0;
/// Height the results can take on a desktop window before they scroll.
pub const LIST_MAX_H: f32 = 380.0;
/// Results a Page Up or Page Down moves over.
const PAGE: isize = 6;

fn kind_key(kind: Kind) -> Key {
    match kind {
        Kind::View => k::PALETTE_KIND_VIEW,
        Kind::Action => k::PALETTE_KIND_ACTION,
        Kind::Lesson => k::PALETTE_KIND_LESSON,
        Kind::Assignment => k::PALETTE_KIND_ASSIGNMENT,
        Kind::Homework => k::PALETTE_KIND_HOMEWORK,
        Kind::Grade => k::PALETTE_KIND_GRADE,
        Kind::Exam => k::PALETTE_KIND_EXAM,
    }
}

fn kind_glyph(kind: Kind) -> Glyph {
    match kind {
        Kind::View => Glyph::ChevronRight,
        Kind::Action => Glyph::Zap,
        Kind::Lesson => Glyph::Clock,
        Kind::Assignment => Glyph::ClipboardList,
        Kind::Homework => Glyph::Book,
        Kind::Grade => Glyph::GraduationCap,
        Kind::Exam => Glyph::Note,
    }
}

/// Where the desktop card starts: 96 pt down in a tall window, nearer the top in a short one.
fn card_top(window_h: f32) -> f32 {
    (window_h * 0.16).clamp(CARD_MARGIN, CARD_TOP)
}

/// The phone top bar's search button.
pub fn open_button(s: &App, t: &Theme) -> El {
    row()
        .key(OPEN_KEY)
        .role("button")
        .label(i18n::t(s.tr(), k::PALETTE_OPEN_PHONE))
        .has_popup(HasPopup::Dialog)
        .controls(PANEL_KEY)
        .focusable(true)
        .size(44.0, 44.0)
        .center()
        .radius(22.0)
        .press_fill(t.bg_elevated)
        .child(glyph(Glyph::Search, 22.0, t.text_secondary))
        .on_press(|s: &mut App| s.open_palette())
}

/// The least gap between the card and the window's top and bottom edges on a desktop window.
const CARD_MARGIN: f32 = 16.0;
/// How far from the top the card sits when the window is tall enough.
const CARD_TOP: f32 = 96.0;

/// The placeholder ink: the secondary ink softened to a hint, still 4.5:1 on the card in both
/// modes (the light card needs most of the ink).
fn placeholder_ink(t: &Theme) -> rune::Color {
    t.text_secondary.alpha(match t.mode {
        ThemeMode::Dark => 0.8,
        ThemeMode::Light => 0.95,
    })
}

/// The dialog over the whole window, or nothing while the palette is closed. `window_h` is the
/// window's height in layout points (text zoom included): the desktop card stays inside it and
/// its list gives way before the search field and the footer do.
pub fn overlay(s: &App, t: &Theme, phone: bool, window_h: f32) -> Option<El> {
    if !s.palette.open || s.screen != Screen::Main {
        return None;
    }
    let tr = s.tr();
    let (entries, ranked) = s.palette_results();
    let active = s.palette.active.min(ranked.len().saturating_sub(1));
    let has_results = !ranked.is_empty();
    let query = s.palette.query.text.trim().to_owned();

    let mut field = text_input(&s.palette.query, ty::base(400.0))
        .key(INPUT_KEY)
        .role("combobox")
        .label(i18n::t(tr, k::PALETTE_INPUT_LABEL))
        .single_line()
        .placeholder(i18n::t(tr, k::PALETTE_PLACEHOLDER), placeholder_ink(t))
        .caret_color(t.accent_primary)
        .color(t.text_primary)
        .auto_complete(AutoComplete::List)
        .has_popup(HasPopup::Listbox)
        .expanded(has_results)
        .on_edit(|s: &mut App| &mut s.palette.query)
        // A new query starts at its best result.
        .on_input_change(|s: &mut App, _: &mut Tx| s.palette.active = 0)
        .on_input_key(input_key)
        .on_submit(|s: &mut App, tx: &mut Tx| s.run_palette_active(tx))
        .grow(1.0)
        .min_w(0.0)
        .h(40.0)
        .py(10.0)
        .no_focus_ring()
        .autofocus();
    if has_results {
        field = field
            .controls(LIST_KEY)
            .active_descendant(option_key(active));
    }

    let header = row()
        .w_full()
        .center_y()
        .gap(space::S3)
        .px(space::S4)
        .py(space::S2)
        .child(glyph(Glyph::Search, 18.0, t.text_secondary))
        .child(field)
        .child(
            icon_button(
                t,
                CLOSE_KEY,
                &i18n::t(tr, k::PALETTE_CLOSE),
                Glyph::Close,
                if phone { 44.0 } else { 32.0 },
            )
            .on_press(|s: &mut App| s.close_palette()),
        );

    let body = if has_results {
        let total = ranked.len();
        let mut list = col()
            .key(LIST_KEY)
            .role("listbox")
            .label(i18n::t(tr, k::PALETTE_LIST_LABEL))
            .preserve_focus_on_press(true)
            .w_full()
            .px(space::S2)
            .py(space::S2)
            .gap(2.0)
            .scroll(ScrollSpec::default());
        list = if phone {
            list.grow(1.0).min_h(0.0)
        } else {
            // Up to LIST_MAX_H, less when the card has to fit a short window.
            list.max_h(LIST_MAX_H).shrink().min_h(0.0)
        };
        for (position, &index) in ranked.iter().enumerate() {
            list = list.child(option(
                s,
                t,
                position,
                total,
                &entries[index],
                position == active,
                phone,
            ));
        }
        list
    } else {
        col()
            .w_full()
            .px(space::S6)
            .py(space::S6)
            .grow(if phone { 1.0 } else { 0.0 })
            .child(
                text(i18n::fmt(tr, k::PALETTE_EMPTY, &[("query", &query)]))
                    .key("palette/empty")
                    .font(ty::base(400.0))
                    .color(t.text_secondary)
                    .wrap(),
            )
    };

    let status = if query.is_empty() {
        String::new()
    } else {
        i18n::count(tr, p::PALETTE_RESULTS, ranked.len() as u64, &[])
    };
    let mut footer = row()
        .w_full()
        .gap(space::S3)
        .px(space::S4)
        .py(space::S2)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border_subtle)
        .child(
            text(status)
                .key("palette/status")
                // The count is spoken as the query narrows the list, while focus stays put.
                .live_region(LiveRegion::Polite)
                .font(ty::sm(500.0))
                .color(t.text_secondary)
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        );
    if !phone {
        footer = footer.child(
            text(i18n::t(tr, k::PALETTE_HINT))
                .key("palette/hint")
                .font(ty::sm(400.0))
                .color(t.text_secondary)
                .wrap()
                .max_w(CARD_W * 0.6),
        );
    }

    let mut card = col()
        .key(PANEL_KEY)
        .role("dialog")
        .label(i18n::t(tr, k::PALETTE_TITLE))
        .modal(true, |s: &mut App| s.close_palette())
        .w_full()
        .fill(t.bg_surface)
        .child(header)
        .child(el().w_full().h(1.0).fill(t.border_subtle).a11y_hidden())
        .child(body)
        .child(footer);
    // A short window (or a large text size) shrinks the list, never the field or the footer.
    let top = if phone { 0.0 } else { card_top(window_h) };
    card = if phone {
        card.h_full()
    } else {
        card.max_w(CARD_W)
            .max_h((window_h - top - CARD_MARGIN).max(0.0))
            .radius(radius::LG)
            .border(1.0, t.border_subtle)
            .shadow(0.0, 24.0, rune::Color::BLACK.alpha(0.5))
            .clip_rounded(radius::LG)
    };

    let place = col()
        .key("palette/place")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .items_center()
        .pt(top)
        .px(if phone { 0.0 } else { space::S4 })
        .child(card);
    Some(
        el().key("palette/overlay")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .child(
                el().key("palette/scrim")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .fill(t.scrim),
            )
            .child(place),
    )
}

/// One result: a glyph, the title with its detail line, and the key cap or kind on the right.
/// The row's accessible name carries all of it, so the visible pieces stay out of the tree.
fn option(
    s: &App,
    t: &Theme,
    position: usize,
    total: usize,
    entry: &Entry,
    active: bool,
    phone: bool,
) -> El {
    let tr: &I18n = s.tr();
    let kind = i18n::t(tr, kind_key(entry.kind));
    let label = if entry.detail.is_empty() {
        i18n::fmt(
            tr,
            k::PALETTE_OPTION_PLAIN,
            &[("title", &entry.title), ("kind", &kind)],
        )
    } else {
        i18n::fmt(
            tr,
            k::PALETTE_OPTION,
            &[
                ("title", &entry.title),
                ("kind", &kind),
                ("detail", &entry.detail),
            ],
        )
    };
    let mut words = col().gap(2.0).grow(1.0).min_w(0.0).child(
        text(entry.title.clone())
            .font(ty::base(600.0))
            .color(t.text_primary)
            .wrap()
            .a11y_hidden(),
    );
    if !entry.detail.is_empty() {
        words = words.child(
            text(entry.detail.clone())
                .font(ty::sm(400.0))
                .color(t.text_secondary)
                .wrap()
                .a11y_hidden(),
        );
    }
    let target = entry.target.clone();
    let mut item = row()
        .key(option_key(position))
        .role("option")
        .label(label)
        .position_in_set(position + 1, total)
        .focus_selected(active)
        .w_full()
        .gap(space::S3)
        .px(space::S3)
        .py(space::S2)
        .min_h(48.0)
        .center_y()
        .radius(radius::MD)
        .fill(if active {
            t.accent_primary.alpha(0.16)
        } else {
            rune::Color::TRANSPARENT
        })
        .on_hover_change(move |s: &mut App, over: bool, _: &mut Tx| {
            if over {
                s.palette.active = position;
            }
        })
        .on_press_tx(move |s: &mut App, tx: &mut Tx| s.run_palette_target(&target, tx))
        .child(
            row()
                .size(28.0, 28.0)
                .center()
                .radius(radius::MD)
                .fill(t.bg_elevated)
                .a11y_hidden()
                .child(glyph(
                    kind_glyph(entry.kind),
                    16.0,
                    if active {
                        t.accent_primary
                    } else {
                        t.text_secondary
                    },
                )),
        )
        .child(words);
    // Key caps are keyboard shortcuts: a phone has no keyboard to press them on.
    if !entry.hint.is_empty() && !phone {
        item = item.child(row().a11y_hidden().child(keycap(t, &entry.hint)));
    }
    // The kind wraps within its box and never pushes past the row's edge (Ukrainian
    // "Домашнє завдання" is two words wider than the box).
    item.child(
        text(kind)
            .font(ty::xs(500.0))
            .color(t.text_secondary)
            .wrap()
            .align(Align::End)
            .max_w(if phone { 84.0 } else { 96.0 })
            .min_w(0.0)
            .shrink()
            .a11y_hidden(),
    )
}

/// The field's keyboard: Down and Up move the highlight (round the ends), Page Down and Page Up
/// jump, and the shortcut that opened the palette closes it. Everything else, Return and Escape
/// included, goes on as for any field and dialog.
fn input_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if is_palette_shortcut(ev) {
        s.close_palette();
        return true;
    }
    if ev.mods != Mods::default() {
        return false;
    }
    let step = match ev.key {
        RKey::Down => 1,
        RKey::Up => -1,
        RKey::PageDown => PAGE,
        RKey::PageUp => -PAGE,
        _ => return false,
    };
    if let Some(key) = s.palette_move(step) {
        tx.scroll_into_view(key);
    }
    true
}
