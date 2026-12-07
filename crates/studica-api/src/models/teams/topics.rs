//! `POST /api/Topic`: topic bundles with their assignments, homeworks and lessons.
//!
//! The request is a multipart form (`params` + `file`) like StudentAssignments. The response is
//! either a bare array of [`TopicBundle`](super::common::TopicBundle)s (class overview) or an
//! object with one `topicAssignmentsAndHomeworks` bundle (topic detail); both shapes are accepted.

use reqwest::Method;
use serde::{Deserialize, Serialize};

use super::classes::TeamsClass;
use super::common::TopicBundle;
use crate::models::Endpoint;
use crate::models::null_default;

const TOPIC: &str = "/api/Topic";

/// `actionType` value the web app sends for the topic overview.
pub const TOPIC_ACTION_GET_TOPICS: &str = "GetTopics";

/// The `params` JSON of the Topic request.
#[derive(Debug, Clone, Serialize)]
pub struct TopicRequest<'a> {
    #[serde(rename = "actionType")]
    pub action_type: &'static str,
    #[serde(rename = "classIds")]
    pub class_ids: &'a [String],
    #[serde(rename = "Classes")]
    pub classes: &'a [TeamsClass],
}

/// Both observed response shapes of the Topic endpoint. `Detail` is boxed: the topic bundle is
/// large and the bare-array shape is the common one.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum TopicResponse {
    /// Topic-detail call: one bundle under `topicAssignmentsAndHomeworks`.
    Detail(Box<TopicDetailResponse>),
    /// Overview call: a bare array of per-topic bundles.
    List(Vec<TopicBundle>),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TopicDetailResponse {
    #[serde(
        default,
        rename = "topicAssignmentsAndHomeworks",
        deserialize_with = "null_default"
    )]
    pub topic_assignments_and_homeworks: TopicBundle,
}

impl TopicResponse {
    /// Every bundle the response carries, in wire order.
    pub fn bundles(&self) -> Vec<TopicBundle> {
        match self {
            Self::Detail(detail) => vec![detail.topic_assignments_and_homeworks.clone()],
            Self::List(bundles) => bundles.clone(),
        }
    }
}

pub(crate) fn topic_endpoint() -> Endpoint<'static, ()> {
    Endpoint::new(TOPIC, Method::POST, TOPIC)
}
