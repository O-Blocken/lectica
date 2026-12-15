use std::collections::HashSet;

use jiff::{Timestamp, civil::Date};
use sha2::{Digest, Sha256};

use crate::model::{
    Assignment, AssignmentStatus, CalendarEvent, Exam, Homework, Lesson, ScheduleEvent,
    ScheduleSnapshot,
};

const TZID: &str = "Europe/Copenhagen";

/// Render a schedule and optional change events as RFC 5545 iCalendar text.
///
/// Lessons and exam activities become timed events in `Europe/Copenhagen` (the file carries
/// the matching `VTIMEZONE`, so importers apply daylight saving themselves); school calendar
/// events become all-day events. UIDs are hashes of the Studica ids, so importing a newer
/// export updates events instead of duplicating them; the file holds no student name or other
/// personal identifier. A lesson's UID is derived from its Studica id alone, so each lesson id
/// is emitted at most once even though the cache deliberately keeps same-window duplicates as
/// diff inputs. `dtstamp` is supplied by the caller so output is deterministic in tests; it
/// also drives `SEQUENCE` (whole minutes since the epoch), which therefore repeats for two
/// exports of the same minute — a limitation, not a guarantee of a strictly newer `SEQUENCE`.
pub fn to_ical(
    snapshot: &ScheduleSnapshot,
    changes: &[ScheduleEvent],
    dtstamp: Timestamp,
) -> String {
    let mut output = calendar_header();
    let stamp = dtstamp.strftime("%Y%m%dT%H%M%SZ").to_string();
    let sequence = (dtstamp.as_second() / 60).max(0);
    let mut emitted_lessons: HashSet<&str> = HashSet::new();
    for lesson in &snapshot.lessons {
        if emitted_lessons.insert(lesson.id.0.as_str()) {
            append_event(&mut output, lesson, &stamp, sequence, lesson.is_cancelled());
        }
    }
    for change in changes {
        if let ScheduleEvent::LessonCancelled { lesson } = change
            && emitted_lessons.insert(lesson.id.0.as_str())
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

fn calendar_header() -> String {
    String::from(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Lectica//Calendar Export//EN\r\nCALSCALE:GREGORIAN\r\nBEGIN:VTIMEZONE\r\nTZID:Europe/Copenhagen\r\nBEGIN:DAYLIGHT\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\nTZNAME:CEST\r\nDTSTART:19700329T020000\r\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r\nEND:DAYLIGHT\r\nBEGIN:STANDARD\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nTZNAME:CET\r\nDTSTART:19701025T030000\r\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n",
    )
}

/// Count only complete component boundaries. Escaped text and folded continuations
/// cannot begin a new content line.
pub fn event_count(calendar: &str) -> usize {
    calendar
        .lines()
        .filter(|line| *line == "BEGIN:VEVENT")
        .count()
}

/// Export outstanding work due in the inclusive Danish date range as instantaneous,
/// non-blocking events. A separate calendar keeps work text out of schedule exports.
pub fn deadlines_to_ical(
    assignments: &[Assignment],
    homework: &[Homework],
    from: Date,
    to: Date,
    dtstamp: Timestamp,
) -> String {
    let mut output = calendar_header();
    let stamp = dtstamp.strftime("%Y%m%dT%H%M%SZ").to_string();
    let sequence = (dtstamp.as_second() / 60).max(0);
    let mut seen = HashSet::new();
    let mut append =
        |kind: &str, id: &str, due: jiff::civil::DateTime, class: &str, title: &str| {
            if !(from..=to).contains(&due.date()) {
                return;
            }
            let key = uid(kind, id);
            if !seen.insert(key.clone()) {
                return;
            }
            output.push_str("BEGIN:VEVENT\r\n");
            push_line(&mut output, &format!("UID:{key}"));
            push_line(&mut output, &format!("DTSTAMP:{stamp}"));
            push_line(&mut output, &format!("SEQUENCE:{sequence}"));
            push_line(
                &mut output,
                &format!("DTSTART;TZID={TZID}:{}", due.strftime("%Y%m%dT%H%M%S")),
            );
            push_line(&mut output, &format!("CATEGORIES:{kind}"));
            let summary = [class.trim(), title.trim()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" — ");
            push_line(&mut output, &format!("SUMMARY:{}", escape(&summary)));
            push_line(&mut output, "CLASS:PRIVATE");
            push_line(&mut output, "TRANSP:TRANSPARENT");
            output.push_str("END:VEVENT\r\n");
        };
    for item in assignments {
        if item.status == AssignmentStatus::NotHandedIn {
            append(
                "ASSIGNMENT",
                &item.id.0,
                item.due,
                &item.class_name,
                &item.title,
            );
        }
    }
    for item in homework {
        if !item.completed
            && let Some(due) = item.due
        {
            append("HOMEWORK", &item.id.0, due, &item.class_name, &item.text);
        }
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
    // An all-day DTEND is exclusive; an event whose end date is earlier than its start (an
    // inverted record) still ends the day after its start instead of before it.
    let end = event.end_date.max(event.start_date);
    let end = end.tomorrow().unwrap_or(end);
    push_line(
        output,
        &format!("DTEND;VALUE=DATE:{}", end.strftime("%Y%m%d")),
    );
    push_line(output, &format!("SUMMARY:{}", escape(&event.title)));
    push_line(output, "TRANSP:TRANSPARENT");
    output.push_str("END:VEVENT\r\n");
}

/// An exam activity's UID is keyed on the exam id and the activity's start time, not on its
/// position in `activities`, so reordering the published slots keeps every UID. A slot the
/// school moves to another time is a different event with a new UID (the old one stays in the
/// calendar until the importer's own cleanup).
fn append_exam(output: &mut String, exam: &Exam, stamp: &str, sequence: i64) {
    for activity in &exam.activities {
        let start = activity.time.start.strftime("%Y%m%dT%H%M%S");
        output.push_str("BEGIN:VEVENT\r\n");
        push_line(
            output,
            &format!("UID:{}", uid("exam:", &format!("{}:{start}", exam.id.0))),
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
        // No fallback title here: `studica-core` stays language-free, and SUMMARY is optional.
        if !exam.subject.is_empty() {
            push_line(output, &format!("SUMMARY:{}", escape(&exam.subject)));
        }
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
    use crate::model::{
        CalendarEventId, EvaluationForm, Exam, ExamActivity, ExamActivityKind, ExamId, ExamType,
        LessonId, LessonStatus, TimeRange,
    };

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

    /// The same lesson shape under a given Studica id: two dates of one class are two ids.
    fn with_id(mut lesson: Lesson, id: &str) -> Lesson {
        lesson.id = LessonId(id.into());
        lesson
    }

    /// Every `UID:` line of an export, in file order.
    fn uids(text: &str) -> Vec<String> {
        text.lines()
            .filter(|line| line.starts_with("UID:"))
            .map(str::to_owned)
            .collect()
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
            with_id(
                lesson(29, LessonStatus::Normal, None),
                "synthetic-studica-id-29",
            ),
            with_id(
                lesson(25, LessonStatus::Cancelled, None),
                "synthetic-studica-id-25",
            ),
        ];
        let output = to_ical(&snapshot(lessons.into()), &[], Timestamp::UNIX_EPOCH);
        assert!(output.contains("DTSTART;TZID=Europe/Copenhagen:20260329T010000\r\n"));
        assert!(output.contains("DTSTART;TZID=Europe/Copenhagen:20260325T010000\r\n"));
        assert!(output.contains("STATUS:CANCELLED\r\n"));
        assert!(!output.contains("synthetic-studica-id"));
        assert_eq!(output.matches("BEGIN:VEVENT").count(), 2);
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
        // Every line break is CRLF: a literal newline inside a line would break importers
        // even though the VEVENT count still looks right.
        assert!(!first.replace("\r\n", "").contains('\n'));
        assert!(first.contains("BEGIN:VEVENT\r\nUID:"));
        let later = to_ical(&current, &[], Timestamp::from_second(7200).unwrap());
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

    /// The exam fixtures of the UID tests: one exam, the given slots.
    fn exam_with(subject: &str, activities: Vec<ExamActivity>) -> Exam {
        Exam {
            id: ExamId("exam-1".into()),
            subject: subject.into(),
            exam_type: ExamType::Exam,
            evaluation_form: EvaluationForm::Written,
            examination_rooms: vec!["A1.12".into()],
            preparation_rooms: Vec::new(),
            activities,
        }
    }

    fn activity(day: i8, hour: i8) -> ExamActivity {
        ExamActivity {
            kind: ExamActivityKind::Exam,
            time: TimeRange::new(
                date(2026, 6, day).at(hour, 0, 0, 0),
                date(2026, 6, day).at(hour + 1, 0, 0, 0),
            ),
        }
    }

    /// The export of one exam as sorted `(UID, DTSTART)` pairs: which event each UID names.
    fn exam_events(exam: &Exam) -> Vec<(String, String)> {
        let mut current = snapshot(Vec::new());
        current.exams.push(exam.clone());
        let text = to_ical(&current, &[], Timestamp::UNIX_EPOCH);
        let lines: Vec<&str> = text
            .lines()
            .filter(|line| line.starts_with("UID:") || line.starts_with("DTSTART;TZID="))
            .collect();
        let mut events: Vec<(String, String)> = lines
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| (pair[0].to_owned(), pair[1].to_owned()))
            .collect();
        events.sort();
        events
    }

    #[test]
    fn duplicate_lesson_ids_emit_one_event_per_uid() {
        // The cache keeps same-window duplicates on purpose (they are diff inputs), but a UID
        // hashed from the lesson id alone can describe one event only.
        let lessons = [
            lesson(29, LessonStatus::Normal, None),
            lesson(29, LessonStatus::Cancelled, None),
        ];
        let changes = [ScheduleEvent::LessonCancelled {
            lesson: lesson(29, LessonStatus::Normal, None),
        }];
        let output = to_ical(&snapshot(lessons.into()), &changes, Timestamp::UNIX_EPOCH);
        assert_eq!(output.matches("BEGIN:VEVENT").count(), 1);
        assert_eq!(uids(&output).len(), 1);
        assert_eq!(uids(&output).iter().collect::<HashSet<_>>().len(), 1);
    }

    #[test]
    fn reordering_exam_activities_keeps_their_uids() {
        let first = exam_with("Matematik", vec![activity(4, 9), activity(3, 14)]);
        let mut reordered = first.clone();
        reordered.activities.reverse();
        let before = exam_events(&first);
        assert_eq!(before.len(), 2, "one UID per activity");
        assert_eq!(before, exam_events(&reordered), "reordering keeps the UIDs");

        let mut moved = first.clone();
        moved.activities[0] = activity(4, 10);
        assert_ne!(
            before,
            exam_events(&moved),
            "a slot moved in time is a new event with a new UID"
        );
    }

    #[test]
    fn an_exam_without_a_subject_omits_summary() {
        let mut current = snapshot(Vec::new());
        current.exams.push(exam_with("", vec![activity(4, 9)]));
        let output = to_ical(&current, &[], Timestamp::UNIX_EPOCH);
        assert!(
            !output.contains("SUMMARY:"),
            "no English fallback title from the language-free core"
        );
        assert!(output.contains("CATEGORIES:EXAM\r\n"));
        assert!(output.contains("DTSTART;TZID=Europe/Copenhagen:20260604T090000\r\n"));
    }

    #[test]
    fn an_all_day_event_with_an_inverted_end_ends_the_day_after_it_starts() {
        let mut current = snapshot(Vec::new());
        current.calendar_events.push(CalendarEvent {
            id: CalendarEventId("event-1".into()),
            title: "Projektuge".into(),
            start_date: date(2026, 3, 30),
            end_date: date(2026, 3, 28),
        });
        let output = to_ical(&current, &[], Timestamp::UNIX_EPOCH);
        assert!(output.contains("DTSTART;VALUE=DATE:20260330\r\n"));
        assert!(output.contains("DTEND;VALUE=DATE:20260331\r\n"));
    }

    #[test]
    fn deadlines_are_private_deduplicated_and_bounded_by_local_date() {
        use crate::model::{AssignmentId, HomeworkId};
        let from = date(2026, 3, 23);
        let to = date(2026, 3, 29);
        let mut task = Assignment {
            id: AssignmentId("opaque-private-id".into()),
            class_name: "Dansk".into(),
            title: "Læs, skriv;\r\nBEGIN:VEVENT".into(),
            due: from.at(0, 0, 0, 0),
            status: AssignmentStatus::NotHandedIn,
            grade: None,
            attachments: Vec::new(),
        };
        let mut reading = Homework {
            id: HomeworkId(task.id.0.clone()),
            class_name: "Fysik".into(),
            text: "Læs øvelsen".into(),
            lesson_id: Some(LessonId("private-lesson".into())),
            due: Some(to.at(23, 59, 0, 0)),
            completed: false,
            attachments: Vec::new(),
        };
        let export = |a: &Assignment, h: &Homework| {
            deadlines_to_ical(
                &[a.clone(), a.clone()],
                &[h.clone(), h.clone()],
                from,
                to,
                Timestamp::UNIX_EPOCH,
            )
        };
        let first = export(&task, &reading);
        assert_eq!(event_count(&first), 2);
        assert_eq!(first.matches("CLASS:PRIVATE\r\n").count(), 2);
        assert_eq!(first.matches("TRANSP:TRANSPARENT\r\n").count(), 2);
        assert!(first.contains("DTSTART;TZID=Europe/Copenhagen:20260329T235900"));
        assert!(first.contains("SUMMARY:Dansk — Læs\\, skriv\\;\\nBEGIN:VEVENT"));
        assert!(!first.contains("private-"));
        assert_ne!(uids(&first)[0], uids(&first)[1]);
        task.due = to.at(12, 0, 0, 0);
        assert_eq!(uids(&first), uids(&export(&task, &reading)));
        task.due = date(2026, 3, 22).at(23, 59, 0, 0);
        reading.due = Some(date(2026, 3, 30).at(0, 0, 0, 0));
        assert_eq!(event_count(&export(&task, &reading)), 0);
        task.due = from.at(9, 0, 0, 0);
        reading.due = None;
        assert_eq!(event_count(&export(&task, &reading)), 1);
        reading.due = Some(task.due);
        reading.completed = true;
        for status in [
            AssignmentStatus::HandedIn,
            AssignmentStatus::Late,
            AssignmentStatus::Graded,
        ] {
            task.status = status;
            assert_eq!(event_count(&export(&task, &reading)), 0);
        }
    }

    #[test]
    fn a_single_deadline_is_exported_with_a_minute_sequence() {
        use crate::model::AssignmentId;
        let day = date(2026, 3, 23);
        let task = Assignment {
            id: AssignmentId("a".into()),
            class_name: "Dansk".into(),
            title: "Essay".into(),
            due: day.at(12, 0, 0, 0),
            status: AssignmentStatus::NotHandedIn,
            grade: None,
            attachments: Vec::new(),
        };
        let output = deadlines_to_ical(
            &[task],
            &[],
            day,
            day,
            Timestamp::from_second(7200).unwrap(),
        );
        assert_eq!(event_count(&output), 1);
        assert!(output.contains("SEQUENCE:120\r\n"));
    }

    #[test]
    fn a_note_without_teachers_is_the_whole_description() {
        let mut lone = lesson(
            29,
            LessonStatus::Normal,
            Some("Medbring lommeregner".into()),
        );
        lone.teachers.clear();
        let output = to_ical(&snapshot(vec![lone]), &[], Timestamp::UNIX_EPOCH);
        assert!(output.contains("DESCRIPTION:Medbring lommeregner\r\n"));
    }

    #[test]
    fn ascii_lines_fold_after_exactly_75_octets() {
        let summary = |subject: String| {
            let mut long = lesson(29, LessonStatus::Normal, None);
            long.subject = subject;
            to_ical(&snapshot(vec![long]), &[], Timestamp::UNIX_EPOCH)
        };
        // "SUMMARY:" is 8 octets, so 67 more fill the line exactly.
        let fits = summary("x".repeat(67));
        assert!(fits.contains(&format!("SUMMARY:{}\r\n", "x".repeat(67))));
        let folds = summary("x".repeat(68));
        assert!(folds.contains(&format!("SUMMARY:{}\r\n x\r\n", "x".repeat(67))));
    }
}
