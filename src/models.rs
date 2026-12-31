use serde::{Deserialize, Serialize};

/// Pseudo activity id for untracked time in statistics, records and archive views.
pub const UNTRACKED_ITEM_ID: i64 = -1;
/// Pseudo id for records of activities without a category, or records without tags.
pub const UNCATEGORIZED_ITEM_ID: i64 = -2;

pub const GOAL_OWNER_ACTIVITY: i64 = 0;
pub const GOAL_OWNER_CATEGORY: i64 = 1;
pub const GOAL_OWNER_TAG: i64 = 2;

pub const GOAL_RANGE_SESSION: i64 = 0;
pub const GOAL_RANGE_DAILY: i64 = 1;
pub const GOAL_RANGE_WEEKLY: i64 = 2;
pub const GOAL_RANGE_MONTHLY: i64 = 3;
pub const GOAL_RANGE_YEARLY: i64 = 4;
pub const GOAL_RANGE_OVERALL: i64 = 5;

pub const GOAL_TYPE_DURATION: i64 = 0;
pub const GOAL_TYPE_COUNT: i64 = 1;

pub const GOAL_SUBTYPE_GOAL: i64 = 0;
pub const GOAL_SUBTYPE_LIMIT: i64 = 1;

/// A tag attached to a record (or running record) with an optional numeric value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TagValue {
    pub tag_id: i64,
    #[serde(default)]
    pub value: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordType {
    pub id: i64,
    pub name: String,
    pub icon: String,
    pub color: String,
    pub end_color: Option<String>,
    pub gradient_angle: Option<i64>,
    pub hidden: bool,
    pub default_duration_secs: i64,
    pub note: String,
    pub archived: bool,
    pub sort_order: i64,
    pub category_ids: Vec<i64>,
    pub tag_ids: Vec<i64>,
    pub default_tag_ids: Vec<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RecordTypeInput {
    pub name: String,
    #[serde(default)]
    pub icon: String,
    pub color: String,
    #[serde(default)]
    pub end_color: Option<String>,
    #[serde(default)]
    pub gradient_angle: Option<i64>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub default_duration_secs: i64,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub category_ids: Vec<i64>,
    #[serde(default)]
    pub tag_ids: Vec<i64>,
    #[serde(default)]
    pub default_tag_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub color: String,
    pub note: String,
    pub sort_order: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CategoryInput {
    pub name: String,
    #[serde(default = "default_color")]
    pub color: String,
    #[serde(default)]
    pub note: String,
}

fn default_color() -> String {
    "#607D8B".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordTag {
    pub id: i64,
    pub name: String,
    pub icon: String,
    pub color: String,
    /// When non-zero, the tag takes its color and icon from this activity.
    pub icon_color_source: i64,
    pub archived: bool,
    pub note: String,
    /// 0 = no value, 1 = numeric value.
    pub value_type: i64,
    pub value_suffix: String,
    pub sort_order: i64,
    /// Empty means the tag is common and can be used on every activity.
    pub record_type_ids: Vec<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RecordTagInput {
    pub name: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default = "default_color")]
    pub color: String,
    #[serde(default)]
    pub icon_color_source: i64,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub value_type: i64,
    #[serde(default)]
    pub value_suffix: String,
    #[serde(default)]
    pub record_type_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub id: i64,
    pub type_id: i64,
    pub time_started: i64,
    pub time_ended: i64,
    pub comment: String,
    #[serde(default)]
    pub tags: Vec<TagValue>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RecordInput {
    pub type_id: i64,
    pub time_started: i64,
    pub time_ended: i64,
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub tags: Vec<TagValue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunningRecord {
    /// The id of a running record is its activity id.
    pub type_id: i64,
    pub time_started: i64,
    pub comment: String,
    #[serde(default)]
    pub tags: Vec<TagValue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Goal {
    pub id: i64,
    pub owner_type: i64,
    pub owner_id: i64,
    pub range: i64,
    pub goal_type: i64,
    pub subtype: i64,
    /// Seconds for duration goals, count for count goals.
    pub value: i64,
    /// Seven characters, Monday first: '1' means the goal is active on that weekday.
    pub days_of_week: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GoalInput {
    pub owner_type: i64,
    pub owner_id: i64,
    pub range: i64,
    pub goal_type: i64,
    #[serde(default)]
    pub subtype: i64,
    pub value: i64,
    #[serde(default = "default_days_of_week")]
    pub days_of_week: String,
}

pub fn default_days_of_week() -> String {
    "1111111".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PomodoroSettings {
    pub focus_secs: i64,
    pub break_secs: i64,
    pub long_break_secs: i64,
    pub periods_until_long_break: i64,
    pub auto_start_type_ids: Vec<i64>,
}

impl Default for PomodoroSettings {
    fn default() -> Self {
        Self {
            focus_secs: 25 * 60,
            break_secs: 5 * 60,
            long_break_secs: 15 * 60,
            periods_until_long_break: 4,
            auto_start_type_ids: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub dark_mode: String,
    pub use_24h: bool,
    pub show_seconds: bool,
    pub duration_format: String,
    pub first_day_of_week: u8,
    pub start_of_day_shift_mins: i64,
    pub show_repeat_button: bool,
    pub repeat_button_mode: String,
    pub show_untracked_in_records: bool,
    pub show_untracked_in_statistics: bool,
    pub ignore_short_untracked_secs: i64,
    pub untracked_days_of_week: String,
    pub untracked_range_enabled: bool,
    pub untracked_range_start_secs: i64,
    pub untracked_range_end_secs: i64,
    pub allow_multitasking: bool,
    pub ignore_short_records_secs: i64,
    pub enable_pomodoro: bool,
    pub show_goals_tab: bool,
    pub cards_per_row: u8,
    pub type_order: String,
    pub chart_filter_type: String,
    pub keep_statistics_range: bool,
    pub pomodoro: PomodoroSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark_mode: "system".to_string(),
            use_24h: true,
            show_seconds: false,
            duration_format: "hours".to_string(),
            first_day_of_week: 1,
            start_of_day_shift_mins: 0,
            show_repeat_button: true,
            repeat_button_mode: "last".to_string(),
            show_untracked_in_records: true,
            show_untracked_in_statistics: true,
            ignore_short_untracked_secs: 0,
            untracked_days_of_week: "1111111".to_string(),
            untracked_range_enabled: false,
            untracked_range_start_secs: 0,
            untracked_range_end_secs: 0,
            allow_multitasking: true,
            ignore_short_records_secs: 0,
            enable_pomodoro: true,
            show_goals_tab: false,
            cards_per_row: 5,
            type_order: "manual".to_string(),
            chart_filter_type: "activity".to_string(),
            keep_statistics_range: false,
            pomodoro: PomodoroSettings::default(),
        }
    }
}

impl Settings {
    /// Normalizes values that come from clients or older saved data.
    pub fn sanitize(mut self) -> Self {
        let defaults = Settings::default();
        if !matches!(self.dark_mode.as_str(), "system" | "light" | "dark") {
            self.dark_mode = defaults.dark_mode;
        }
        if !matches!(
            self.duration_format.as_str(),
            "hours" | "proportional" | "minutes" | "days"
        ) {
            self.duration_format = defaults.duration_format;
        }
        if !(1..=7).contains(&self.first_day_of_week) {
            self.first_day_of_week = defaults.first_day_of_week;
        }
        if !matches!(self.repeat_button_mode.as_str(), "last" | "before_last") {
            self.repeat_button_mode = defaults.repeat_button_mode;
        }
        if !matches!(self.type_order.as_str(), "manual" | "name" | "color") {
            self.type_order = defaults.type_order;
        }
        if !matches!(
            self.chart_filter_type.as_str(),
            "activity" | "category" | "tag"
        ) {
            self.chart_filter_type = defaults.chart_filter_type;
        }
        self.start_of_day_shift_mins = self.start_of_day_shift_mins.clamp(-720, 720);
        self.cards_per_row = self.cards_per_row.clamp(2, 10);
        self.ignore_short_untracked_secs = self.ignore_short_untracked_secs.max(0);
        self.ignore_short_records_secs = self.ignore_short_records_secs.max(0);
        if self.untracked_days_of_week.len() != 7
            || !self
                .untracked_days_of_week
                .chars()
                .all(|c| c == '0' || c == '1')
        {
            self.untracked_days_of_week = defaults.untracked_days_of_week;
        }
        self.untracked_range_start_secs = self.untracked_range_start_secs.clamp(0, 86_400);
        self.untracked_range_end_secs = self.untracked_range_end_secs.clamp(0, 86_400);
        self.pomodoro.focus_secs = self.pomodoro.focus_secs.clamp(0, 86_400);
        self.pomodoro.break_secs = self.pomodoro.break_secs.clamp(0, 86_400);
        self.pomodoro.long_break_secs = self.pomodoro.long_break_secs.clamp(0, 86_400);
        self.pomodoro.periods_until_long_break =
            self.pomodoro.periods_until_long_break.clamp(0, 100);
        self
    }
}
