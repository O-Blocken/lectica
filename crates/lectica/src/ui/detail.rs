//! Lesson detail slide-over (DESIGN §6.2): notes, homework flag, teachers and the change
//! history of one lesson, without leaving the grid. Escape, the close button or a click on the
//! dimmed area dismisses it; while it is open the rest of the window is inert. All wording
//! comes from the message catalogs.

use super::assignments::due_line;
use super::changes::{describe, when_detected};
use super::theme::{Theme, radius, space, ty};
use super::widgets::{
    Glyph, badge, eyebrow_at, glyph, icon_button, linked_text, muted_badge, rule,
};
use crate::app::App;
use crate::i18n::{self, I18n, k};
use crate::timeline::{self, Marks};
use rune::{Direction, El, ScrollSpec, col, el, row, text};
use studica_core::model::{Attachment, Homework, Lesson};

pub const PANEL_W: f32 = 380.0;
pub const CLOSE_SIZE: f32 = 32.0;
/// Height of one attached file's row: the minimum target size of its link.
const FILE_ROW_H: f32 = 24.0;

/// The dimmed backdrop plus the panel, or nothing when no lesson is selected.
/// `phone`: the phone layout, where the panel takes the whole width.
pub fn slide_over(s: &App, t: &Theme, phone: bool) -> Option<El> {
    let lesson = s.selected_lesson()?;
    Some(
        el().key("detail/overlay")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .child(
                el().key("detail/scrim")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .fill(t.scrim),
            )
            .child(panel(s, t, lesson, phone)),
    )
}

fn panel(s: &App, t: &Theme, lesson: &Lesson, phone: bool) -> El {
    let tr = s.tr();
    let events = s.events();
    let marks = Marks::for_lesson(tr, &lesson.id, &events);
    let cancelled = lesson.is_cancelled() || marks.cancelled;

    let mut chips: Vec<El> = Vec::new();
    let mut push = |b: El| chips.push(b);
    if cancelled {
        push(badge(
            &i18n::t(tr, k::CHANGE_CANCELLED),
            t.status_cancelled,
            t.status_cancelled_text,
        ));
    }
    if marks.added {
        push(badge(
            &i18n::t(tr, k::CHANGE_NEW),
            t.status_added,
            t.status_added_text,
        ));
    }
    if let Some(d) = &marks.room_delta {
        push(badge(
            &i18n::fmt(tr, k::CHANGE_ROOM_DELTA, &[("delta", &d)]),
            t.status_changed,
            t.status_changed_text,
        ));
    }
    if let Some(d) = &marks.time_delta {
        push(badge(d, t.status_changed, t.status_changed_text));
    }
    if let Some(d) = &marks.teacher_delta {
        push(muted_badge(
            t,
            &i18n::fmt(tr, k::CHANGE_TEACHER, &[("delta", &d)]),
        ));
    }
    if marks.note_updated {
        push(muted_badge(t, &i18n::t(tr, k::CHANGE_NOTE_UPDATED)));
    }

    let any_badge = !chips.is_empty();
    // The chips are a visual summary; the dialog's description and the history list say the same
    // in words, so the chips stay out of the accessibility tree.
    let badges = row().a11y_hidden().gap(space::S2).children(chips);
    let mut said = Vec::new();
    if cancelled {
        said.push(i18n::t(tr, k::A11Y_CANCELLED));
    }
    said.extend(marks.spoken(tr));

    let mut subject = text(lesson.subject.clone())
        .role("heading")
        .level(2)
        .font(ty::lg(650.0))
        .color(t.text_primary);
    if cancelled {
        subject = subject.strike(0, lesson.subject.len(), Some(t.status_cancelled));
    }
    let header = row()
        .px(space::S6)
        .pt(space::S4)
        .pb(space::S3)
        .gap(space::S3)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(space::S1)
                .child(subject)
                .child(
                    text(timeline::day_title(tr, lesson.time.date()))
                        .font(ty::sm(500.0))
                        .color(t.text_secondary),
                ),
        )
        .child(
            // 32 px square: above the 28 px minimum hit target, and it never shrinks in the row.
            icon_button(
                t,
                "detail/close",
                &i18n::t(tr, k::DETAIL_CLOSE),
                Glyph::Close,
                CLOSE_SIZE,
            )
            .min_w(CLOSE_SIZE)
            .min_h(CLOSE_SIZE)
            .on_press(|s: &mut App| {
                s.close_detail();
            }),
        );

    let facts = col()
        .px(space::S6)
        .gap(space::S3)
        .child(fact(
            tr,
            t,
            &i18n::t(tr, k::LESSON_TIME),
            timeline::ltr(tr, timeline::clock_range(&lesson.time)),
            Glyph::Clock,
        ))
        .child(fact(
            tr,
            t,
            &i18n::t(tr, k::LESSON_ROOM),
            timeline::rooms(&lesson.rooms),
            Glyph::Pin,
        ))
        .child(fact(
            tr,
            t,
            &i18n::t(
                tr,
                if lesson.teachers.len() == 1 {
                    k::LESSON_TEACHER
                } else {
                    k::LESSON_TEACHERS
                },
            ),
            timeline::teachers(&lesson.teachers),
            Glyph::User,
        ));

    let note = section(
        t,
        &i18n::t(tr, k::LESSON_NOTE),
        match &lesson.note {
            Some(n) => linked_text(t, n.clone())
                .dir(Direction::Auto)
                .font(ty::base(400.0))
                .color(t.text_primary)
                .wrap_anywhere(),
            None => text(i18n::t(tr, k::DETAIL_NO_NOTE))
                .font(ty::sm(400.0))
                .color(t.text_secondary),
        },
    );

    let linked: Vec<&Homework> = s
        .homework
        .iter()
        .filter(|h| h.lesson_id.as_ref() == Some(&lesson.id))
        .collect();
    let homework = section(
        t,
        &i18n::t(tr, k::LESSON_HOMEWORK),
        if !linked.is_empty() {
            homework_list(s, t, &linked)
        } else if lesson.has_homework {
            row()
                .gap(space::S2)
                .child(glyph(Glyph::Book, 15.0, t.homework_text))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(i18n::t(tr, k::DETAIL_HOMEWORK_ATTACHED))
                                .font(ty::base(600.0))
                                .color(t.homework_text),
                        )
                        .child(
                            text(i18n::t(tr, k::DETAIL_HOMEWORK_PENDING))
                                .font(ty::sm(400.0))
                                .color(t.text_secondary)
                                .wrap(),
                        ),
                )
        } else {
            row().child(
                text(i18n::t(tr, k::DETAIL_NO_HOMEWORK))
                    .font(ty::sm(400.0))
                    .color(t.text_secondary),
            )
        },
    );

    let history = history(s, t, lesson);

    let mut body = col().w_full().gap(space::S4).pb(space::S6).child(header);
    if any_badge {
        body = body.child(el().px(space::S6).child(badges));
    }
    body = body
        .child(rule(t))
        .child(facts)
        .child(rule(t))
        .child(note)
        .child(homework)
        .child(rule(t))
        .child(history);

    let id = lesson.id.0.clone();
    col()
        .key("detail")
        .role("dialog")
        .label(i18n::fmt(
            tr,
            k::DETAIL_DIALOG_LABEL,
            &[("subject", &lesson.subject)],
        ))
        .description(said.join(", "))
        .focus_return(format!("lesson/{id}"))
        .modal(true, |s: &mut App| {
            s.close_detail();
        })
        .pin(phone.then_some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .w_full()
        .max_w(if phone { f32::MAX } else { PANEL_W })
        .fill(t.bg_surface)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border_subtle)
        .shadow(0.0, 24.0, rune::Color::BLACK.alpha(0.5))
        .scroll(ScrollSpec::default())
        .child(body)
}

fn fact(tr: &I18n, t: &Theme, label: &str, value: String, g: Glyph) -> El {
    row()
        .center_y()
        .gap(space::S3)
        .child(
            // At least 86 pt so the values line up, wider when a label needs it: one long word
            // (Greenlandic "Ilinniartitsisoq") cannot wrap and would run into its value.
            row()
                .min_w(86.0)
                .center_y()
                .gap(space::S2)
                .child(glyph(g, 14.0, t.text_secondary))
                .child(text(label).font(ty::sm(500.0)).color(t.text_secondary)),
        )
        .child(
            text(value.clone())
                .label(timeline::speakable(tr, &value))
                .font(ty::base(500.0))
                .color(t.text_primary)
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        )
}

/// The homework linked to the lesson: its text, whether it is done and when it is due.
fn homework_list(s: &App, t: &Theme, items: &[&Homework]) -> El {
    let tr = s.tr();
    let mut list = col().role("list").w_full().gap(space::S3);
    for (i, h) in items.iter().enumerate() {
        let (status, ink, g, g_ink) = if h.completed {
            (
                i18n::t(tr, k::ASSIGNMENTS_STATUS_DONE),
                t.status_added_text,
                Glyph::CheckCircle,
                t.status_added_text,
            )
        } else {
            (
                i18n::t(tr, k::ASSIGNMENTS_STATUS_TODO),
                t.homework_text,
                Glyph::Book,
                t.homework_text,
            )
        };
        let due = h.due.map(|due| due_line(tr, s.now, Some(due)));
        // Links take focus, so text that has any stays in the accessibility tree and speaks for
        // itself; otherwise the row's label carries it.
        let linked = !crate::links::find(&h.text).is_empty();
        let spoken_text = if linked {
            String::new()
        } else {
            format!("{}. ", h.text)
        };
        let mut body = linked_text(t, h.text.clone())
            .dir(Direction::Auto)
            .font(ty::base(400.0))
            .color(t.text_primary)
            .wrap_anywhere();
        if !linked {
            body = body.a11y_hidden();
        }
        let mut meta = row()
            .gap(space::S2)
            .center_y()
            .child(text(status.clone()).font(ty::sm(600.0)).color(ink));
        if let Some(due) = &due {
            meta = meta.child(
                text(format!("· {due}"))
                    .font(ty::sm(400.0))
                    .color(t.text_secondary)
                    .wrap(),
            );
        }
        let mut spoken = match &due {
            Some(due) => format!("{spoken_text}{status}. {due}"),
            None => format!("{spoken_text}{status}"),
        };
        if !h.attachments.is_empty() {
            spoken = format!("{spoken}. {}", i18n::t(tr, k::ASSIGNMENTS_A11Y_ATTACHMENTS));
        }
        list = list.child(
            row()
                .key(format!("detail/homework/{i}"))
                .role("listitem")
                .label(spoken)
                .w_full()
                .gap(space::S2)
                .child(el().a11y_hidden().child(glyph(g, 15.0, g_ink)))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(body)
                        .child(meta.a11y_hidden())
                        .children(
                            (!h.attachments.is_empty())
                                .then(|| attachment_list(tr, t, &h.attachments)),
                        ),
                ),
        );
    }
    list
}

/// The files attached to one homework entry. A file whose address is known is a link (the
/// whole row, so it is a big enough target) that opens it in the browser; files whose address is
/// not known yet (the cache keeps none, so until the first work sync after a start) are listed
/// as plain text, with a note saying when they open.
fn attachment_list(tr: &I18n, t: &Theme, attachments: &[Attachment]) -> El {
    let mut files = col().w_full().pt(space::S1);
    let mut waiting = false;
    for attachment in attachments {
        let name = if attachment.name.is_empty() {
            i18n::t(tr, k::DETAIL_ATTACHMENT_UNNAMED)
        } else {
            attachment.name.clone()
        };
        let (ink, weight) = if attachment.url.is_some() {
            (t.accent_primary, 500.0)
        } else {
            waiting = true;
            (t.text_secondary, 400.0)
        };
        let mut file = row()
            .w_full()
            .min_h(FILE_ROW_H)
            .center_y()
            .gap(space::S2)
            .child(el().a11y_hidden().child(glyph(Glyph::Paperclip, 14.0, ink)))
            .child(
                text(name.clone())
                    .a11y_hidden()
                    .dir(Direction::Auto)
                    .font(ty::sm(weight))
                    .color(ink)
                    .wrap_anywhere()
                    .grow(1.0)
                    .min_w(0.0),
            );
        file = match &attachment.url {
            // `href` opens the address with `Tx::open_url` and never logs it.
            Some(url) => file
                .href(url.clone())
                .label(name)
                .focusable(true)
                .radius(radius::SM)
                .hover_fill(t.bg_elevated)
                .press_fill(t.border_subtle),
            None => file.label(name),
        };
        files = files.child(file);
    }
    if waiting {
        files = files.child(
            text(i18n::t(tr, k::DETAIL_ATTACHMENT_PENDING))
                .font(ty::sm(400.0))
                .color(t.text_secondary)
                .wrap(),
        );
    }
    files
}

fn section(t: &Theme, title: &str, content: El) -> El {
    col()
        .px(space::S6)
        .gap(space::S2)
        .child(eyebrow_at(t, title, 3))
        .child(
            col()
                .w_full()
                .padding(space::S3)
                .radius(radius::MD)
                .fill(t.bg_base)
                .border(1.0, t.border_subtle)
                .child(content),
        )
}

fn history(s: &App, t: &Theme, lesson: &Lesson) -> El {
    let tr = s.tr();
    let entries = s.history(&lesson.id);
    let mut list = col().role("list").gap(space::S3);
    if entries.is_empty() {
        list = list.child(
            text(i18n::t(tr, k::DETAIL_NO_HISTORY))
                .font(ty::sm(400.0))
                .color(t.text_secondary),
        );
    }
    for (i, entry) in entries.iter().enumerate() {
        let d = describe(tr, t, &entry.event);
        list = list.child(
            row()
                .key(format!("detail/history/{i}"))
                .role("listitem")
                .gap(space::S3)
                .child(
                    row()
                        .size(24.0, 24.0)
                        .center()
                        .radius(12.0)
                        .fill(d.color.alpha(0.16))
                        .child(glyph(d.glyph, 12.0, d.color)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text(d.title).font(ty::sm(600.0)).color(t.text_primary))
                        .child(
                            text(d.detail)
                                .label(d.spoken)
                                .font(ty::sm(400.0))
                                .color(t.text_secondary)
                                .wrap(),
                        )
                        .child(
                            text(when_detected(tr, s.now, entry.detected_at))
                                .font(ty::tabular(ty::xs(500.0)))
                                .color(t.text_secondary),
                        ),
                ),
        );
    }
    col()
        .px(space::S6)
        .gap(space::S3)
        .child(eyebrow_at(t, &i18n::t(tr, k::DETAIL_HISTORY), 3))
        .child(list)
}
