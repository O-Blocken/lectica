#![allow(clippy::expect_used, clippy::unwrap_used)]

use proptest::prelude::*;
use serde_json::json;
use studica_api::session::Session;
use studica_api::teams::{TeamsClient, TeamsClientConfig};
use studica_core::{Grade, GradeKind, TeamsSource};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const INDEX_HTML: &str =
    r#"<html><script defer=defer src=main.synthetic.bundle.js></script></html>"#;
const BUNDLE: &str =
    r#"const a="0123456789abcdef0123456789AB",l="secondkey0123456789cd",s=250,d=Z("CopyTopic")"#;
const OPERATION: &str = r#"{"classesAndStudents":[{"id":"class-1","displayName":"Synthetic class"}],"totalClassIds":[],"totalTerm":[]}"#;
const ASSIGNMENTS: &str = r#"{"Classwithassignments":[]}"#;
const CALENDARS: &str = r#"{"ClassesWithHomeWorks":[],"EventCount":[]}"#;

async fn source(server: &MockServer, percent: &str) -> TeamsSource {
    let statistics = json!({
        "totalAssignments": 0,
        "avgGrades": 0,
        "sumImmersionTime": null,
        "totalAbsensePercentage": 101.0,
        "totalAbsenseRegistrations": 0,
        "totalPartialAbsense": 0,
        "studentStatsticalModels": [{
            "classId": "class-1", "className": "Synthetic class", "subject": "Mathematics",
            "studentId": "student-1", "absences": [{
                "absenceInHours": "3:30", "absenceInPercent": percent,
                "absenceRegistrations": 2, "partialAbsenceRegistrations": 1,
                "studentId": "student-1"
            }]
        }],
        "studentGradeDetails": [{
            "subjectName": "Mathematics", "gradeDetails": [{
                "grade": "02", "date": "2026-03-29T01:00:00Z", "comment": "",
                "evaluationType": 0, "examType": "EKS"
            }], "gradesHistory": []
        }]
    })
    .to_string();
    for (url, body) in [
        ("/index.html", INDEX_HTML.to_owned()),
        ("/main.synthetic.bundle.js", BUNDLE.to_owned()),
        ("/api/StudentOperation", OPERATION.to_owned()),
        ("/api/StudentAssignments", ASSIGNMENTS.to_owned()),
        ("/api/CalandersFunction", CALENDARS.to_owned()),
        ("/api/StudentStatisticalAnalytics", statistics),
    ] {
        let verb = if url.starts_with("/index") || url.starts_with("/main") {
            method("GET")
        } else {
            method("POST")
        };
        Mock::given(verb)
            .and(path(url))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(server)
            .await;
    }
    let client = TeamsClient::new(
        TeamsClientConfig::build(&server.uri(), &server.uri())
            .unwrap()
            .with_school_code("school-code"),
        Session::with_bearer("offline-test-token"),
    )
    .unwrap();
    TeamsSource::new(client, "student-1")
}

fn arb_percent_spelling() -> impl Strategy<Value = String> {
    prop_oneof![
        (0u16..=10000).prop_map(|n| format!("{}.{:02}", n / 100, n % 100)),
        (0u16..=10000).prop_map(|n| format!("{},{} %", n / 100, n % 100)),
        Just("12,5".to_owned()),
        Just("12.5".to_owned()),
        Just("garbage".to_owned()),
        Just("NaN".to_owned()),
        Just("inf".to_owned()),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(6))]

    #[test]
    fn subject_absence_percent_property_holds_for_supported_spellings(value in arb_percent_spelling()) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let server = MockServer::start().await;
            let update = source(&server, &value).await.fetch_work(
                "2026-03-01".parse().unwrap(), "2026-03-31".parse().unwrap()
            ).await.unwrap();
            let statistics = update.statistics.unwrap();
            let parsed = statistics.absence.per_subject[0].percent;
            if value == "garbage" || value == "NaN" || value == "inf" {
                assert_eq!(parsed, None);
            } else {
                assert!(parsed.is_some_and(|number| number.is_finite() && (0.0..=100.0).contains(&number)));
            }
        });
    }
}

#[tokio::test]
async fn top_level_out_of_range_absence_percent_is_not_silently_reported_as_valid() {
    let server = MockServer::start().await;
    let update = source(&server, "101")
        .await
        .fetch_work("2026-03-01".parse().unwrap(), "2026-03-31".parse().unwrap())
        .await
        .unwrap();
    let absence = update.statistics.unwrap().absence;
    let subject_percent = absence.per_subject[0].percent;
    assert!(
        subject_percent.is_none_or(|value| (0.0..=100.0).contains(&value)),
        "out-of-range absenceInPercent passed through: {subject_percent:?}"
    );
    let overall = absence.overall_percent;
    assert!(
        overall.is_none_or(|value| (0.0..=100.0).contains(&value)),
        "out-of-range totalAbsensePercentage passed through: {overall:?}"
    );
}

#[test]
fn danish_seven_step_grade_labels_round_trip_without_normalization() {
    for label in ["12", "10", "7", "4", "02", "00", "-3"] {
        let grade = Grade {
            class_name: "Synthetic subject".into(),
            subject: "Synthetic subject".into(),
            grade_label: label.into(),
            kind: GradeKind::Exam,
            exam_type: Some("EKS".into()),
            given_at: None,
            comment: None,
            level: None,
        };
        let round_trip: Grade =
            serde_json::from_str(&serde_json::to_string(&grade).unwrap()).unwrap();
        assert_eq!(round_trip, grade);
    }
}
