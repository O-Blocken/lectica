//! Obviously fake demo data that drives the UI until the Studica API is mapped: one school week
//! in the shape of `studica_core::model`, a change log exercising every `ScheduleEvent`
//! variant, and a placeholder QR bit matrix. Subjects are generic, teachers are three-letter
//! initials, and no real names appear anywhere.

use crate::app::ChangeEntry;
use jiff::Span;
use jiff::civil::{Date, DateTime, datetime};
use studica_core::model::{
    Lesson, LessonId, LessonStatus, ScheduleEvent, ScheduleSnapshot, TimeRange,
};

/// The fixed "now" of every headless snapshot: Wednesday of ISO week 50, mid-morning, so the
/// 10:05 Matematik A lesson is the current one.
pub fn fixed_now() -> DateTime {
    datetime(2026, 12, 9, 10, 20, 0, 0)
}

/// Monday of the week [`fixed_now`] falls in.
#[cfg(test)]
pub fn fixed_monday() -> Date {
    jiff::civil::date(2026, 12, 7)
}

/// A demo week plus the changes that "were detected" in the days before `now`.
pub struct Demo {
    pub snapshot: ScheduleSnapshot,
    pub changes: Vec<ChangeEntry>,
}

/// The four module slots of the demo school day.
const MODULES: [((i8, i8), (i8, i8)); 4] = [
    ((8, 15), (9, 45)),
    ((10, 5), (11, 35)),
    ((12, 10), (13, 40)),
    ((13, 55), (15, 25)),
];

struct Spec {
    day: i32,
    module: usize,
    subject: &'static str,
    room: &'static str,
    teacher: &'static str,
    note: Option<&'static str>,
    homework: bool,
}

const fn spec(
    day: i32,
    module: usize,
    subject: &'static str,
    room: &'static str,
    teacher: &'static str,
) -> Spec {
    Spec {
        day,
        module,
        subject,
        room,
        teacher,
        note: None,
        homework: false,
    }
}

impl Spec {
    const fn note(mut self, note: &'static str) -> Self {
        self.note = Some(note);
        self
    }
    const fn homework(mut self) -> Self {
        self.homework = true;
        self
    }
}

fn at(day: Date, (h, m): (i8, i8)) -> DateTime {
    day.at(h, m, 0, 0)
}

fn shift(day: Date, days: i32) -> Date {
    day.checked_add(Span::new().days(days)).unwrap_or(day)
}

pub fn lesson_id(day: i32, module: usize) -> LessonId {
    LessonId(format!("demo-{day}-{module}"))
}

fn lesson_from(monday: Date, s: &Spec) -> Lesson {
    let day = shift(monday, s.day);
    let (start, end) = MODULES.get(s.module).copied().unwrap_or(MODULES[0]);
    Lesson {
        id: lesson_id(s.day, s.module),
        subject: s.subject.to_owned(),
        time: TimeRange::new(at(day, start), at(day, end)),
        rooms: vec![s.room.to_owned()],
        teachers: vec![s.teacher.to_owned()],
        status: LessonStatus::Normal,
        note: s.note.map(str::to_owned),
        has_homework: s.homework,
    }
}

fn ago(now: DateTime, minutes: i64) -> DateTime {
    now.checked_sub(Span::new().minutes(minutes)).unwrap_or(now)
}

/// Builds the demo week starting at `monday`, with change timestamps measured back from `now`.
pub fn build(monday: Date, now: DateTime) -> Demo {
    let specs = [
        // Monday
        spec(0, 0, "Dansk A", "A101", "KLM").note("Medbring novellen udskrevet."),
        spec(0, 1, "Matematik A", "214", "ABC").homework(),
        spec(0, 2, "Engelsk B", "B12", "GHI"),
        spec(0, 3, "Kemi C", "Lab 2", "JKL"),
        // Tuesday
        spec(1, 0, "Fysik B", "Lab 2", "DEF"),
        spec(1, 1, "Historie B", "112", "MNO"),
        spec(1, 2, "Matematik A", "214", "ABC"),
        // Wednesday
        spec(2, 0, "Dansk A", "A101", "KLM"),
        spec(2, 1, "Matematik A", "214", "ABC")
            .note("Opgave 4.12–4.18. Medbring lommeregner.")
            .homework(),
        spec(2, 2, "Fysik B", "C04", "DEF")
            .note("Forsøg: pendul. Husk kittel.")
            .homework(),
        spec(2, 3, "Idræt C", "Hal 1", "PQR"),
        // Thursday
        spec(3, 0, "Engelsk B", "B12", "GHI"),
        spec(3, 1, "Kemi C", "Lab 2", "JKL"),
        spec(3, 2, "Dansk A", "A101", "KLM"),
        spec(3, 3, "Matematik A", "214", "ABC")
            .note("Ekstra modul før prøven.")
            .homework(),
        // Friday
        spec(4, 0, "Fysik B", "Lab 2", "DEF"),
        spec(4, 1, "Historie B", "112", "STU"),
        spec(4, 2, "Kemi C", "Lab 2", "JKL"),
    ];
    let mut lessons: Vec<Lesson> = specs.iter().map(|s| lesson_from(monday, s)).collect();

    // Tuesday's English lesson starts 15 minutes late; Thursday's Kemi C is cancelled.
    let tue_english = Lesson {
        id: lesson_id(1, 3),
        subject: "Engelsk B".to_owned(),
        time: TimeRange::new(
            at(shift(monday, 1), (14, 10)),
            at(shift(monday, 1), (15, 40)),
        ),
        rooms: vec!["B12".to_owned()],
        teachers: vec!["GHI".to_owned()],
        status: LessonStatus::Normal,
        note: None,
        has_homework: false,
    };
    lessons.push(tue_english);
    for l in &mut lessons {
        if l.id == lesson_id(3, 1) {
            l.status = LessonStatus::Cancelled;
        }
    }
    lessons.sort_by(|a, b| a.time.start.cmp(&b.time.start).then(a.id.cmp(&b.id)));

    let find = |day: i32, module: usize| -> Option<Lesson> {
        let id = lesson_id(day, module);
        lessons.iter().find(|l| l.id == id).cloned()
    };
    let entry = |minutes_ago: i64, event: Option<ScheduleEvent>| {
        event.map(|event| ChangeEntry {
            detected_at: ago(now, minutes_ago),
            event,
        })
    };
    let strings = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();

    let changes: Vec<ChangeEntry> = [
        entry(
            138,
            find(2, 2).map(|lesson| ScheduleEvent::RoomChanged {
                lesson,
                from: strings(&["B12"]),
                to: strings(&["C04"]),
            }),
        ),
        entry(
            138,
            find(2, 2).map(|lesson| ScheduleEvent::NoteUpdated {
                lesson,
                from: None,
                to: Some("Forsøg: pendul. Husk kittel.".to_owned()),
            }),
        ),
        entry(
            1053,
            find(3, 1).map(|lesson| ScheduleEvent::LessonCancelled { lesson }),
        ),
        entry(
            1053,
            find(3, 3).map(|lesson| ScheduleEvent::LessonAdded { lesson }),
        ),
        entry(
            1053,
            find(2, 1).map(|lesson| ScheduleEvent::NoteUpdated {
                lesson,
                from: Some("Opgave 4.12–4.15.".to_owned()),
                to: Some("Opgave 4.12–4.18. Medbring lommeregner.".to_owned()),
            }),
        ),
        entry(
            2590,
            find(1, 3).map(|lesson| ScheduleEvent::TimeShifted {
                from: TimeRange::new(
                    at(shift(monday, 1), MODULES[3].0),
                    at(shift(monday, 1), MODULES[3].1),
                ),
                to: lesson.time,
                lesson,
            }),
        ),
        entry(
            2760,
            find(4, 1).map(|lesson| ScheduleEvent::TeacherChanged {
                lesson,
                from: strings(&["MNO"]),
                to: strings(&["STU"]),
            }),
        ),
        entry(
            3015,
            find(0, 0).map(|lesson| ScheduleEvent::NoteUpdated {
                lesson,
                from: None,
                to: Some("Medbring novellen udskrevet.".to_owned()),
            }),
        ),
    ]
    .into_iter()
    .flatten()
    .collect();

    Demo {
        snapshot: ScheduleSnapshot {
            from: monday,
            to: shift(monday, 4),
            lessons,
        },
        changes,
    }
}

/// A placeholder 33×33 QR-shaped bit matrix (finder, timing and alignment patterns plus
/// pseudo-random data). It does not encode anything and will not scan; `mitid-auth` supplies
/// the real matrix.
pub fn fake_qr() -> Vec<Vec<bool>> {
    const N: usize = 33;
    let mut grid = vec![vec![false; N]; N];
    let mut seed: u32 = 0x2f6e_2b1d;
    for row in grid.iter_mut() {
        for cell in row.iter_mut() {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            *cell = seed & 0b100 != 0;
        }
    }
    let mut stamp = |x0: usize, y0: usize, size: usize, f: fn(usize, usize, usize) -> bool| {
        for dy in 0..size {
            for dx in 0..size {
                if let Some(cell) = grid.get_mut(y0 + dy).and_then(|r| r.get_mut(x0 + dx)) {
                    *cell = f(dx, dy, size);
                }
            }
        }
    };
    let finder = |dx: usize, dy: usize, size: usize| {
        let edge = dx == 0 || dy == 0 || dx == size - 1 || dy == size - 1;
        let core = (2..=4).contains(&dx) && (2..=4).contains(&dy);
        edge || core
    };
    let alignment = |dx: usize, dy: usize, size: usize| {
        let edge = dx == 0 || dy == 0 || dx == size - 1 || dy == size - 1;
        edge || (dx == 2 && dy == 2)
    };
    let clear = |_: usize, _: usize, _: usize| false;
    // Separators first, then the finder patterns on top.
    stamp(0, 0, 8, clear);
    stamp(N - 8, 0, 8, clear);
    stamp(0, N - 8, 8, clear);
    stamp(0, 0, 7, finder);
    stamp(N - 7, 0, 7, finder);
    stamp(0, N - 7, 7, finder);
    stamp(N - 9, N - 9, 5, alignment);
    for i in 8..N - 8 {
        if let Some(cell) = grid.get_mut(6).and_then(|r| r.get_mut(i)) {
            *cell = i % 2 == 0;
        }
        if let Some(cell) = grid.get_mut(i).and_then(|r| r.get_mut(6)) {
            *cell = i % 2 == 0;
        }
    }
    grid
}

#[cfg(test)]
mod tests {
    use super::*;
    use studica_core::model::Priority;

    #[test]
    fn demo_week_exercises_every_event_variant() {
        let demo = build(fixed_monday(), fixed_now());
        let mut seen = [false; 6];
        for c in &demo.changes {
            let i = match c.event {
                ScheduleEvent::LessonCancelled { .. } => 0,
                ScheduleEvent::RoomChanged { .. } => 1,
                ScheduleEvent::TimeShifted { .. } => 2,
                ScheduleEvent::LessonAdded { .. } => 3,
                ScheduleEvent::TeacherChanged { .. } => 4,
                ScheduleEvent::NoteUpdated { .. } => 5,
            };
            seen[i] = true;
        }
        assert!(seen.iter().all(|s| *s), "every variant is demoed: {seen:?}");
        assert!(
            demo.changes
                .iter()
                .any(|c| c.event.priority() == Priority::Low)
        );
        assert!(
            demo.changes
                .windows(2)
                .all(|w| w[0].detected_at >= w[1].detected_at),
            "newest first"
        );
    }

    #[test]
    fn demo_lessons_stay_inside_the_week_and_never_overlap() {
        let demo = build(fixed_monday(), fixed_now());
        let snap = &demo.snapshot;
        assert!(
            snap.lessons
                .iter()
                .all(|l| l.time.date() >= snap.from && l.time.date() <= snap.to)
        );
        for pair in snap.lessons.windows(2) {
            if pair[0].time.date() == pair[1].time.date() {
                assert!(pair[0].time.end <= pair[1].time.start, "{pair:?}");
            }
        }
        assert!(
            snap.lessons
                .iter()
                .any(|l| l.time.start <= fixed_now() && fixed_now() < l.time.end)
        );
    }

    #[test]
    fn fake_qr_is_square_with_finder_corners() {
        let qr = fake_qr();
        assert_eq!(qr.len(), 33);
        assert!(qr.iter().all(|r| r.len() == 33));
        assert!(qr[0][0] && qr[0][6] && qr[6][0] && qr[3][3]);
        assert!(!qr[1][1] && !qr[7][7]);
    }
}
