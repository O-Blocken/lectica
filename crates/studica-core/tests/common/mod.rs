#![allow(dead_code, clippy::unwrap_used)]

use jiff::civil::{Date, DateTime};
use studica_core::{Lesson, LessonId, LessonStatus, ScheduleSnapshot, TimeRange};

pub fn date(value: &str) -> Date {
    value.parse().unwrap()
}

pub fn datetime(value: &str) -> DateTime {
    value.parse().unwrap()
}

pub fn lesson(id: &str, start: &str, end: &str) -> Lesson {
    Lesson {
        id: LessonId(id.to_owned()),
        subject: "Matematik A".to_owned(),
        time: TimeRange::new(datetime(start), datetime(end)),
        rooms: vec!["214".to_owned()],
        teachers: vec!["ABC".to_owned()],
        status: LessonStatus::Normal,
        note: None,
        has_homework: false,
    }
}

pub fn snapshot(from: &str, to: &str, lessons: Vec<Lesson>) -> ScheduleSnapshot {
    ScheduleSnapshot {
        from: date(from),
        to: date(to),
        lessons,
        calendar_events: Vec::new(),
        exams: Vec::new(),
    }
}
