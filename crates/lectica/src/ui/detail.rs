//! Lesson detail slide-over (DESIGN §6.2): notes, homework flag, teachers and the change
//! history of one lesson, without leaving the grid. Escape, the close button or a click on the
//! dimmed area dismisses it; while it is open the rest of the window is inert.

use super::changes::{describe, when_detected};
use super::theme::{Theme, radius, space, ty};
use super::widgets::{Glyph, badge, eyebrow_at, glyph, icon_button, muted_badge, rule};
use crate::app::App;
use crate::timeline::{self, Marks};
use rune::{El, ScrollSpec, col, el, row, text};
use studica_core::model::Lesson;

pub const PANEL_W: f32 = 380.0;
pub const CLOSE_SIZE: f32 = 32.0;

/// The dimmed backdrop plus the panel, or nothing when no lesson is selected.
pub fn slide_over(s: &App, t: &Theme) -> Option<El> {
    let lesson = s.selected_lesson()?;
    Some(
        el().key("detail/overlay")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .child(
                el().key("detail/scrim")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .fill(t.scrim),
            )
            .child(panel(s, t, lesson)),
    )
}

fn panel(s: &App, t: &Theme, lesson: &Lesson) -> El {
    let events = s.events();
    let marks = Marks::for_lesson(&lesson.id, &events);
    let cancelled = lesson.is_cancelled() || marks.cancelled;

    let mut chips: Vec<El> = Vec::new();
    let mut push = |b: El| chips.push(b);
    if cancelled {
        push(badge(
            "Cancelled",
            t.status_cancelled,
            t.status_cancelled_text,
        ));
    }
    if marks.added {
        push(badge("NEW", t.status_added, t.status_added_text));
    }
    if let Some(d) = &marks.room_delta {
        push(badge(
            &format!("Room {d}"),
            t.status_changed,
            t.status_changed_text,
        ));
    }
    if let Some(d) = &marks.time_delta {
        push(badge(d, t.status_changed, t.status_changed_text));
    }
    if let Some(d) = &marks.teacher_delta {
        push(muted_badge(t, &format!("Teacher: {d}")));
    }
    if marks.note_updated {
        push(muted_badge(t, "Note updated"));
    }

    let any_badge = !chips.is_empty();
    // The chips are a visual summary; the dialog's description and the history list say the same
    // in words, so the chips stay out of the accessibility tree.
    let badges = row().a11y_hidden().gap(space::S2).children(chips);
    let mut said = Vec::new();
    if cancelled {
        said.push("cancelled".to_owned());
    }
    said.extend(marks.spoken());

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
                    text(format!(
                        "{}, {} {}",
                        timeline::long_weekday(lesson.time.date()),
                        timeline::short_month(lesson.time.date()),
                        lesson.time.date().day()
                    ))
                    .font(ty::sm(500.0))
                    .color(t.text_secondary),
                ),
        )
        .child(
            // 32 px square: above the 28 px minimum hit target, and it never shrinks in the row.
            icon_button(
                t,
                "detail/close",
                "Close details (Esc)",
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
            t,
            "Time",
            timeline::clock_range(&lesson.time),
            Glyph::Clock,
        ))
        .child(fact(t, "Room", timeline::rooms(&lesson.rooms), Glyph::Pin))
        .child(fact(
            t,
            if lesson.teachers.len() == 1 {
                "Teacher"
            } else {
                "Teachers"
            },
            timeline::teachers(&lesson.teachers),
            Glyph::User,
        ));

    let note = section(
        t,
        "Note",
        match &lesson.note {
            Some(n) => text(n.clone())
                .font(ty::base(400.0))
                .color(t.text_primary)
                .wrap(),
            None => text("No note for this lesson.")
                .font(ty::sm(400.0))
                .color(t.text_secondary),
        },
    );

    let homework = section(
        t,
        "Homework",
        if lesson.has_homework {
            row()
                .gap(space::S2)
                .child(glyph(Glyph::Book, 15.0, t.homework_text))
                .child(
                    col()
                        .gap(2.0)
                        .child(
                            text("Homework attached")
                                .font(ty::base(600.0))
                                .color(t.homework_text),
                        )
                        .child(
                            text("Details arrive once Studica sync is connected.")
                                .font(ty::sm(400.0))
                                .color(t.text_secondary),
                        ),
                )
        } else {
            row().child(
                text("No homework attached.")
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
        .label(format!("Lesson details: {}", lesson.subject))
        .description(said.join(", "))
        .focus_return(format!("lesson/{id}"))
        .modal(true, |s: &mut App| {
            s.close_detail();
        })
        .pin(None, Some(0.0), Some(0.0), Some(0.0))
        .w(PANEL_W)
        .fill(t.bg_surface)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border_subtle)
        .shadow(0.0, 24.0, rune::Color::BLACK.alpha(0.5))
        .scroll(ScrollSpec::default())
        .child(body)
}

fn fact(t: &Theme, label: &str, value: String, g: Glyph) -> El {
    row()
        .center_y()
        .gap(space::S3)
        .child(
            row()
                .w(86.0)
                .center_y()
                .gap(space::S2)
                .child(glyph(g, 14.0, t.text_secondary))
                .child(text(label).font(ty::sm(500.0)).color(t.text_secondary)),
        )
        .child(
            text(value.clone())
                .label(timeline::speakable(&value))
                .font(ty::base(500.0))
                .color(t.text_primary),
        )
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
    let entries = s.history(&lesson.id);
    let mut list = col().role("list").gap(space::S3);
    if entries.is_empty() {
        list = list.child(
            text("No changes detected for this lesson.")
                .font(ty::sm(400.0))
                .color(t.text_secondary),
        );
    }
    for (i, entry) in entries.iter().enumerate() {
        let d = describe(t, &entry.event);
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
                            text(when_detected(s.now, entry.detected_at))
                                .font(ty::xs(500.0))
                                .color(t.text_secondary),
                        ),
                ),
        );
    }
    col()
        .px(space::S6)
        .gap(space::S3)
        .child(eyebrow_at(t, "Change history", 3))
        .child(list)
}
