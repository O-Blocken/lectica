use std::collections::HashSet;

use jiff::Timestamp;
use sha2::{Digest, Sha256};

use crate::model::{Lesson, ScheduleEvent, ScheduleSnapshot};

const TZID: &str = "Europe/Copenhagen";

/// Render a schedule and optional change events as RFC 5545 iCalendar text.
/// `dtstamp` is supplied by the caller so output is deterministic in tests.
pub fn to_ical(
    snapshot: &ScheduleSnapshot,
    changes: &[ScheduleEvent],
    dtstamp: Timestamp,
) -> String {
    let mut output = String::from(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Lectica//Calendar Export//EN\r\nCALSCALE:GREGORIAN\r\nBEGIN:VTIMEZONE\r\nTZID:Europe/Copenhagen\r\nBEGIN:DAYLIGHT\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\nTZNAME:CEST\r\nDTSTART:19700329T020000\r\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r\nEND:DAYLIGHT\r\nBEGIN:STANDARD\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nTZNAME:CET\r\nDTSTART:19701025T030000\r\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n",
    );
    let stamp = dtstamp.strftime("%Y%m%dT%H%M%SZ").to_string();
    for lesson in &snapshot.lessons {
        append_event(&mut output, lesson, &stamp, lesson.is_cancelled());
    }
    let mut emitted_cancellations = HashSet::new();
    for change in changes {
        if let ScheduleEvent::LessonCancelled { lesson } = change
            && !snapshot
                .lessons
                .iter()
                .any(|current| current.id == lesson.id)
            && emitted_cancellations.insert(&lesson.id)
        {
            append_event(&mut output, lesson, &stamp, true);
        }
    }
    output.push_str("END:VCALENDAR\r\n");
    output
}

fn append_event(output: &mut String, lesson: &Lesson, stamp: &str, cancelled: bool) {
    let digest = Sha256::digest(lesson.id.0.as_bytes());
    let uid = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    output.push_str("BEGIN:VEVENT\r\n");
    push_line(output, &format!("UID:{uid}@lectica"));
    push_line(output, &format!("DTSTAMP:{stamp}"));
    push_line(
        output,
        &format!(
            "DTSTART;TZID={TZID}:{}",
            lesson.time.start.strftime("%Y%m%dT%H%M%S")
        ),
    );
    push_line(
        output,
        &format!(
            "DTEND;TZID={TZID}:{}",
            lesson.time.end.strftime("%Y%m%dT%H%M%S")
        ),
    );
    push_line(output, &format!("SUMMARY:{}", escape(&lesson.subject)));
    if !lesson.rooms.is_empty() {
        push_line(
            output,
            &format!("LOCATION:{}", escape(&lesson.rooms.join(", "))),
        );
    }
    let mut description = lesson.teachers.join(", ");
    if let Some(note) = &lesson.note {
        if !description.is_empty() {
            description.push('\n');
        }
        description.push_str(note);
    }
    if !description.is_empty() {
        push_line(output, &format!("DESCRIPTION:{}", escape(&description)));
    }
    if cancelled {
        push_line(output, "STATUS:CANCELLED");
    }
    output.push_str("END:VEVENT\r\n");
}

fn escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace("\r\n", "\\n")
        .replace(['\r', '\n'], "\\n")
}

fn push_line(output: &mut String, line: &str) {
    let mut octets = 0;
    for character in line.chars() {
        let width = character.len_utf8();
        if octets + width > 75 {
            output.push_str("\r\n ");
            octets = 1;
        }
        output.push(character);
        octets += width;
    }
    output.push_str("\r\n");
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;
    use crate::model::{LessonId, LessonStatus, TimeRange};

    fn lesson(day: i8, status: LessonStatus, note: Option<String>) -> Lesson {
        let date = date(2026, 3, day);
        Lesson {
            id: LessonId("synthetic-studica-id".into()),
            subject: "Dansk, æøå".into(),
            time: TimeRange::new(date.at(1, 0, 0, 0), date.at(2, 0, 0, 0)),
            rooms: vec!["A;1".into()],
            teachers: vec!["AB".into()],
            status,
            note,
            has_homework: false,
        }
    }

    fn snapshot(lessons: Vec<Lesson>) -> ScheduleSnapshot {
        ScheduleSnapshot {
            from: date(2026, 3, 1),
            to: date(2026, 10, 31),
            lessons,
            calendar_events: Vec::new(),
            exams: Vec::new(),
        }
    }

    #[test]
    fn exports_empty_snapshot_with_timezone() {
        let output = to_ical(&snapshot(Vec::new()), &[], Timestamp::UNIX_EPOCH);
        assert!(output.contains("TZID:Europe/Copenhagen\r\n"));
        assert!(output.contains("RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r\n"));
        assert!(output.contains("RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r\n"));
        assert!(output.ends_with("END:VCALENDAR\r\n"));
    }

    #[test]
    fn exports_dst_transition_days_and_cancelled_lessons() {
        let lessons = [
            lesson(29, LessonStatus::Normal, None),
            lesson(25, LessonStatus::Cancelled, None),
        ];
        let output = to_ical(&snapshot(lessons.into()), &[], Timestamp::UNIX_EPOCH);
        assert!(output.contains("DTSTART;TZID=Europe/Copenhagen:20260329T010000\r\n"));
        assert!(output.contains("DTSTART;TZID=Europe/Copenhagen:20260325T010000\r\n"));
        assert!(output.contains("STATUS:CANCELLED\r\n"));
        assert!(!output.contains("synthetic-studica-id"));
    }

    #[test]
    fn escapes_danish_text_and_folds_long_utf8_lines() {
        let note = format!("{}\nroom,other;\\", "æøå".repeat(60));
        let output = to_ical(
            &snapshot(vec![lesson(29, LessonStatus::Normal, Some(note))]),
            &[],
            Timestamp::UNIX_EPOCH,
        );
        assert!(output.contains("SUMMARY:Dansk\\, æøå\r\n"));
        assert!(output.contains("LOCATION:A\\;1\r\n"));
        let unfolded = output.replace("\r\n ", "");
        assert!(unfolded.contains("DESCRIPTION:AB"));
        assert!(unfolded.contains("\\nroom\\,other\\;\\\\"));
        for line in output.split("\r\n").filter(|line| !line.is_empty()) {
            assert!(
                line.len() <= 75,
                "folded line contains {} octets",
                line.len()
            );
        }
        assert!(output.contains("\r\n "));
        assert!(!output.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn repeated_cancellations_emit_one_event_with_a_unique_uid() {
        let cancelled = lesson(29, LessonStatus::Normal, None);
        let output = to_ical(
            &snapshot(Vec::new()),
            &[
                ScheduleEvent::LessonCancelled {
                    lesson: cancelled.clone(),
                },
                ScheduleEvent::LessonCancelled { lesson: cancelled },
            ],
            Timestamp::UNIX_EPOCH,
        );
        assert_eq!(output.matches("BEGIN:VEVENT").count(), 1);
        assert_eq!(output.matches("UID:").count(), 1);
    }

    #[test]
    fn includes_removed_cancelled_lesson_from_change_state() {
        let previous = snapshot(vec![lesson(29, LessonStatus::Normal, None)]);
        let current = snapshot(Vec::new());
        let changes = crate::diff::diff(&previous, &current);
        let output = to_ical(&current, &changes, Timestamp::UNIX_EPOCH);
        assert!(output.contains("STATUS:CANCELLED\r\n"));
        assert_eq!(output.matches("BEGIN:VEVENT").count(), 1);
    }
}
