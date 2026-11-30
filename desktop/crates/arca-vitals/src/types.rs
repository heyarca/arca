use serde::{Deserialize, Serialize};

/// ConditionScores fields the screen shows; `None` means "not measured".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct ConditionScores {
    /// 0-100. How ready the body is for deep work.
    pub readiness: Option<i32>,
    /// 0-100, higher = more sympathetic load.
    pub stress: Option<i32>,
    /// 0-100 sleep quality for last night.
    pub sleep: Option<i32>,
    /// A live focus-depth measurement from minutes ago takes over the hero
    /// ring when present.
    pub live_focus: Option<i32>,
    /// Short lines explaining what moved the numbers.
    pub drivers: Vec<String>,
}

impl ConditionScores {
    /// Mirrors Swift `VitalsScores.isEmpty`: a bare driver line is not a
    /// measurement, so it does not make a day "available".
    pub fn is_empty(&self) -> bool {
        self.readiness.is_none()
            && self.stress.is_none()
            && self.sleep.is_none()
            && self.live_focus.is_none()
    }
}

/// One night of sleep as the phone staged it. The minute fields are required:
/// the Swift encoder always writes them (zero when the source could not stage
/// the night), and `sleep: null` is how "not measured" is expressed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ConditionSleep {
    pub asleep_minutes: i64,
    /// ISO 8601, as the Swift relay encoded it.
    pub bedtime: Option<String>,
    /// ISO 8601, as the Swift relay encoded it.
    pub wake_time: Option<String>,
    pub deep_minutes: i64,
    pub rem_minutes: i64,
    pub core_minutes: i64,
    /// Separate awakenings recorded during the night.
    pub awakenings: i64,
}

/// One hour of the day and how strongly the user focuses in it. `score` is
/// relative to the user's own best hour (1.0 = their peak). Same shape as the
/// Condition screen's `FocusWindowData`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct FocusWindowData {
    /// Local hour, 0-23.
    pub hour: i32,
    /// 0-1, normalized against the user's strongest hour.
    pub score: f64,
    /// How much observed focus time this bucket is based on.
    pub minutes_observed: i64,
}

/// One meal, logged by voice on a device and relayed. Same shape as the
/// Condition screen's `ConditionMeal`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ConditionMeal {
    /// ISO 8601, as the Swift relay encoded it.
    pub at: String,
    pub label: String,
    pub calories: f64,
    pub protein_grams: Option<f64>,
    pub carbs_grams: Option<f64>,
    pub fat_grams: Option<f64>,
    /// Set once the entry exists in HealthKit.
    pub written_to_health: bool,
}

/// One on-demand Watch measurement. The heart-rate field names keep the
/// Swift spellings (`meanHR`, `hrvSDNN`, ...), which `rename_all = "camelCase"`
/// alone would lower.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ConditionDeepMeasure {
    /// ISO 8601, as the Swift relay encoded it.
    pub started_at: String,
    pub seconds: i64,
    /// 0-100 focus depth computed on the Watch.
    pub focus_depth: i32,
    #[serde(rename = "meanHR")]
    pub mean_hr: f64,
    #[serde(rename = "minHR")]
    pub min_hr: f64,
    #[serde(rename = "maxHR")]
    pub max_hr: f64,
    /// SDNN in ms, when the Watch wrote one inside the measurement window.
    #[serde(rename = "hrvSDNN")]
    pub hrv_sdnn: Option<f64>,
    /// True when only the beat-interval estimate exists.
    #[serde(rename = "hasBeatIntervalSD")]
    pub has_beat_interval_sd: Option<bool>,
}

/// The calorie figures the Condition meals card shows, kept apart because they
/// come from different sources: ARCA's own meal log, Apple Health's food
/// total, and Apple Health's burned total.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct VitalsCalories {
    pub logged_calories: Option<f64>,
    pub health_calories: Option<f64>,
    pub burned_calories: Option<f64>,
}

impl VitalsCalories {
    pub fn is_empty(&self) -> bool {
        self.logged_calories.is_none()
            && self.health_calories.is_none()
            && self.burned_calories.is_none()
    }
}

/// When the phone last relayed and whether it is reachable. Same shape as the
/// Condition screen's `ConditionPhoneLink`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct ConditionPhoneLink {
    pub relayed_at: Option<String>,
    pub phone_seen: Option<bool>,
}

/// `GET api/arca/vitals/today` — everything the Condition screen needs for
/// the current day. Missing fields default; a response with no measurement
/// at all is refused by [`VitalsClient::today`] as
/// [`VitalsError::HealthUnavailable`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct VitalsToday {
    /// `yyyy-MM-dd` in the user's local calendar, per the Swift day key.
    pub day: Option<String>,
    pub scores: ConditionScores,
    pub sleep: Option<ConditionSleep>,
    pub focus_windows: Vec<FocusWindowData>,
    pub meals: Vec<ConditionMeal>,
    pub calories: VitalsCalories,
    pub deep_measures: Vec<ConditionDeepMeasure>,
    pub phone: Option<ConditionPhoneLink>,
}

impl VitalsToday {
    /// True when nothing in the day was measured. Phone-link metadata does
    /// not count: it says the phone relayed, not that it measured anything.
    pub fn is_empty(&self) -> bool {
        self.scores.is_empty()
            && self.sleep.is_none()
            && self.focus_windows.is_empty()
            && self.meals.is_empty()
            && self.deep_measures.is_empty()
            && self.calories.is_empty()
    }
}

/// The weekly focus ledger, matching the Condition screen's `ConditionLedger`
/// (`RecoveredTimeCard`). An all-zero ledger renders nothing in the UI, and
/// [`ConditionLedger::has_content`] mirrors that check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct ConditionLedger {
    pub zone_minutes: i64,
    pub absorbed: i64,
    pub escalated: i64,
    pub loops_closed: i64,
    pub absorb_rate: Option<f64>,
    pub best_day: Option<ConditionBestDay>,
    pub delta: Option<ConditionLedgerDelta>,
}

impl ConditionLedger {
    /// Mirrors the UI's `hasLedgerContent`.
    pub fn has_content(&self) -> bool {
        self.zone_minutes > 0 || self.absorbed > 0 || self.escalated > 0 || self.loops_closed > 0
    }
}

/// The strongest day of the week. `day` is whatever label the server keeps —
/// a Swift day key or a short weekday label.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ConditionBestDay {
    pub day: String,
    pub minutes: i64,
}

/// This week against last week.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ConditionLedgerDelta {
    pub improving: bool,
    pub percent: Option<f64>,
    pub minutes: Option<i64>,
}

/// The coach's conclusions from the week of vitals. Same shape as the
/// Condition screen's `ConditionCoach` and Swift's `VitalsCoachResult`; the
/// advice lines are the model's own Korean text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ConditionCoach {
    pub headline: String,
    pub sleep_advice: Vec<String>,
    pub focus_advice: Vec<String>,
    pub one_thing: String,
    /// ISO 8601, when the advice was generated.
    pub generated_at: String,
}

/// One day's scores inside [`VitalsWeek::days`], oldest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct VitalsDayScore {
    /// `yyyy-MM-dd` Swift day key.
    pub day: String,
    pub readiness: Option<i32>,
    pub stress: Option<i32>,
    pub sleep: Option<i32>,
    pub live_focus: Option<i32>,
}

impl VitalsDayScore {
    fn has_scores(&self) -> bool {
        self.readiness.is_some()
            || self.stress.is_some()
            || self.sleep.is_some()
            || self.live_focus.is_some()
    }
}

/// `GET api/arca/vitals/week` — the weekly summary behind the ledger and
/// coach cards.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct VitalsWeek {
    /// Day key the summary counts from. The server chooses the boundary; the
    /// desktop does not interpret it.
    pub week_of: Option<String>,
    pub ledger: Option<ConditionLedger>,
    pub coach: Option<ConditionCoach>,
    pub days: Vec<VitalsDayScore>,
}

impl VitalsWeek {
    /// True when the week carries no ledger content, no coach output, and no
    /// scored day.
    pub fn is_empty(&self) -> bool {
        self.ledger
            .as_ref()
            .is_none_or(|ledger| !ledger.has_content())
            && self.coach.is_none()
            && self.days.iter().all(|day| !day.has_scores())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY_FIXTURE: &str = include_str!("../tests/fixtures/today.json");
    const WEEK_FIXTURE: &str = include_str!("../tests/fixtures/week.json");

    #[test]
    fn decodes_the_full_today_fixture() {
        let today: VitalsToday = serde_json::from_str(TODAY_FIXTURE).unwrap();
        assert_eq!(today.day.as_deref(), Some("2026-11-30"));
        assert_eq!(
            today.scores,
            ConditionScores {
                readiness: Some(72),
                stress: Some(30),
                sleep: Some(77),
                live_focus: None,
                drivers: vec!["Slept 7h 10m".into()],
            }
        );
        let sleep = today.sleep.as_ref().expect("fixture sleep summary");
        assert_eq!(
            *sleep,
            ConditionSleep {
                asleep_minutes: 430,
                bedtime: Some("2026-11-29T23:05:00Z".into()),
                wake_time: Some("2026-11-30T07:15:00Z".into()),
                deep_minutes: 90,
                rem_minutes: 60,
                core_minutes: 280,
                awakenings: 2,
            }
        );
        assert_eq!(
            today.focus_windows,
            [
                FocusWindowData {
                    hour: 9,
                    score: 0.9,
                    minutes_observed: 140
                },
                FocusWindowData {
                    hour: 14,
                    score: 0.45,
                    minutes_observed: 30
                },
            ]
        );
        assert_eq!(
            today.meals,
            [ConditionMeal {
                at: "2026-11-30T12:20:00Z".into(),
                label: "Bibimbap".into(),
                calories: 620.0,
                protein_grams: Some(24.0),
                carbs_grams: Some(80.0),
                fat_grams: Some(18.0),
                written_to_health: false,
            }]
        );
        assert_eq!(
            today.calories,
            VitalsCalories {
                logged_calories: Some(620.0),
                health_calories: None,
                burned_calories: Some(310.0),
            }
        );
        let measure = &today.deep_measures[0];
        assert_eq!(measure.focus_depth, 71);
        assert_eq!(measure.mean_hr, 62.0);
        assert_eq!(measure.hrv_sdnn, None);
        assert_eq!(measure.has_beat_interval_sd, Some(true));
        let phone = today.phone.as_ref().expect("fixture phone link");
        assert_eq!(phone.relayed_at.as_deref(), Some("2026-11-30T07:20:00Z"));
        assert_eq!(phone.phone_seen, Some(true));
        assert!(!today.is_empty());
    }

    #[test]
    fn decodes_the_full_week_fixture() {
        let week: VitalsWeek = serde_json::from_str(WEEK_FIXTURE).unwrap();
        assert_eq!(week.week_of.as_deref(), Some("2026-11-23"));
        let ledger = week.ledger.as_ref().expect("fixture ledger");
        assert!(ledger.has_content());
        assert_eq!(ledger.zone_minutes, 200);
        assert_eq!(ledger.absorbed, 4);
        assert_eq!(ledger.loops_closed, 2);
        assert_eq!(ledger.absorb_rate, Some(0.8));
        assert_eq!(
            ledger.best_day,
            Some(ConditionBestDay {
                day: "Tue".into(),
                minutes: 95
            })
        );
        assert_eq!(
            ledger.delta,
            Some(ConditionLedgerDelta {
                improving: true,
                percent: Some(12.0),
                minutes: Some(35)
            })
        );
        let coach = week.coach.as_ref().expect("fixture coach");
        assert_eq!(coach.one_thing, "Protect 9-11am");
        assert!(coach.sleep_advice.len() == 1 && coach.focus_advice.is_empty());
        assert_eq!(week.days.len(), 2);
        assert_eq!(week.days[0].day, "2026-11-23");
        assert_eq!(week.days[0].readiness, Some(61));
        assert_eq!(week.days[1].live_focus, None);
        assert!(!week.is_empty());
    }

    #[test]
    fn an_empty_object_decodes_to_an_empty_day() {
        let today: VitalsToday = serde_json::from_str("{}").unwrap();
        assert_eq!(today, VitalsToday::default());
        assert!(today.is_empty());
    }

    #[test]
    fn unknown_wire_fields_are_ignored() {
        let body = r#"{"day":"2026-11-30","device":"iphone","updatedAt":"2026-11-30T08:00:00Z",
            "scores":{"readiness":72,"liveFocus":88,"extra":1}}"#;
        let today: VitalsToday = serde_json::from_str(body).unwrap();
        assert_eq!(today.scores.readiness, Some(72));
        assert_eq!(today.scores.live_focus, Some(88));
        assert!(!today.is_empty());
    }

    #[test]
    fn a_malformed_meal_rejects_the_response() {
        let body = r#"{"meals":[{"at":"2026-11-30T12:20:00Z","label":"Bibimbap"}]}"#;
        assert!(serde_json::from_str::<VitalsToday>(body).is_err());
    }

    #[test]
    fn a_null_sleep_summary_is_not_measured_but_scoring_still_counts() {
        let body = r#"{"scores":{"readiness":64},"sleep":null}"#;
        let today: VitalsToday = serde_json::from_str(body).unwrap();
        assert_eq!(today.sleep, None);
        assert!(!today.is_empty());
    }

    #[test]
    fn an_all_zero_ledger_has_no_content() {
        let week: VitalsWeek = serde_json::from_str(
            r#"{"ledger":{"zoneMinutes":0,"absorbed":0,"escalated":0,"loopsClosed":0}}"#,
        )
        .unwrap();
        assert!(week.is_empty());
    }

    #[test]
    fn day_keys_alone_do_not_make_a_week_available() {
        let week: VitalsWeek =
            serde_json::from_str(r#"{"weekOf":"2026-11-23","days":[{"day":"2026-11-23"}]}"#)
                .unwrap();
        assert!(week.is_empty());
    }
}
