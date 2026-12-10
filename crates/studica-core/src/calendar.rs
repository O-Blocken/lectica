use std::collections::HashSet;

use jiff::Timestamp;
use sha2::{Digest, Sha256};

use crate::model::{CalendarEvent, Exam, Lesson, ScheduleEvent, ScheduleSnapshot};

const TZID: &str = "Europe/Copenhagen";

/// Render a schedule and optional change events as RFC 5545 iCalendar text.
///
/// Lessons and exam activities become timed events in `Europe/Copenhagen` (the file carries
/// the matching `VTIMEZONE`, so importers apply daylight saving themselves); school calendar
/// events become all-day events. UIDs are hashes of the Studica ids, so importing a newer
/// export updates events instead of duplicating them; the file holds no student name or other
/// personal identifier. `dtstamp` is supplied by the caller so output is deterministic in
/// tests; it also drives `SEQUENCE` (minutes since the epoch) so calendars accept each newer
/// export as an update.
pub fn to_ical(
    snapshot: &ScheduleSnapshot,
    changes: &[ScheduleEvent],
    dtstamp: Timestamp,
) -> String {
    let mut output = String::from(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Lectica//Calendar Export//EN\r\nCALSCALE:GREGORIAN\r\nBEGIN:VTIMEZONE\r\nTZID:Europe/Copenhagen\r\nBEGIN:DAYLIGHT\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\nTZNAME:CEST\r\nDTSTART:19700329T020000\r\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r\nEND:DAYLIGHT\r\nBEGIN:STANDARD\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nTZNAME:CET\r\nDTSTART:19701025T030000\r\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n",
    );
    let stamp = dtstamp.strftime("%Y%m%dT%H%M%SZ").to_string();
    let sequence = (dtstamp.as_second() / 60).max(0);
    for lesson in &snapshot.lessons {
        append_event(&mut output, lesson, &stamp, sequence, lesson.is_cancelled());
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
            append_event(&mut output, lesson, &stamp, sequence, true);
        }
    }
    for event in &snapshot.calendar_events {
        append_school_event(&mut output, event, &stamp, sequence);
    }
    for exam in &snapshot.exams {
        append_exam(&mut output, exam, &stamp, sequence);
    }
    output.push_str("END:VCALENDAR\r\n");
    output
}

fn uid(kind: &str, id: &str) -> String {
    let digest = Sha256::digest(format!("{kind}{id}").as_bytes());
    // 128 bits keep the UID on one unfolded line and are plenty to avoid collisions.
    let hex = digest
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("{hex}@lectica")
}

fn append_school_event(output: &mut String, event: &CalendarEvent, stamp: &str, sequence: i64) {
    output.push_str("BEGIN:VEVENT\r\n");
    push_line(output, &format!("UID:{}", uid("event:", &event.id.0)));
    push_line(output, &format!("DTSTAMP:{stamp}"));
    push_line(output, &format!("SEQUENCE:{sequence}"));
    push_line(
        output,
        &format!("DTSTART;VALUE=DATE:{}", event.start_date.strftime("%Y%m%d")),
    );
    // An all-day DTEND is exclusive.
    let end = event.end_date.tomorrow().unwrap_or(event.end_date);
    push_line(
        output,
        &format!("DTEND;VALUE=DATE:{}", end.strftime("%Y%m%d")),
    );
    push_line(output, &format!("SUMMARY:{}", escape(&event.title)));
    push_line(output, "TRANSP:TRANSPARENT");
    output.push_str("END:VEVENT\r\n");
}

fn append_exam(output: &mut String, exam: &Exam, stamp: &str, sequence: i64) {
    for (index, activity) in exam.activities.iter().enumerate() {
        output.push_str("BEGIN:VEVENT\r\n");
        push_line(
            output,
            &format!("UID:{}", uid("exam:", &format!("{}:{index}", exam.id.0))),
        );
        push_line(output, &format!("DTSTAMP:{stamp}"));
        push_line(output, &format!("SEQUENCE:{sequence}"));
        push_line(
            output,
            &format!(
                "DTSTART;TZID={TZID}:{}",
                activity.time.start.strftime("%Y%m%dT%H%M%S")
            ),
        );
        push_line(
            output,
            &format!(
                "DTEND;TZID={TZID}:{}",
                activity.time.end.strftime("%Y%m%dT%H%M%S")
            ),
        );
        let subject = if exam.subject.is_empty() {
            "Exam"
        } else {
            &exam.subject
        };
        push_line(output, &format!("SUMMARY:{}", escape(subject)));
        push_line(output, "CATEGORIES:EXAM");
        if !exam.examination_rooms.is_empty() {
            push_line(
                output,
                &format!("LOCATION:{}", escape(&exam.examination_rooms.join(", "))),
            );
        }
        output.push_str("END:VEVENT\r\n");
    }
}

fn append_event(output: &mut String, lesson: &Lesson, stamp: &str, sequence: i64, cancelled: bool) {
    output.push_str("BEGIN:VEVENT\r\n");
    push_line(output, &format!("UID:{}", uid("", &lesson.id.0)));
    push_line(output, &format!("DTSTAMP:{stamp}"));
    push_line(output, &format!("SEQUENCE:{sequence}"));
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

    #[test]
    fn exports_exams_and_school_events_with_stable_uids() {
        use crate::model::{
            CalendarEventId, EvaluationForm, ExamActivity, ExamActivityKind, ExamId, ExamType,
        };
        let mut current = snapshot(Vec::new());
        current.calendar_events.push(CalendarEvent {
            id: CalendarEventId("event-1".into()),
            title: "Projektuge".into(),
            start_date: date(2026, 3, 30),
            end_date: date(2026, 3, 31),
        });
        current.exams.push(Exam {
            id: ExamId("exam-1".into()),
            subject: "Matematik".into(),
            exam_type: ExamType::Exam,
            evaluation_form: EvaluationForm::Written,
            examination_rooms: vec!["A1.12".into()],
            preparation_rooms: Vec::new(),
            activities: vec![ExamActivity {
                kind: ExamActivityKind::Exam,
                time: TimeRange::new(
                    date(2026, 3, 30).at(9, 0, 0, 0),
                    date(2026, 3, 30).at(12, 0, 0, 0),
                ),
            }],
        });
        let first = to_ical(&current, &[], Timestamp::UNIX_EPOCH);
        assert!(first.contains("DTSTART;VALUE=DATE:20260330\r\n"));
        assert!(first.contains("DTEND;VALUE=DATE:20260401\r\n"));
        assert!(first.contains("DTSTART;TZID=Europe/Copenhagen:20260330T090000\r\n"));
        assert!(first.contains("SUMMARY:Matematik\r\n"));
        assert!(first.contains("LOCATION:A1.12\r\n"));
        assert_eq!(first.matches("BEGIN:VEVENT").count(), 2);
        let later = to_ical(&current, &[], Timestamp::from_second(7200).unwrap());
        let uids = |text: &str| -> Vec<String> {
            text.lines()
                .filter(|line| line.starts_with("UID:"))
                .map(str::to_owned)
                .collect()
        };
        assert_eq!(uids(&first), uids(&later));
        assert!(later.contains("SEQUENCE:120\r\n"));
        assert!(first.contains("SEQUENCE:0\r\n"));
    }

    #[test]
    fn uids_are_stable_hashes_that_do_not_leak_ids() {
        let current = snapshot(vec![lesson(29, LessonStatus::Normal, None)]);
        let a = to_ical(&current, &[], Timestamp::UNIX_EPOCH);
        let b = to_ical(&current, &[], Timestamp::from_second(86_400).unwrap());
        let uid = |text: &str| {
            text.lines()
                .find(|line| line.starts_with("UID:"))
                .map(str::to_owned)
        };
        assert_eq!(uid(&a), uid(&b));
        let uid = uid(&a).unwrap();
        assert_eq!(uid.len(), "UID:".len() + 32 + "@lectica".len());
        assert!(uid.ends_with("@lectica"));
    }
}
