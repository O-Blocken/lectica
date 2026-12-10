//! Rune-owned system tray: native message pumps stay off Lectica's UI thread. Menu and tooltip
//! wording comes from the message catalogs in the language the app state is showing.

use rune_i18n::I18n;

use crate::app::{App, Session};
use crate::i18n::{self, k};
use crate::timeline;
use jiff::civil::DateTime;
use rune::{AppHandle, Tray, TrayError, TrayEvent, TrayIcon, TrayItem, TraySpec};
use studica_core::model::{LessonStatus, ScheduleSnapshot};

#[derive(Debug, Clone, PartialEq, Eq)]
struct TraySignature {
    label: String,
    paused: bool,
    alert: bool,
}

/// Owns the native icon. Callbacks only enqueue work through Rune's thread-safe app handle.
pub struct TrayController {
    tray: Tray,
    signature: Option<TraySignature>,
}

impl TrayController {
    #[cfg_attr(target_os = "android", allow(dead_code))] // tray-only; Android has no tray
    pub fn new(app: AppHandle<App>) -> Result<Self, TrayError> {
        // The first menu predates the app state, so it starts at the OS's preferred languages;
        // the first poll re-renders it in the app's actual locale.
        let tr = i18n::system_translator();
        let next_label = i18n::t(&tr, k::TRAY_NONE_LEFT);
        let callback_app = app.clone();
        let spec = TraySpec::new(crate::APP_ID, i18n::APP_NAME, icon(false))
            .tooltip(next_label.clone())
            .menu(menu(&tr, &next_label, false));
        let tray = Tray::new(spec, move |event| match event {
            TrayEvent::Activate { token } => {
                if let Some(token) = token {
                    callback_app.activate(token);
                } else {
                    callback_app.open();
                }
            }
            TrayEvent::Menu(id) => match id.as_str() {
                "open" => callback_app.open(),
                "sync" => callback_app.update(|app, _| app.request_sync()),
                "pause" => callback_app.update(|app, _| {
                    let paused = !app.settings.notifications_paused;
                    app.set_notifications_paused(paused);
                }),
                "quit" => callback_app.quit(),
                _ => {}
            },
            _ => {}
        })?;
        Ok(Self {
            tray,
            signature: None,
        })
    }

    pub fn update(
        &mut self,
        tr: &I18n,
        snapshot: &ScheduleSnapshot,
        now: DateTime,
        session: Session,
        unseen_high_priority: bool,
        paused: bool,
    ) {
        let signature = TraySignature {
            label: next_class_label(tr, snapshot, now),
            paused,
            alert: session == Session::Expired || unseen_high_priority,
        };
        let previous = self.signature.replace(signature.clone());
        if previous.as_ref() != Some(&signature) {
            self.tray.set_tooltip(signature.label.clone());
            self.tray
                .set_menu(menu(tr, &signature.label, signature.paused));
        }
        if previous.as_ref().map(|old| old.alert) != Some(signature.alert)
            && let Err(error) = self.tray.set_icon(icon(signature.alert))
        {
            tracing::warn!(%error, "tray icon could not be updated");
        }
    }
}

/// Format the tray header and tooltip from today's next non-cancelled lesson:
/// `Next: Matematik A · 10:05 · Lok. 214` / `Næste: …`.
pub fn next_class_label(tr: &I18n, snapshot: &ScheduleSnapshot, now: DateTime) -> String {
    let next = snapshot
        .lessons
        .iter()
        .filter(|lesson| {
            lesson.time.date() == now.date()
                && lesson.time.start > now
                && lesson.status != LessonStatus::Cancelled
        })
        .min_by_key(|lesson| lesson.time.start);
    let Some(lesson) = next else {
        return i18n::t(tr, k::TRAY_NONE_LEFT);
    };
    let rooms = if lesson.rooms.is_empty() {
        "—".to_owned()
    } else {
        lesson.rooms.join(", ")
    };
    i18n::fmt(
        tr,
        k::TRAY_NEXT,
        &[
            ("subject", &lesson.subject),
            ("time", &timeline::clock(lesson.time.start)),
            ("rooms", &rooms),
        ],
    )
}

fn menu(tr: &I18n, next_label: &str, paused: bool) -> Vec<TrayItem> {
    vec![
        TrayItem::action("next", next_label).enabled(false),
        TrayItem::Separator,
        TrayItem::action("open", i18n::fmt(tr, k::TRAY_OPEN, &[])),
        TrayItem::action("sync", i18n::t(tr, k::TRAY_SYNC)),
        TrayItem::check("pause", i18n::t(tr, k::TRAY_PAUSE), paused),
        TrayItem::Separator,
        TrayItem::action("quit", i18n::t(tr, k::TRAY_QUIT)),
    ]
}

/// A small calendar glyph drawn entirely in memory; alert mode adds an amber badge.
fn icon(alert: bool) -> TrayIcon {
    const SIZE: u32 = 32;
    let mut rgba = vec![0_u8; (SIZE * SIZE * 4) as usize];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let calendar = (5..=25).contains(&x)
                && (5..=26).contains(&y)
                && (x <= 6 || x >= 24 || y <= 6 || y >= 25 || (10..=11).contains(&y));
            let binder = (10..=13).contains(&x) || (19..=22).contains(&x);
            let binder = binder && (3..=8).contains(&y);
            let dx = i64::from(x) - 24;
            let dy = i64::from(y) - 24;
            let badge = alert && dx * dx + dy * dy <= 36;
            let (rgb, alpha) = if badge {
                ([245, 158, 11], 255)
            } else if calendar || binder {
                ([235, 238, 245], 255)
            } else {
                ([0, 0, 0], 0)
            };
            let index = ((y * SIZE + x) * 4) as usize;
            rgba[index..index + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], alpha]);
        }
    }
    TrayIcon::rgba(SIZE, SIZE, rgba).template(!alert)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;
    use jiff::civil::datetime;

    fn en() -> I18n {
        i18n::translator()
    }

    fn da() -> I18n {
        let tr = i18n::translator();
        tr.set_locale(tr.find_locale("da").expect("da locale"));
        tr
    }

    #[test]
    fn next_label_uses_subject_time_and_room_in_the_current_language() {
        let data = demo::build(demo::fixed_monday(), demo::fixed_now());
        assert_eq!(
            next_class_label(&en(), &data.snapshot, demo::fixed_now()),
            "Next: Fysik B · 12:10 · Lok. C04"
        );
        assert_eq!(
            next_class_label(&da(), &data.snapshot, demo::fixed_now()),
            "Næste: Fysik B · 12:10 · Lok. C04"
        );
    }

    #[test]
    fn next_label_skips_cancelled_lessons_and_reports_the_end_of_the_day() {
        let mut data = demo::build(demo::fixed_monday(), demo::fixed_now());
        for lesson in &mut data.snapshot.lessons {
            if lesson.id == demo::lesson_id(2, 2) {
                lesson.status = LessonStatus::Cancelled;
            }
        }
        assert_eq!(
            next_class_label(&en(), &data.snapshot, demo::fixed_now()),
            "Next: Idræt C · 13:55 · Lok. Hal 1"
        );
        assert_eq!(
            next_class_label(&en(), &data.snapshot, datetime(2026, 12, 9, 16, 0, 0, 0)),
            "No more classes today"
        );
        assert_eq!(
            next_class_label(&da(), &data.snapshot, datetime(2026, 12, 9, 16, 0, 0, 0)),
            "Ingen flere lektioner i dag"
        );
    }

    #[test]
    fn menu_has_a_disabled_header_and_checkable_pause_action() {
        let items = menu(&en(), "Next: Matematik A · 10:05 · Lok. 214", true);
        assert!(matches!(
            &items[0],
            TrayItem::Action { enabled: false, label, .. }
                if label == "Next: Matematik A · 10:05 · Lok. 214"
        ));
        assert!(items.iter().any(|item| matches!(
            item,
            TrayItem::Check { id, checked: true, .. } if id == "pause"
        )));
        let labels: Vec<&str> = items
            .iter()
            .filter_map(|item| match item {
                TrayItem::Action { label, .. } | TrayItem::Check { label, .. } => {
                    Some(label.as_str())
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            labels,
            [
                "Next: Matematik A · 10:05 · Lok. 214",
                "Open Lectica",
                "Sync Now",
                "Pause Notifications",
                "Quit",
            ]
        );
        let danish_menu = menu(&da(), "Næste: Matematik A · 10:05 · Lok. 214", false);
        let danish: Vec<&str> = danish_menu
            .iter()
            .filter_map(|item| match item {
                TrayItem::Action { label, .. } | TrayItem::Check { label, .. } => {
                    Some(label.as_str())
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            danish,
            [
                "Næste: Matematik A · 10:05 · Lok. 214",
                "Åbn Lectica",
                "Synkroniser nu",
                "Sæt notifikationer på pause",
                "Afslut",
            ]
        );
    }

    #[test]
    fn generated_icons_have_distinct_alert_state() {
        assert_ne!(icon(false), icon(true));
    }
}
