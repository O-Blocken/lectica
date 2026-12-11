//! The command palette's model (`Ctrl+K`, or the phone's search button): what can be found,
//! how a query ranks it and what choosing a result does.
//!
//! [`entries`] lists everything searchable from the current [`App`] state: the views, the
//! actions, the lessons of the cached schedule, assignments, homework, and the subjects of the
//! grades and exams. [`rank`] is pure: it folds the query and every field to lower-case letters
//! without accents (so `o` finds `ø`, `a` finds `å`, `ae` finds `æ`, and the Arabic, Persian and
//! Cyrillic spellings fold likewise) and scores prefix, word-start and substring matches, with a
//! loose in-order match on titles as the last resort. Choosing a result is
//! [`App::run_palette_target`]. The view lives in `ui::palette`.

use crate::app::{App, Mode, View};
use crate::i18n::{self, k};
use crate::settings::LanguagePref;
use crate::timeline;
use crate::ui::assignments::{Filter, due_line};
use jiff::civil::{Date, DateTime};
use rune::{TextEdit, Tx};
use std::sync::{Arc, Mutex, PoisonError};
use studica_core::model::{AssignmentId, HomeworkId, LessonId};

/// Results shown for a query: more than a screenful is noise, refining the query is quicker.
pub const MAX_RESULTS: usize = 30;
/// Characters of a homework text shown on its result row.
const SNIPPET_CHARS: usize = 70;

/// What a result is, in the order equally scored results are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    View,
    Action,
    Lesson,
    Assignment,
    Homework,
    Grade,
    Exam,
}

/// What choosing a result does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    View(View),
    /// The schedule on the lesson's day with its detail panel open.
    Lesson {
        id: LessonId,
        day: Date,
    },
    Assignment(AssignmentId),
    Homework(HomeworkId, Option<LessonId>),
    /// Grades and exams both live in Absence & grades.
    Absence,
    SyncNow,
    Today,
    SetMode(Mode),
    Language(LanguagePref),
    Calendar,
}

/// One searchable thing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub title: String,
    /// The second line: when and where, who, due date, ...
    pub detail: String,
    /// Further fields a query can hit without them being shown (room and teacher codes, the
    /// homework text).
    pub keywords: Vec<String>,
    /// A shortcut shown as a key cap (`2`, `R`), or empty.
    pub hint: String,
    /// Listed when the query is empty.
    pub suggested: bool,
    pub target: Target,
}

impl Entry {
    fn new(kind: Kind, title: String, target: Target) -> Self {
        Self {
            kind,
            title,
            detail: String::new(),
            keywords: Vec::new(),
            hint: String::new(),
            suggested: false,
            target,
        }
    }
}

/// The palette's state: whether it is open, the search field and the highlighted result.
#[derive(Debug, Default)]
pub struct Palette {
    pub open: bool,
    pub query: TextEdit,
    /// Position of the highlighted result in the ranked list.
    pub active: usize,
    /// The searchable corpus and its ranking, so a frame, an arrow key or Enter does not fold
    /// every lesson again. Behind a lock because the view reads it through `&App`.
    cache: Mutex<Option<Cache>>,
}

/// What the corpus was built from: it is rebuilt when any of this changes while the palette is
/// open (a sync landing, the clock passing a minute), otherwise it lives until the palette closes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fingerprint {
    now: DateTime,
    language: LanguagePref,
    mode: Mode,
    /// Lessons, browsed lessons, assignments, homework, grades, exams.
    sizes: [usize; 6],
}

impl Fingerprint {
    fn of(app: &App) -> Self {
        Self {
            now: app.now,
            language: app.settings.language,
            mode: app.mode,
            sizes: [
                app.snapshot.lessons.len(),
                app.browsed.iter().map(|w| w.snapshot.lessons.len()).sum(),
                app.assignments.len(),
                app.homework.len(),
                app.grades.len(),
                app.snapshot.exams.len(),
            ],
        }
    }
}

#[derive(Debug)]
struct Cache {
    fingerprint: Fingerprint,
    entries: Arc<Vec<Entry>>,
    /// The query `ranked` answers.
    query: String,
    ranked: Arc<Vec<usize>>,
    /// How often the corpus was listed and ranked, for the tests.
    entry_builds: u32,
    rank_builds: u32,
}

/// Key of the result at `index` of the ranked list.
pub fn option_key(index: usize) -> String {
    format!("palette/option/{index}")
}

// --- Matching ---------------------------------------------------------------------------------

/// `text` lower-cased with accents removed, for matching only. Danish `æ`, `ø` and `å` fold to
/// `ae`, `o` and `a`; Faroese `ð` / `Ð` folds to `d`; Polish, Turkish and Somali Latin letters to
/// their base letters; Arabic and Persian letter variants and digits to one form with the vowel
/// marks dropped; Cyrillic `й`, `ё`, `ґ` to `и`, `е`, `г`.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        if is_ignorable(c) {
            continue;
        }
        match base_letter(c) {
            Some(base) => out.push_str(base),
            None => out.push(c),
        }
    }
    out
}

/// Combining marks, Arabic vowel marks and the tatweel, and the zero-width non-joiner Persian
/// writes inside words.
fn is_ignorable(c: char) -> bool {
    matches!(c,
        '\u{0300}'..='\u{036F}'
        | '\u{0640}'
        | '\u{064B}'..='\u{065F}'
        | '\u{0670}'
        | '\u{06D6}'..='\u{06DC}'
        | '\u{06DF}'..='\u{06E4}'
        | '\u{06E7}'
        | '\u{06E8}'
        | '\u{06EA}'..='\u{06ED}'
        | '\u{200C}'
        | '\u{200D}')
}

fn base_letter(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'č' | 'ĉ' | 'ċ' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ĥ' | 'ħ' => "h",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
        'ĵ' => "j",
        'ķ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
        'œ' => "oe",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
        'ß' => "ss",
        'ţ' | 'ť' | 'ț' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'þ' => "th",
        // Cyrillic.
        'й' => "и",
        'ё' => "е",
        'ґ' => "г",
        // Arabic and Persian: one letter per sound, whichever script variant is typed.
        'أ' | 'إ' | 'آ' | 'ٱ' => "ا",
        'ى' | 'ی' | 'ئ' => "ي",
        'ک' => "ك",
        'ة' | 'ۀ' | 'ہ' | 'ھ' => "ه",
        'ؤ' => "و",
        // Arabic-Indic and Persian digits.
        '٠' | '۰' => "0",
        '١' | '۱' => "1",
        '٢' | '۲' => "2",
        '٣' | '۳' => "3",
        '٤' | '۴' => "4",
        '٥' | '۵' => "5",
        '٦' | '۶' => "6",
        '٧' | '۷' => "7",
        '٨' | '۸' => "8",
        '٩' | '۹' => "9",
        _ => return None,
    })
}

/// How well folded `token` matches the folded `field`, 0 for not at all.
fn quality(token: &str, field: &str, loose: bool) -> u32 {
    if field == token {
        100
    } else if field.starts_with(token) {
        90
    } else if field
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word.starts_with(token))
    {
        70
    } else if field.contains(token) {
        45
    } else if loose && token.chars().count() >= 3 && in_order(token, field) {
        15
    } else {
        0
    }
}

/// Whether the characters of `token` occur in `field` in that order.
fn in_order(token: &str, field: &str) -> bool {
    let mut rest = field.chars();
    token.chars().all(|c| rest.any(|f| f == c))
}

/// Field weights: a hit in the title counts more than one in a keyword, which counts more than
/// one in the detail line.
const TITLE_WEIGHT: u32 = 3;
const KEYWORD_WEIGHT: u32 = 2;
const DETAIL_WEIGHT: u32 = 1;

/// The score of `entry` for the folded `tokens`: every token has to hit some field.
fn score(entry: &Entry, tokens: &[String]) -> Option<u32> {
    let title = fold(&entry.title);
    let detail = fold(&entry.detail);
    let keywords: Vec<String> = entry.keywords.iter().map(|k| fold(k)).collect();
    let mut total = 0;
    for token in tokens {
        let mut best = quality(token, &title, true) * TITLE_WEIGHT;
        for keyword in &keywords {
            best = best.max(quality(token, keyword, false) * KEYWORD_WEIGHT);
        }
        best = best.max(quality(token, &detail, false) * DETAIL_WEIGHT);
        if best == 0 {
            return None;
        }
        total += best;
    }
    Some(total)
}

/// The entries `query` finds, best first, as indices into `entries`. An empty query lists the
/// suggested entries (views and everyday actions) in their own order. Results of equal score
/// keep the order of [`Kind`], then of `entries`.
pub fn rank(entries: &[Entry], query: &str) -> Vec<usize> {
    let tokens: Vec<String> = fold(query).split_whitespace().map(str::to_owned).collect();
    if tokens.is_empty() {
        return entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.suggested)
            .map(|(i, _)| i)
            .collect();
    }
    let mut scored: Vec<(u32, Kind, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| score(e, &tokens).map(|s| (s, e.kind, i)))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    scored.truncate(MAX_RESULTS);
    scored.into_iter().map(|(_, _, i)| i).collect()
}

// --- What can be found ------------------------------------------------------------------------

/// The first `SNIPPET_CHARS` characters of `text` on one line, with an ellipsis when cut.
fn snippet(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= SNIPPET_CHARS {
        return line;
    }
    let cut: String = line.chars().take(SNIPPET_CHARS).collect();
    format!("{}…", cut.trim_end())
}

fn day_text(app: &App, date: Date) -> String {
    let tr = app.tr();
    i18n::fmt(
        tr,
        k::DAY_LABEL,
        &[
            ("weekday", &timeline::long_weekday(tr, date)),
            ("month", &timeline::short_month(tr, date)),
            ("day", &date.day()),
        ],
    )
}

fn join(parts: impl IntoIterator<Item = String>) -> String {
    parts
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Everything the palette can find in the app's current state.
pub fn entries(app: &App) -> Vec<Entry> {
    let tr = app.tr();
    let mut out = Vec::new();

    for view in View::ALL.into_iter().chain([View::Settings]) {
        let mut entry = Entry::new(
            Kind::View,
            i18n::t(tr, view.title_key()),
            Target::View(view),
        );
        entry.hint = view.shortcut().map(String::from).unwrap_or_default();
        entry.suggested = true;
        out.push(entry);
    }

    let action = |key, target, hint: &str, suggested| {
        let mut entry = Entry::new(Kind::Action, i18n::t(tr, key), target);
        entry.hint = hint.to_owned();
        entry.suggested = suggested;
        entry
    };
    out.push(action(k::PALETTE_ACTION_SYNC, Target::SyncNow, "R", true));
    out.push(action(k::PALETTE_ACTION_TODAY, Target::Today, "T", true));
    out.push(match app.mode {
        Mode::Week => action(k::PALETTE_ACTION_DAY, Target::SetMode(Mode::Day), "", true),
        Mode::Day => action(
            k::PALETTE_ACTION_WEEK,
            Target::SetMode(Mode::Week),
            "",
            true,
        ),
    });
    out.push(action(
        k::PALETTE_ACTION_CALENDAR,
        Target::Calendar,
        "",
        true,
    ));
    for info in tr.locales() {
        let Some(pref) = LanguagePref::from_id(info.id()) else {
            continue;
        };
        if pref == app.settings.language {
            continue;
        }
        let mut entry = Entry::new(
            Kind::Action,
            i18n::fmt(
                tr,
                k::PALETTE_ACTION_LANGUAGE,
                &[("language", &info.label())],
            ),
            Target::Language(pref),
        );
        entry.keywords.push(info.label().to_owned());
        out.push(entry);
    }

    // Lessons of every week the app holds, soonest first, so that equally good matches list the
    // next lesson before one long past.
    let mut lessons: Vec<_> = app
        .snapshot
        .lessons
        .iter()
        .chain(app.browsed.iter().flat_map(|w| w.snapshot.lessons.iter()))
        .collect();
    lessons.sort_by(|a, b| a.id.cmp(&b.id));
    lessons.dedup_by(|a, b| a.id == b.id);
    lessons.sort_by_key(|l| {
        let start = l.time.start;
        (
            start < app.now,
            start.duration_since(app.now).abs(),
            l.id.clone(),
        )
    });
    for lesson in lessons {
        let day = lesson.time.start.date();
        let mut entry = Entry::new(
            Kind::Lesson,
            lesson.subject.clone(),
            Target::Lesson {
                id: lesson.id.clone(),
                day,
            },
        );
        entry.detail = join([
            day_text(app, day),
            timeline::clock_range(&lesson.time),
            timeline::rooms(&lesson.rooms),
            timeline::teachers(&lesson.teachers),
            if lesson.is_cancelled() {
                i18n::t(tr, k::CHANGE_CANCELLED)
            } else {
                String::new()
            },
        ]);
        entry.keywords = lesson
            .rooms
            .iter()
            .chain(lesson.teachers.iter())
            .cloned()
            .collect();
        out.push(entry);
    }

    let mut work: Vec<Entry> = Vec::new();
    for a in &app.assignments {
        let mut entry = Entry::new(
            Kind::Assignment,
            a.title.clone(),
            Target::Assignment(a.id.clone()),
        );
        entry.detail = join([a.class_name.clone(), due_line(tr, app.now, Some(a.due))]);
        entry.keywords.push(a.class_name.clone());
        work.push(entry);
    }
    for h in &app.homework {
        let mut entry = Entry::new(
            Kind::Homework,
            h.class_name.clone(),
            Target::Homework(h.id.clone(), h.lesson_id.clone()),
        );
        entry.detail = join([snippet(&h.text), due_line(tr, app.now, h.due)]);
        entry.keywords.push(h.text.clone());
        work.push(entry);
    }
    out.extend(work);

    // One result per subject with grades (the newest grade on its second line) and one per exam.
    let mut subjects: Vec<&str> = app.grades.iter().map(|g| g.subject.as_str()).collect();
    subjects.sort_unstable();
    subjects.dedup();
    for subject in subjects.into_iter().filter(|s| !s.is_empty()) {
        let latest = app
            .grades
            .iter()
            .filter(|g| g.subject == subject && !g.grade_label.is_empty())
            .max_by_key(|g| g.given_at);
        let mut entry = Entry::new(Kind::Grade, subject.to_owned(), Target::Absence);
        if let Some(grade) = latest {
            entry.detail = i18n::fmt(
                tr,
                k::PALETTE_DETAIL_GRADE,
                &[("grade", &grade.grade_label)],
            );
        }
        out.push(entry);
    }
    for exam in &app.snapshot.exams {
        if exam.subject.is_empty() {
            continue;
        }
        let mut entry = Entry::new(Kind::Exam, exam.subject.clone(), Target::Absence);
        if let Some((first, _)) = exam.span() {
            entry.detail = i18n::fmt(
                tr,
                k::PALETTE_DETAIL_EXAM,
                &[("date", &day_text(app, first))],
            );
        }
        entry.keywords = exam.examination_rooms.clone();
        out.push(entry);
    }
    out
}

/// The entries and the ranked indices into them for the palette's current query, computed from
/// scratch: the reference the tests hold [`App::palette_results`], which caches the same answer,
/// against.
#[cfg(test)]
pub fn results(app: &App) -> (Vec<Entry>, Vec<usize>) {
    let entries = entries(app);
    let ranked = rank(&entries, &app.palette.query.text);
    (entries, ranked)
}

// --- Behaviour --------------------------------------------------------------------------------

impl App {
    /// Opens the palette on an empty search. The search field takes focus as it shows, and focus
    /// returns to where it was when the palette closes. No-op on the sign-in screen, and while
    /// another dialog is open.
    pub fn open_palette(&mut self) {
        if self.screen != crate::app::Screen::Main
            || self.lock.locked
            || self.ms.open
            || self.palette.open
        {
            return;
        }
        // The lesson slide-over and the calendar are dialogs too: two stacked modals would leave
        // Escape and focus return ambiguous, so the palette replaces them.
        self.close_detail();
        self.picker.close();
        self.palette = Palette {
            open: true,
            ..Palette::default()
        };
    }

    pub fn close_palette(&mut self) {
        self.palette.open = false;
        self.palette.query = TextEdit::default();
        self.palette.active = 0;
        *self
            .palette
            .cache
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// The corpus and the ranked indices into it for the palette's current query. Listing every
    /// lesson, assignment and grade and folding their text is the expensive part, so it is done
    /// once when the palette first needs it (and again if the data under it changes); a new
    /// query only re-ranks.
    pub fn palette_results(&self) -> (Arc<Vec<Entry>>, Arc<Vec<usize>>) {
        let fingerprint = Fingerprint::of(self);
        let mut guard = self
            .palette
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let query = &self.palette.query.text;
        let cache = match guard.take() {
            Some(mut cache) if cache.fingerprint == fingerprint => {
                if cache.query != *query {
                    cache.ranked = Arc::new(rank(&cache.entries, query));
                    cache.query = query.clone();
                    cache.rank_builds += 1;
                }
                cache
            }
            previous => {
                let entries = Arc::new(entries(self));
                Cache {
                    fingerprint,
                    ranked: Arc::new(rank(&entries, query)),
                    entries,
                    query: query.clone(),
                    entry_builds: previous.as_ref().map_or(0, |c| c.entry_builds) + 1,
                    rank_builds: previous.as_ref().map_or(0, |c| c.rank_builds) + 1,
                }
            }
        };
        let answer = (Arc::clone(&cache.entries), Arc::clone(&cache.ranked));
        *guard = Some(cache);
        answer
    }

    /// How many times the corpus was listed and ranked since the palette opened.
    #[cfg(test)]
    pub fn palette_builds(&self) -> (u32, u32) {
        let guard = self
            .palette
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard
            .as_ref()
            .map_or((0, 0), |c| (c.entry_builds, c.rank_builds))
    }

    /// Moves the highlight by `delta` results (wrapping for one step, stopping at the ends for
    /// a page) and returns the key of the newly highlighted result, to scroll into view.
    pub fn palette_move(&mut self, delta: isize) -> Option<String> {
        let (_, ranked) = self.palette_results();
        let last = ranked.len().checked_sub(1)?;
        let now = self.palette.active.min(last);
        self.palette.active = if delta.abs() == 1 {
            (now as isize + delta).rem_euclid(last as isize + 1) as usize
        } else {
            (now as isize + delta).clamp(0, last as isize) as usize
        };
        Some(option_key(self.palette.active))
    }

    /// Runs the highlighted result (Enter). Nothing happens when nothing matches.
    pub fn run_palette_active(&mut self, tx: &mut Tx) {
        let (entries, ranked) = self.palette_results();
        let Some(&index) = ranked.get(self.palette.active.min(ranked.len().saturating_sub(1)))
        else {
            return;
        };
        let target = entries[index].target.clone();
        self.run_palette_target(&target, tx);
    }

    /// Closes the palette and does what `target` says.
    pub fn run_palette_target(&mut self, target: &Target, tx: &mut Tx) {
        self.close_palette();
        match target {
            // Settings remembers the view it was opened from, so Escape there returns to it.
            Target::View(View::Settings) => self.open_settings(),
            Target::View(view) => self.set_view(*view),
            Target::Lesson { id, day } => {
                self.set_view(View::Schedule);
                self.pick_date(*day);
                self.select(id.clone());
            }
            Target::Assignment(id) => {
                self.set_view(View::Assignments);
                self.assignment_filter = Filter::All;
                self.hide_done = false;
                let key = format!("assignment/{}", id.0);
                tx.scroll_into_view(key.clone());
                tx.focus_when_shown(key, true);
            }
            Target::Homework(id, lesson) => {
                self.set_view(View::Assignments);
                self.assignment_filter = Filter::All;
                self.hide_done = false;
                match lesson {
                    Some(lesson) => self.select(lesson.clone()),
                    None => {
                        let key = format!("homework/{}", id.0);
                        tx.scroll_into_view(key.clone());
                        tx.focus_when_shown(key, true);
                    }
                }
            }
            Target::Absence => self.set_view(View::Absence),
            Target::SyncNow => self.request_sync(),
            Target::Today => {
                self.set_view(View::Schedule);
                self.go_today();
            }
            Target::SetMode(mode) => {
                self.set_view(View::Schedule);
                self.set_mode(*mode);
            }
            Target::Language(pref) => self.set_language(*pref),
            Target::Calendar => {
                self.set_view(View::Schedule);
                self.toggle_picker();
                tx.focus_when_shown(format!("picker/day/{}", self.picker.focus), true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: Kind, title: &str, detail: &str, keywords: &[&str]) -> Entry {
        Entry {
            kind,
            title: title.to_owned(),
            detail: detail.to_owned(),
            keywords: keywords.iter().map(|k| (*k).to_owned()).collect(),
            hint: String::new(),
            suggested: false,
            target: Target::Absence,
        }
    }

    fn titles<'a>(entries: &'a [Entry], query: &str) -> Vec<&'a str> {
        rank(entries, query)
            .into_iter()
            .map(|i| entries[i].title.as_str())
            .collect()
    }

    #[test]
    fn folding_ignores_case_accents_and_script_variants() {
        assert_eq!(fold("ÆBLE Øl Århus"), "aeble ol arhus");
        assert_eq!(fold("Łódź Şişli"), "lodz sisli");
        assert_eq!(fold("İstanbul Iğdır"), "istanbul igdir");
        assert_eq!(fold("Straße"), "strasse");
        assert_eq!(fold("Всё Їжак"), "все їжак");
        // Arabic: vowel marks, alef and yeh variants; Persian yeh, kaf and digits.
        assert_eq!(fold("مَدْرَسَة"), fold("مدرسه"));
        assert_eq!(fold("أحمد"), fold("احمد"));
        assert_eq!(fold("کتاب"), fold("كتاب"));
        assert_eq!(fold("اتاق ۲۱٤"), "اتاق 214");
        assert_eq!(fold("می\u{200C}خواهم"), fold("میخواهم"));
    }

    #[test]
    fn a_prefix_beats_a_word_start_beats_a_substring() {
        let entries = [
            entry(Kind::Lesson, "Dansk A", "", &[]),
            entry(Kind::Lesson, "Idræt og dans", "", &[]),
            entry(Kind::Lesson, "Mundans", "", &[]),
        ];
        assert_eq!(
            titles(&entries, "dan"),
            ["Dansk A", "Idræt og dans", "Mundans"]
        );
    }

    #[test]
    fn danish_letters_match_their_plain_spellings_both_ways() {
        let entries = [
            entry(Kind::Lesson, "Idræt", "", &[]),
            entry(Kind::Lesson, "Fysik og Kemi", "", &[]),
            entry(Kind::Lesson, "Matematik", "", &[]),
        ];
        assert_eq!(titles(&entries, "idraet"), ["Idræt"]);
        assert_eq!(titles(&entries, "IDRÆT"), ["Idræt"]);
        let entries = [entry(Kind::Lesson, "Øvelser", "", &[])];
        assert_eq!(titles(&entries, "ovelser"), ["Øvelser"]);
        assert_eq!(titles(&entries, "øvel"), ["Øvelser"]);
        let entries = [entry(Kind::Lesson, "Tårn", "", &[])];
        assert_eq!(titles(&entries, "tarn"), ["Tårn"]);
    }

    #[test]
    fn faroese_eth_matches_plain_d_in_both_cases() {
        assert_eq!(fold("Støðumet Ðð"), "stodumet dd");
        let entries = [
            entry(Kind::View, "Boðskrá", "", &[]),
            entry(Kind::Grade, "Støddfrøði", "", &[]),
            entry(Kind::Action, "Ð-roynd", "", &[]),
        ];
        assert_eq!(titles(&entries, "bodskra"), ["Boðskrá"]);
        assert_eq!(titles(&entries, "stoddfrodi"), ["Støddfrøði"]);
        assert_eq!(titles(&entries, "d-roynd"), ["Ð-roynd"]);
    }

    #[test]
    fn every_word_of_the_query_has_to_match_something() {
        let entries = [
            entry(
                Kind::Lesson,
                "Matematik A",
                "Mon 08:15 · 214 · ABC",
                &["214", "ABC"],
            ),
            entry(
                Kind::Lesson,
                "Matematik B",
                "Tue 10:00 · 112 · XYZ",
                &["112", "XYZ"],
            ),
        ];
        assert_eq!(titles(&entries, "mat 214"), ["Matematik A"]);
        assert_eq!(titles(&entries, "mat xyz"), ["Matematik B"]);
        assert_eq!(titles(&entries, "mat 999"), Vec::<&str>::new());
        // Rooms and teacher codes find the lesson on their own.
        assert_eq!(titles(&entries, "abc"), ["Matematik A"]);
        assert_eq!(titles(&entries, "112"), ["Matematik B"]);
    }

    #[test]
    fn a_title_hit_outranks_a_detail_hit() {
        let entries = [
            entry(Kind::Assignment, "Rapport", "Dansk A · due Friday", &[]),
            entry(Kind::Lesson, "Dansk A", "Monday", &[]),
        ];
        assert_eq!(titles(&entries, "dansk"), ["Dansk A", "Rapport"]);
    }

    #[test]
    fn equal_scores_keep_the_kind_order_then_the_list_order() {
        let entries = [
            entry(Kind::Grade, "Engelsk", "", &[]),
            entry(Kind::Lesson, "Engelsk B", "", &[]),
            entry(Kind::Lesson, "Engelsk A", "", &[]),
            entry(Kind::View, "Engelsk", "", &[]),
        ];
        // The exact titles come first (View before Grade), then the prefixes in list order.
        assert_eq!(titles(&entries, "engelsk")[..2], ["Engelsk", "Engelsk"]);
        assert_eq!(rank(&entries, "engelsk"), [3, 0, 1, 2]);
    }

    #[test]
    fn a_loose_in_order_match_finds_a_title_but_not_a_keyword() {
        let entries = [entry(Kind::Lesson, "Samfundsfag", "", &["xyzzy"])];
        assert_eq!(titles(&entries, "smf"), ["Samfundsfag"]);
        assert_eq!(titles(&entries, "sfg"), ["Samfundsfag"]);
        assert_eq!(titles(&entries, "xzz"), Vec::<&str>::new());
        // Two letters are too loose to guess from.
        assert_eq!(titles(&entries, "sg"), Vec::<&str>::new());
    }

    #[test]
    fn an_empty_query_lists_the_suggestions_in_order_and_a_query_caps_the_list() {
        let mut entries: Vec<Entry> = (0..80)
            .map(|i| entry(Kind::Lesson, &format!("Fag {i}"), "", &[]))
            .collect();
        entries[5].suggested = true;
        entries[2].suggested = true;
        assert_eq!(rank(&entries, ""), [2, 5]);
        assert_eq!(rank(&entries, "   "), [2, 5]);
        assert_eq!(rank(&entries, "fag").len(), MAX_RESULTS);
    }

    #[test]
    fn matching_works_in_every_script_the_app_is_translated_into() {
        let entries = [
            entry(Kind::View, "Розклад", "", &[]),
            entry(Kind::View, "Harmonogram", "", &[]),
            entry(Kind::View, "الجدول الدراسي", "", &[]),
            entry(Kind::View, "جدول زمانی", "", &[]),
            entry(Kind::View, "Jadwalka", "", &[]),
        ];
        assert_eq!(titles(&entries, "розк"), ["Розклад"]);
        assert_eq!(titles(&entries, "harmo"), ["Harmonogram"]);
        assert_eq!(titles(&entries, "الجدوَل"), ["الجدول الدراسي"]);
        assert_eq!(titles(&entries, "زمانی"), ["جدول زمانی"]);
        assert_eq!(titles(&entries, "JADWAL"), ["Jadwalka"]);
    }

    #[test]
    fn snippets_stay_on_one_line_and_cut_long_text() {
        assert_eq!(snippet("Læs  side 4\n til 9"), "Læs side 4 til 9");
        let long = "ord ".repeat(40);
        let cut = snippet(&long);
        assert!(cut.ends_with('…') && cut.chars().count() <= SNIPPET_CHARS + 1);
    }
}
