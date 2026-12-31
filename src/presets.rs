use chrono::{NaiveDate, NaiveTime};
use chrono_tz::Tz;
use rusqlite::Connection;
use serde::Serialize;

use crate::db;
use crate::error::AppResult;
use crate::models::*;
use crate::timeutil::{add_days, date_start_ms, local_to_ms, shifted_now_date};

/// The default activity presets shown by the Android app on first launch.
pub const DEFAULT_ACTIVITIES: &[(&str, &str, &str)] = &[
    ("Games", "headphones", "#F53639"),
    ("Tv", "tv", "#F53639"),
    ("Youtube", "smart_display", "#F53639"),
    ("Exercise", "fitness_center", "#9C27B0"),
    ("Guitar", "music_note", "#9C27B0"),
    ("Language", "chat", "#9C27B0"),
    ("Meditate", "lightbulb", "#9C27B0"),
    ("Read", "book", "#673AB7"),
    ("Chores", "assignment", "#3F51B5"),
    ("Cleaning", "delete", "#3F51B5"),
    ("Indoors", "extension", "#3F51B5"),
    ("Outdoors", "directions_walk", "#3F51B5"),
    ("Shopping", "shopping_cart", "#3F51B5"),
    ("Breakfast", "coffee", "#03A9F4"),
    ("Cooking", "restaurant", "#03A9F4"),
    ("Dinner", "local_bar", "#03A9F4"),
    ("Lunch", "restaurant_menu", "#03A9F4"),
    ("Commute", "directions_bus", "#4CAF50"),
    ("Sleep", "bed", "#4CAF50"),
    ("Work", "work", "#4CAF50"),
];

#[derive(Debug, Clone, Serialize)]
pub struct DefaultPresetResult {
    pub created: Vec<RecordType>,
}

/// Adds the default activities that are not present yet (matched by name).
pub fn add_default_activities(conn: &Connection) -> AppResult<DefaultPresetResult> {
    let existing = db::list_record_types(conn, true)?;
    let mut created = Vec::new();
    for (name, icon, color) in DEFAULT_ACTIVITIES {
        if existing.iter().any(|t| t.name.eq_ignore_ascii_case(name)) {
            continue;
        }
        let record_type = db::create_record_type(
            conn,
            &RecordTypeInput {
                name: name.to_string(),
                icon: icon.to_string(),
                color: color.to_string(),
                end_color: None,
                gradient_angle: None,
                hidden: false,
                default_duration_secs: 0,
                note: String::new(),
                category_ids: vec![],
                tag_ids: vec![],
                default_tag_ids: vec![],
            },
        )?;
        created.push(record_type);
    }
    Ok(DefaultPresetResult { created })
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct DemoResult {
    pub activities_created: i64,
    pub categories_created: i64,
    pub tags_created: i64,
    pub goals_created: i64,
    pub records_created: i64,
    pub running_started: bool,
}

/// Creates a populated demo data set: default activities with categories,
/// tags, goals and two weeks of realistic records ending at `now_ms`.
pub fn seed_demo(conn: &Connection, tz: Tz, now_ms: i64) -> AppResult<DemoResult> {
    let mut result = DemoResult::default();
    let before = db::list_record_types(conn, true)?;
    add_default_activities(conn)?;
    let mut types = db::list_record_types(conn, true)?;
    result.activities_created = (types.len() - before.len()) as i64;

    if !types.iter().any(|t| t.name == "Read") {
        // A user who renamed every activity still gets a usable demo.
        return Ok(result);
    }

    // Categories with their color and activities.
    let category_defs: &[(&str, &str, &[&str])] = &[
        (
            "Entertainment",
            "#F53639",
            &["Games", "Tv", "Youtube", "Guitar"],
        ),
        ("Learning", "#673AB7", &["Language", "Read"]),
        ("Health", "#9C27B0", &["Exercise", "Meditate", "Sleep"]),
        (
            "Chores",
            "#3F51B5",
            &["Chores", "Cleaning", "Indoors", "Outdoors", "Shopping"],
        ),
        (
            "Food",
            "#03A9F4",
            &["Breakfast", "Cooking", "Dinner", "Lunch"],
        ),
        ("Work", "#4CAF50", &["Work", "Commute"]),
    ];
    let existing_categories = db::list_categories(conn)?;
    for (name, color, activity_names) in category_defs {
        let category = match existing_categories.iter().find(|c| c.name == *name) {
            Some(existing) => existing.clone(),
            None => {
                let created = db::create_category(
                    conn,
                    &CategoryInput {
                        name: name.to_string(),
                        color: color.to_string(),
                        note: String::new(),
                    },
                )?;
                result.categories_created += 1;
                created
            }
        };
        for activity_name in *activity_names {
            let id = type_id(&types, activity_name);
            if id == 0 {
                continue;
            }
            if let Some(record_type) = types.iter_mut().find(|t| t.id == id) {
                if !record_type.category_ids.contains(&category.id) {
                    record_type.category_ids.push(category.id);
                    record_type.name = record_type.name.clone();
                    let input = RecordTypeInput {
                        name: record_type.name.clone(),
                        icon: record_type.icon.clone(),
                        color: record_type.color.clone(),
                        end_color: record_type.end_color.clone(),
                        gradient_angle: record_type.gradient_angle,
                        hidden: record_type.hidden,
                        default_duration_secs: record_type.default_duration_secs,
                        note: record_type.note.clone(),
                        category_ids: record_type.category_ids.clone(),
                        tag_ids: record_type.tag_ids.clone(),
                        default_tag_ids: record_type.default_tag_ids.clone(),
                    };
                    *record_type = db::update_record_type(conn, id, &input)?;
                }
            }
        }
    }
    types = db::list_record_types(conn, true)?;

    // Tags.
    let existing_tags = db::list_tags(conn, true)?;
    let ensure_tag = |conn: &Connection,
                      name: &str,
                      icon: &str,
                      color: &str,
                      value_type: i64,
                      suffix: &str,
                      type_ids: Vec<i64>|
     -> AppResult<RecordTag> {
        if let Some(existing) = existing_tags.iter().find(|t| t.name == name) {
            return Ok(existing.clone());
        }
        db::create_tag(
            conn,
            &RecordTagInput {
                name: name.to_string(),
                icon: icon.to_string(),
                color: color.to_string(),
                icon_color_source: 0,
                note: String::new(),
                value_type,
                value_suffix: suffix.to_string(),
                record_type_ids: type_ids,
            },
        )
    };
    let read_id = type_id(&types, "Read");
    let mood_types: Vec<i64> = ["Guitar", "Youtube", "Games", "Tv", "Exercise"]
        .iter()
        .map(|name| type_id(&types, name))
        .filter(|id| *id > 0)
        .collect();
    let place_types: Vec<i64> = ["Outdoors", "Shopping", "Exercise", "Commute"]
        .iter()
        .map(|name| type_id(&types, name))
        .filter(|id| *id > 0)
        .collect();
    let mood_tag = ensure_tag(conn, "Mood", "mood", "#9C27B0", 1, "/10", mood_types)?;
    let book_tag = ensure_tag(conn, "Book", "book", "#673AB7", 0, "", vec![read_id])?;
    let place_tag = ensure_tag(conn, "Place", "place", "#009688", 0, "", place_types)?;
    let before_tags = existing_tags.len();
    let after_tags = db::list_tags(conn, true)?.len();
    result.tags_created = (after_tags - before_tags) as i64;

    // Default tags for some activities: starting "Read" auto-assigns the Book tag.
    if let Some(read_type) = types.iter().find(|t| t.id == read_id) {
        if !read_type.default_tag_ids.contains(&book_tag.id) {
            let input = RecordTypeInput {
                name: read_type.name.clone(),
                icon: read_type.icon.clone(),
                color: read_type.color.clone(),
                end_color: read_type.end_color.clone(),
                gradient_angle: read_type.gradient_angle,
                hidden: read_type.hidden,
                default_duration_secs: read_type.default_duration_secs,
                note: read_type.note.clone(),
                category_ids: read_type.category_ids.clone(),
                tag_ids: read_type.tag_ids.clone(),
                default_tag_ids: vec![book_tag.id],
            };
            db::update_record_type(conn, read_id, &input)?;
        }
    }

    // Goals: daily reading goal, daily YouTube limit, weekly exercise goal.
    let existing_goals = db::list_goals(conn)?;
    let mut add_goal = |owner_type: i64,
                        owner_id: i64,
                        range: i64,
                        goal_type: i64,
                        subtype: i64,
                        value: i64,
                        days: &str|
     -> AppResult<()> {
        if owner_id == 0 {
            return Ok(());
        }
        let exists = existing_goals.iter().any(|g| {
            g.owner_type == owner_type
                && g.owner_id == owner_id
                && g.range == range
                && g.goal_type == goal_type
        });
        if exists {
            return Ok(());
        }
        db::create_goal(
            conn,
            &GoalInput {
                owner_type,
                owner_id,
                range,
                goal_type,
                subtype,
                value,
                days_of_week: days.to_string(),
            },
        )?;
        result.goals_created += 1;
        Ok(())
    };
    add_goal(
        GOAL_OWNER_ACTIVITY,
        read_id,
        GOAL_RANGE_DAILY,
        GOAL_TYPE_DURATION,
        GOAL_SUBTYPE_GOAL,
        30 * 60,
        "1111111",
    )?;
    add_goal(
        GOAL_OWNER_ACTIVITY,
        type_id(&types, "Youtube"),
        GOAL_RANGE_DAILY,
        GOAL_TYPE_DURATION,
        GOAL_SUBTYPE_LIMIT,
        2 * 3600,
        "1111111",
    )?;
    add_goal(
        GOAL_OWNER_ACTIVITY,
        type_id(&types, "Exercise"),
        GOAL_RANGE_WEEKLY,
        GOAL_TYPE_DURATION,
        GOAL_SUBTYPE_GOAL,
        3 * 3600,
        "1111111",
    )?;
    add_goal(
        GOAL_OWNER_ACTIVITY,
        type_id(&types, "Meditate"),
        GOAL_RANGE_DAILY,
        GOAL_TYPE_COUNT,
        GOAL_SUBTYPE_GOAL,
        1,
        "1111111",
    )?;
    add_goal(
        GOAL_OWNER_CATEGORY,
        category_defs
            .iter()
            .find(|(name, _, _)| *name == "Learning")
            .and_then(|(name, _, _)| {
                db::list_categories(conn)
                    .ok()?
                    .into_iter()
                    .find(|c| c.name == *name)
                    .map(|c| c.id)
            })
            .unwrap_or(0),
        GOAL_RANGE_DAILY,
        GOAL_TYPE_DURATION,
        GOAL_SUBTYPE_GOAL,
        45 * 60,
        "1111111",
    )?;

    // Demo records for the last two weeks, deterministic.
    let today = shifted_now_date(tz, now_ms, 0);
    let mut rng: u64 = 0x5EED_2026;
    let mut next = || -> u64 {
        rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        rng >> 33
    };

    #[derive(Clone, Copy)]
    struct Block {
        start: (u32, u32),
        end: (u32, u32),
        activity: &'static str,
        comment: &'static str,
    }

    let blocks: &[Block] = &[
        Block {
            start: (7, 30),
            end: (7, 55),
            activity: "Breakfast",
            comment: "",
        },
        Block {
            start: (8, 0),
            end: (8, 35),
            activity: "Commute",
            comment: "",
        },
        Block {
            start: (8, 40),
            end: (12, 0),
            activity: "Work",
            comment: "",
        },
        Block {
            start: (12, 0),
            end: (12, 35),
            activity: "Lunch",
            comment: "",
        },
        Block {
            start: (12, 40),
            end: (17, 0),
            activity: "Work",
            comment: "",
        },
        Block {
            start: (17, 5),
            end: (17, 35),
            activity: "Commute",
            comment: "",
        },
        Block {
            start: (18, 10),
            end: (18, 45),
            activity: "Exercise",
            comment: "",
        },
        Block {
            start: (18, 55),
            end: (19, 30),
            activity: "Cooking",
            comment: "",
        },
        Block {
            start: (19, 30),
            end: (20, 0),
            activity: "Dinner",
            comment: "",
        },
        Block {
            start: (20, 10),
            end: (21, 30),
            activity: "Youtube",
            comment: "",
        },
        Block {
            start: (21, 30),
            end: (21, 55),
            activity: "Read",
            comment: "Moby Dick",
        },
        Block {
            start: (22, 0),
            end: (22, 45),
            activity: "Guitar",
            comment: "",
        },
        Block {
            start: (22, 50),
            end: (22, 58),
            activity: "Meditate",
            comment: "",
        },
    ];

    let now = now_ms;
    let mut created_records = 0i64;
    let mut running_started = false;

    for day_offset in (0..14).rev() {
        let date = add_days(today, -day_offset);
        let weekday_ix = chrono::Datelike::weekday(&date).num_days_from_monday() as usize;
        let weekend = weekday_ix >= 5;
        let day_start = date_start_ms(tz, date);

        let mut day_blocks: Vec<Block> = blocks
            .iter()
            .copied()
            .filter(|b| {
                let name = b.activity;
                if weekend && matches!(name, "Work" | "Commute") {
                    return false;
                }
                if !weekend && matches!(name, "Guitar") && weekday_ix % 2 == 1 {
                    return false;
                }
                true
            })
            .collect();
        if weekend {
            day_blocks.extend([
                Block {
                    start: (9, 30),
                    end: (10, 15),
                    activity: "Cleaning",
                    comment: "",
                },
                Block {
                    start: (10, 30),
                    end: (11, 15),
                    activity: "Shopping",
                    comment: "",
                },
                Block {
                    start: (14, 0),
                    end: (15, 0),
                    activity: "Games",
                    comment: "",
                },
                Block {
                    start: (15, 15),
                    end: (16, 0),
                    activity: "Read",
                    comment: "Moby Dick",
                },
                Block {
                    start: (17, 0),
                    end: (17, 40),
                    activity: "Outdoors",
                    comment: "",
                },
            ]);
            day_blocks.sort_by_key(|b| b.start);
        }

        let mut last_end: i64 = 0;
        for block in &day_blocks {
            let type_name = block.activity;
            let id = type_id(&types, type_name);
            if id == 0 {
                continue;
            }
            let start_time = NaiveTime::from_hms_opt(block.start.0, block.start.1, 0).unwrap();
            let end_time = NaiveTime::from_hms_opt(block.end.0, block.end.1, 0).unwrap();
            let mut start = local_to_ms(tz, date.and_time(start_time));
            let mut end = local_to_ms(tz, date.and_time(end_time));
            // Jitter each block slightly so days are not identical.
            let jitter_mins = (next() % 11) as i64 - 5; // -5..5 minutes
            start += jitter_mins * 60_000;
            end += ((next() % 7) as i64 - 3) * 60_000;
            start -= start.rem_euclid(1000);
            end -= end.rem_euclid(1000);
            if start < day_start || end <= start || start <= last_end {
                continue;
            }
            let is_today = day_offset == 0;
            if end > now {
                // A block in progress right now becomes a running timer.
                if !is_today {
                    continue;
                }
                if start < now - 45_000 && !running_started {
                    let tags =
                        demo_tags_for(type_name, &mood_tag, &book_tag, &place_tag, &mut next);
                    db::upsert_running(
                        conn,
                        &RunningRecord {
                            type_id: id,
                            time_started: start,
                            comment: block.comment.to_string(),
                            tags,
                        },
                    )?;
                    running_started = true;
                }
                break;
            }
            let tags = demo_tags_for(type_name, &mood_tag, &book_tag, &place_tag, &mut next);
            db::create_record(
                conn,
                &RecordInput {
                    type_id: id,
                    time_started: start,
                    time_ended: end,
                    comment: block.comment.to_string(),
                    tags,
                },
            )?;
            created_records += 1;
            last_end = end;
        }
    }
    result.records_created = created_records;
    result.running_started = running_started;
    let _ = types;
    Ok(result)
}

fn demo_tags_for(
    activity: &str,
    mood: &RecordTag,
    book: &RecordTag,
    place: &RecordTag,
    next: &mut dyn FnMut() -> u64,
) -> Vec<TagValue> {
    let mut tags = Vec::new();
    if activity == "Read" {
        tags.push(TagValue {
            tag_id: book.id,
            value: None,
        });
    }
    // Some evening records carry a mood value and a place.
    if matches!(activity, "Guitar" | "Youtube" | "Games" | "Tv" | "Exercise")
        && next().is_multiple_of(2)
    {
        tags.push(TagValue {
            tag_id: mood.id,
            value: Some(6.0 + (next() % 4) as f64),
        });
    }
    if matches!(activity, "Outdoors" | "Shopping" | "Exercise") && next().is_multiple_of(2) {
        tags.push(TagValue {
            tag_id: place.id,
            value: None,
        });
    }
    tags
}

#[allow(dead_code)]
fn date_at(date: NaiveDate, hour: u32, minute: u32) -> chrono::NaiveDateTime {
    date.and_time(NaiveTime::from_hms_opt(hour, minute, 0).unwrap())
}

fn type_id(types: &[RecordType], name: &str) -> i64 {
    types
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case(name))
        .map(|t| t.id)
        .unwrap_or(0)
}
