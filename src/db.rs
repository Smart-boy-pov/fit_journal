use crate::data::{default_catalog, ExerciseInfo};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub const DB_FILE: &str = "fit_journal.db";

pub fn clean_zero(v: f64) -> f64 {
    if !v.is_finite() || v.abs() < 1e-9 {
        0.0
    } else {
        v
    }
}

pub fn fmt_num(v: f64) -> String {
    let v = clean_zero(v);
    if (v - v.round()).abs() < 1e-6 {
        format!("{:.0}", v.round())
    } else {
        let s = format!("{:.2}", v);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

pub fn parse_num(s: &str) -> f64 {
    clean_zero(s.trim().replace(',', ".").parse::<f64>().unwrap_or(0.0))
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum SetType {
    Warmup,
    Working,
    Drop,
}

impl SetType {
    pub fn next(self) -> Self {
        match self {
            SetType::Working => SetType::Warmup,
            SetType::Warmup => SetType::Drop,
            SetType::Drop => SetType::Working,
        }
    }
    pub fn short(self) -> &'static str {
        match self {
            SetType::Working => "Р",
            SetType::Warmup => "М",
            SetType::Drop => "Д",
        }
    }
    pub fn color(self) -> &'static str {
        match self {
            SetType::Working => "#3b82f6",
            SetType::Warmup => "#eab308",
            SetType::Drop => "#a855f7",
        }
    }
    pub fn as_db(self) -> &'static str {
        match self {
            SetType::Working => "working",
            SetType::Warmup => "warmup",
            SetType::Drop => "drop",
        }
    }
    pub fn from_db(s: &str) -> Self {
        match s {
            "warmup" => SetType::Warmup,
            "drop" => SetType::Drop,
            _ => SetType::Working,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct WorkoutSet {
    pub weight: String,
    pub reps: String,
    pub rpe: String,
    pub set_type: SetType,
    pub done: bool,
}

#[derive(Clone, PartialEq)]
pub struct ActiveExercise {
    pub name: String,
    pub muscle_group: String,
    pub description: String,
    pub video_url: String,
    pub sets: Vec<WorkoutSet>,
    pub show_info: bool,
}

#[derive(Clone, PartialEq)]
pub struct CompletedWorkout {
    pub id: i64,
    pub date: String,
    pub iso_date: String,
    pub title: String,
    pub total_volume: f64,
    pub done_sets: usize,
    pub exercises: Vec<ActiveExercise>,
}

#[derive(Clone, PartialEq)]
pub struct CatalogItem {
    pub info: ExerciseInfo,
    pub is_custom: bool,
    pub is_favorite: bool,
}

#[derive(Clone, PartialEq)]
pub struct UserProfile {
    pub id: i64,
    pub google_sub: String,
    pub google_email: String,
    pub name: String,
    pub height_cm: String,
    pub weight_kg: String,
    pub chest_cm: String,
    pub waist_cm: String,
    pub biceps_cm: String,
    pub thigh_cm: String,
    pub default_rest_sec: u32,
    pub google_client_id: String,
    pub google_client_secret: String,
    pub google_refresh_token: String,
}

impl Default for UserProfile {
    fn default() -> Self {
        Self {
            id: 1,
            google_sub: String::new(),
            google_email: String::new(),
            name: "Атлет".into(),
            height_cm: "178".into(),
            weight_kg: "78".into(),
            chest_cm: String::new(),
            waist_cm: String::new(),
            biceps_cm: String::new(),
            thigh_cm: String::new(),
            default_rest_sec: 90,
            google_client_id: String::new(),
            google_client_secret: String::new(),
            google_refresh_token: String::new(),
        }
    }
}

#[derive(Clone, Default)]
pub struct AppData {
    pub profile: UserProfile,
    pub catalog: Vec<CatalogItem>,
    pub history: Vec<CompletedWorkout>,
}

fn open_conn() -> rusqlite::Result<Connection> {
    let conn = Connection::open(db_path())?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    Ok(conn)
}

pub fn db_path() -> std::path::PathBuf {
    #[cfg(target_os = "android")]
    {
        let dir = std::path::PathBuf::from("/data/data/com.fitjournal.app/files");
        let _ = std::fs::create_dir_all(&dir);
        return dir.join(DB_FILE);
    }
    #[cfg(not(target_os = "android"))]
    {
        std::path::PathBuf::from(DB_FILE)
    }
}

pub fn init_db() -> rusqlite::Result<()> {
    let conn = open_conn()?;
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS users (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            google_sub TEXT NOT NULL DEFAULT '',
            google_email TEXT NOT NULL DEFAULT '',
            name TEXT NOT NULL DEFAULT 'Атлет',
            height_cm TEXT NOT NULL DEFAULT '178',
            weight_kg TEXT NOT NULL DEFAULT '78',
            chest_cm TEXT NOT NULL DEFAULT '',
            waist_cm TEXT NOT NULL DEFAULT '',
            biceps_cm TEXT NOT NULL DEFAULT '',
            thigh_cm TEXT NOT NULL DEFAULT '',
            default_rest_sec INTEGER NOT NULL DEFAULT 90,
            google_client_id TEXT NOT NULL DEFAULT '',
            google_client_secret TEXT NOT NULL DEFAULT '',
            google_refresh_token TEXT NOT NULL DEFAULT ''
        );

        CREATE TABLE IF NOT EXISTS muscle_groups (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL UNIQUE
        );

        CREATE TABLE IF NOT EXISTS exercises (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL UNIQUE,
            muscle_group_id INTEGER NOT NULL REFERENCES muscle_groups(id),
            equipment TEXT NOT NULL DEFAULT '',
            description TEXT NOT NULL DEFAULT '',
            video_url TEXT NOT NULL DEFAULT '',
            is_custom INTEGER NOT NULL DEFAULT 0,
            is_favorite INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS workouts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            title TEXT NOT NULL,
            date_display TEXT NOT NULL,
            iso_date TEXT NOT NULL,
            total_volume REAL NOT NULL DEFAULT 0.0,
            done_sets INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS workout_exercises (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            workout_id INTEGER NOT NULL REFERENCES workouts(id) ON DELETE CASCADE,
            exercise_id INTEGER NOT NULL REFERENCES exercises(id),
            position INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS workout_sets (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            workout_exercise_id INTEGER NOT NULL REFERENCES workout_exercises(id) ON DELETE CASCADE,
            set_order INTEGER NOT NULL,
            weight REAL NOT NULL DEFAULT 0.0,
            reps INTEGER NOT NULL DEFAULT 0,
            rpe TEXT NOT NULL DEFAULT '8',
            set_type TEXT NOT NULL DEFAULT 'working',
            done INTEGER NOT NULL DEFAULT 0
        );

        INSERT OR IGNORE INTO users (id) VALUES (1);
        "#,
    )?;

    // Начальное заполнение нормализованного справочника мышц и упражнений
    for item in default_catalog() {
        let gid = ensure_muscle_group(&conn, &item.muscle_group)?;
        conn.execute(
            "INSERT OR IGNORE INTO exercises (name, muscle_group_id, equipment, description, video_url, is_custom, is_favorite)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, 0)",
            params![item.name, gid, item.equipment, item.description, item.video_url],
        )?;
    }

    Ok(())
}

fn ensure_muscle_group(conn: &Connection, name: &str) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT OR IGNORE INTO muscle_groups (name) VALUES (?1)",
        params![name],
    )?;
    conn.query_row(
        "SELECT id FROM muscle_groups WHERE name = ?1",
        params![name],
        |r| r.get(0),
    )
}

pub fn load_all_data() -> AppData {
    let _ = init_db();
    let Ok(conn) = open_conn() else {
        return AppData::default();
    };

    let profile = conn
        .query_row(
            "SELECT id, google_sub, google_email, name, height_cm, weight_kg, chest_cm, waist_cm, biceps_cm, thigh_cm, default_rest_sec, google_client_id, google_client_secret, google_refresh_token
             FROM users WHERE id = 1",
            [],
            |r| {
                Ok(UserProfile {
                    id: r.get(0)?,
                    google_sub: r.get(1)?,
                    google_email: r.get(2)?,
                    name: r.get(3)?,
                    height_cm: r.get(4)?,
                    weight_kg: r.get(5)?,
                    chest_cm: r.get(6)?,
                    waist_cm: r.get(7)?,
                    biceps_cm: r.get(8)?,
                    thigh_cm: r.get(9)?,
                    default_rest_sec: r.get::<_, i64>(10)?.clamp(15, 600) as u32,
                    google_client_id: r.get(11)?,
                    google_client_secret: r.get(12)?,
                    google_refresh_token: r.get(13)?,
                })
            },
        )
        .unwrap_or_default();

    let mut catalog = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT e.name, m.name, e.equipment, e.description, e.video_url, e.is_custom, e.is_favorite
         FROM exercises e
         JOIN muscle_groups m ON m.id = e.muscle_group_id
         ORDER BY e.id ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok(CatalogItem {
                info: ExerciseInfo {
                    name: r.get(0)?,
                    muscle_group: r.get(1)?,
                    equipment: r.get(2)?,
                    description: r.get(3)?,
                    video_url: r.get(4)?,
                },
                is_custom: r.get::<_, i64>(5)? != 0,
                is_favorite: r.get::<_, i64>(6)? != 0,
            })
        }) {
            for item in rows.flatten() {
                catalog.push(item);
            }
        }
    }

    let mut history = Vec::new();
    if let Ok(mut w_stmt) = conn.prepare(
        "SELECT id, title, date_display, iso_date, total_volume, done_sets
         FROM workouts WHERE user_id = 1 ORDER BY id DESC",
    ) {
        let workouts_raw: Vec<(i64, String, String, String, f64, usize)> = w_stmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    clean_zero(r.get(4)?),
                    r.get::<_, i64>(5)?.max(0) as usize,
                ))
            })
            .map(|iter| iter.flatten().collect())
            .unwrap_or_default();

        for (wid, title, date, iso_date, total_volume, done_sets) in workouts_raw {
            let mut exercises = Vec::new();
            if let Ok(mut ex_stmt) = conn.prepare(
                "SELECT we.id, e.name, m.name, e.description, e.video_url
                 FROM workout_exercises we
                 JOIN exercises e ON e.id = we.exercise_id
                 JOIN muscle_groups m ON m.id = e.muscle_group_id
                 WHERE we.workout_id = ?1
                 ORDER BY we.position ASC",
            ) {
                let ex_rows: Vec<(i64, String, String, String, String)> = ex_stmt
                    .query_map(params![wid], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                    })
                    .map(|iter| iter.flatten().collect())
                    .unwrap_or_default();

                for (we_id, name, muscle_group, description, video_url) in ex_rows {
                    let mut sets = Vec::new();
                    if let Ok(mut s_stmt) = conn.prepare(
                        "SELECT weight, reps, rpe, set_type, done
                         FROM workout_sets
                         WHERE workout_exercise_id = ?1
                         ORDER BY set_order ASC",
                    ) {
                        if let Ok(s_rows) = s_stmt.query_map(params![we_id], |r| {
                            let w = clean_zero(r.get::<_, f64>(0)?);
                            let reps = r.get::<_, i64>(1)?.max(0);
                            let rpe: String = r.get(2)?;
                            let st: String = r.get(3)?;
                            let done = r.get::<_, i64>(4)? != 0;
                            Ok(WorkoutSet {
                                weight: fmt_num(w),
                                reps: reps.to_string(),
                                rpe,
                                set_type: SetType::from_db(&st),
                                done,
                            })
                        }) {
                            for s in s_rows.flatten() {
                                sets.push(s);
                            }
                        }
                    }

                    exercises.push(ActiveExercise {
                        name,
                        muscle_group,
                        description,
                        video_url,
                        sets,
                        show_info: false,
                    });
                }
            }

            history.push(CompletedWorkout {
                id: wid,
                date,
                iso_date,
                title,
                total_volume: clean_zero(total_volume),
                done_sets,
                exercises,
            });
        }
    }

    AppData {
        profile,
        catalog,
        history,
    }
}

pub fn save_profile(p: &UserProfile) {
    if let Ok(conn) = open_conn() {
        let _ = conn.execute(
            "UPDATE users SET
                google_sub = ?1,
                google_email = ?2,
                name = ?3,
                height_cm = ?4,
                weight_kg = ?5,
                chest_cm = ?6,
                waist_cm = ?7,
                biceps_cm = ?8,
                thigh_cm = ?9,
                default_rest_sec = ?10,
                google_client_id = ?11,
                google_client_secret = ?12,
                google_refresh_token = ?13
             WHERE id = 1",
            params![
                p.google_sub,
                p.google_email,
                p.name,
                p.height_cm,
                p.weight_kg,
                p.chest_cm,
                p.waist_cm,
                p.biceps_cm,
                p.thigh_cm,
                p.default_rest_sec as i64,
                p.google_client_id,
                p.google_client_secret,
                p.google_refresh_token
            ],
        );
    }
}

pub fn toggle_favorite(exercise_name: &str) {
    if let Ok(conn) = open_conn() {
        let _ = conn.execute(
            "UPDATE exercises SET is_favorite = CASE WHEN is_favorite = 0 THEN 1 ELSE 0 END WHERE name = ?1",
            params![exercise_name],
        );
    }
}

pub fn add_custom_exercise(info: &ExerciseInfo) {
    if let Ok(conn) = open_conn() {
        if let Ok(gid) = ensure_muscle_group(&conn, &info.muscle_group) {
            let _ = conn.execute(
                "INSERT OR REPLACE INTO exercises (name, muscle_group_id, equipment, description, video_url, is_custom, is_favorite)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, 0)",
                params![info.name, gid, info.equipment, info.description, info.video_url],
            );
        }
    }
}

pub fn save_completed_workout(
    title: &str,
    date_display: &str,
    iso_date: &str,
    total_volume: f64,
    done_sets: usize,
    exercises: &[ActiveExercise],
) -> rusqlite::Result<()> {
    let mut conn = open_conn()?;
    let tx = conn.transaction()?;

    tx.execute(
        "INSERT INTO workouts (user_id, title, date_display, iso_date, total_volume, done_sets)
         VALUES (1, ?1, ?2, ?3, ?4, ?5)",
        params![
            title,
            date_display,
            iso_date,
            clean_zero(total_volume),
            done_sets as i64
        ],
    )?;
    let workout_id = tx.last_insert_rowid();

    for (pos, ex) in exercises.iter().enumerate() {
        let existing_id: Option<i64> = tx
            .query_row(
                "SELECT id FROM exercises WHERE name = ?1",
                params![ex.name],
                |r| r.get(0),
            )
            .optional()?;

        let ex_id = match existing_id {
            Some(id) => id,
            None => {
                let gid = ensure_muscle_group(&tx, &ex.muscle_group)?;
                tx.execute(
                    "INSERT INTO exercises (name, muscle_group_id, equipment, description, video_url, is_custom, is_favorite)
                     VALUES (?1, ?2, 'Зал', ?3, ?4, 1, 0)",
                    params![ex.name, gid, ex.description, ex.video_url],
                )?;
                tx.last_insert_rowid()
            }
        };

        tx.execute(
            "INSERT INTO workout_exercises (workout_id, exercise_id, position) VALUES (?1, ?2, ?3)",
            params![workout_id, ex_id, pos as i64],
        )?;
        let we_id = tx.last_insert_rowid();

        for (s_idx, s) in ex.sets.iter().enumerate() {
            let w = clean_zero(parse_num(&s.weight).max(0.0));
            let r = parse_num(&s.reps).round().max(0.0) as i64;
            tx.execute(
                "INSERT INTO workout_sets (workout_exercise_id, set_order, weight, reps, rpe, set_type, done)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    we_id,
                    s_idx as i64,
                    w,
                    r,
                    s.rpe,
                    s.set_type.as_db(),
                    if s.done { 1i64 } else { 0i64 }
                ],
            )?;
        }
    }

    tx.commit()?;
    Ok(())
}