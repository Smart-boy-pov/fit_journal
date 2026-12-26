use crate::data::{default_catalog, ExerciseInfo, DEFAULT_REPS};
use chrono::Local;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const DB_FILE: &str = "fit_journal.db";
pub const DEFAULT_REST_SEC: u32 = 60;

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

#[derive(Clone, PartialEq, Serialize, Deserialize)]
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
    pub expanded: bool,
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
    pub notify_timer: bool,
    pub google_refresh_token: String,
    pub last_sync_at: String,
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
            default_rest_sec: DEFAULT_REST_SEC,
            notify_timer: true,
            google_refresh_token: String::new(),
            last_sync_at: String::new(),
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct AccountSummary {
    pub id: i64,
    pub name: String,
    pub google_email: String,
    pub workouts_count: usize,
    pub last_sync_at: String,
}

#[derive(Clone, PartialEq)]
pub struct GoogleAccountRecord {
    pub google_sub: String,
    pub user_id: i64,
    pub email: String,
    pub display_name: String,
    pub last_sync_at: String,
}

#[derive(Clone, Default)]
pub struct AppData {
    pub profile: UserProfile,
    pub accounts: Vec<AccountSummary>,
    pub google_accounts: Vec<GoogleAccountRecord>,
    pub google_client_id: String,
    pub google_client_secret: String,
    pub catalog: Vec<CatalogItem>,
    pub history: Vec<CompletedWorkout>,
    pub last_weights: HashMap<String, (f64, i64)>,
}

// =====================================================
// СТРУКТУРЫ ДЛЯ ОБЛАЧНОЙ СИНХРОНИЗАЦИИ (JSON В GOOGLE DRIVE)
// =====================================================
#[derive(Clone, Serialize, Deserialize)]
pub struct SyncExercise {
    pub name: String,
    pub muscle_group: String,
    pub description: String,
    pub video_url: String,
    pub sets: Vec<WorkoutSet>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SyncWorkout {
    pub title: String,
    pub date_display: String,
    pub iso_date: String,
    pub total_volume: f64,
    pub done_sets: usize,
    pub exercises: Vec<SyncExercise>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct UserSyncPayload {
    pub version: u32,
    pub exported_at: String,
    pub name: String,
    pub height_cm: String,
    pub weight_kg: String,
    pub chest_cm: String,
    pub waist_cm: String,
    pub biceps_cm: String,
    pub thigh_cm: String,
    pub default_rest_sec: u32,
    #[serde(default = "default_true")]
    pub notify_timer: bool,
    #[serde(default)]
    pub favorites: Vec<String>,
    #[serde(default)]
    pub custom_exercises: Vec<ExerciseInfo>,
    #[serde(default)]
    pub last_weights: HashMap<String, (f64, i64)>,
    #[serde(default)]
    pub workouts: Vec<SyncWorkout>,
}

fn default_true() -> bool {
    true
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

fn open_conn() -> rusqlite::Result<Connection> {
    let conn = Connection::open(db_path())?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    Ok(conn)
}

fn get_setting(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row(
        "SELECT value FROM app_settings WHERE key = ?1",
        params![key],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

fn set_setting(conn: &Connection, key: &str, value: &str) {
    let _ = conn.execute(
        "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    );
}

fn has_column(conn: &Connection, table: &str, col_name: &str) -> bool {
    let sql = format!("PRAGMA table_info({table})");
    if let Ok(mut stmt) = conn.prepare(&sql) {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(1)) {
            for name in rows.flatten() {
                if name == col_name {
                    return true;
                }
            }
        }
    }
    false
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

pub fn init_db() -> rusqlite::Result<()> {
    let conn = Connection::open(db_path())?;

    // 1. Проверяем, нет ли старого ограничения CHECK (id = 1) на таблице users
    let users_sql: Option<String> = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'users'",
            [],
            |r| r.get(0),
        )
        .optional()?;

    if let Some(sql) = users_sql {
        if sql.to_uppercase().contains("CHECK") {
            conn.execute_batch(
                r#"
                PRAGMA foreign_keys = OFF;
                CREATE TABLE users_new (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    google_sub TEXT NOT NULL DEFAULT '',
                    google_email TEXT NOT NULL DEFAULT '',
                    name TEXT NOT NULL DEFAULT 'Атлет',
                    height_cm TEXT NOT NULL DEFAULT '178',
                    weight_kg TEXT NOT NULL DEFAULT '78',
                    chest_cm TEXT NOT NULL DEFAULT '',
                    waist_cm TEXT NOT NULL DEFAULT '',
                    biceps_cm TEXT NOT NULL DEFAULT '',
                    thigh_cm TEXT NOT NULL DEFAULT '',
                    default_rest_sec INTEGER NOT NULL DEFAULT 60,
                    notify_timer INTEGER NOT NULL DEFAULT 1,
                    google_client_id TEXT NOT NULL DEFAULT '',
                    google_client_secret TEXT NOT NULL DEFAULT '',
                    google_refresh_token TEXT NOT NULL DEFAULT '',
                    last_sync_at TEXT NOT NULL DEFAULT ''
                );
                INSERT INTO users_new (
                    id, google_sub, google_email, name, height_cm, weight_kg,
                    chest_cm, waist_cm, biceps_cm, thigh_cm, default_rest_sec,
                    google_client_id, google_client_secret, google_refresh_token
                )
                SELECT
                    id, google_sub, google_email, name, height_cm, weight_kg,
                    chest_cm, waist_cm, biceps_cm, thigh_cm, default_rest_sec,
                    google_client_id, google_client_secret, google_refresh_token
                FROM users;
                DROP TABLE users;
                ALTER TABLE users_new RENAME TO users;
                PRAGMA foreign_keys = ON;
                "#,
            )?;
        }
    }

    conn.execute_batch(
        r#"
        PRAGMA foreign_keys = ON;

        CREATE TABLE IF NOT EXISTS app_settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL DEFAULT ''
        );

        CREATE TABLE IF NOT EXISTS users (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            google_sub TEXT NOT NULL DEFAULT '',
            google_email TEXT NOT NULL DEFAULT '',
            name TEXT NOT NULL DEFAULT 'Атлет',
            height_cm TEXT NOT NULL DEFAULT '178',
            weight_kg TEXT NOT NULL DEFAULT '78',
            chest_cm TEXT NOT NULL DEFAULT '',
            waist_cm TEXT NOT NULL DEFAULT '',
            biceps_cm TEXT NOT NULL DEFAULT '',
            thigh_cm TEXT NOT NULL DEFAULT '',
            default_rest_sec INTEGER NOT NULL DEFAULT 60,
            notify_timer INTEGER NOT NULL DEFAULT 1,
            google_client_id TEXT NOT NULL DEFAULT '',
            google_client_secret TEXT NOT NULL DEFAULT '',
            google_refresh_token TEXT NOT NULL DEFAULT '',
            last_sync_at TEXT NOT NULL DEFAULT ''
        );

        CREATE TABLE IF NOT EXISTS google_accounts (
            google_sub TEXT PRIMARY KEY,
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            email TEXT NOT NULL,
            display_name TEXT NOT NULL DEFAULT '',
            refresh_token TEXT NOT NULL DEFAULT '',
            last_sync_at TEXT NOT NULL DEFAULT ''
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

        CREATE TABLE IF NOT EXISTS user_favorites (
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            exercise_id INTEGER NOT NULL REFERENCES exercises(id) ON DELETE CASCADE,
            PRIMARY KEY (user_id, exercise_id)
        );

        CREATE TABLE IF NOT EXISTS user_exercise_weights (
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            exercise_id INTEGER NOT NULL REFERENCES exercises(id) ON DELETE CASCADE,
            last_weight REAL NOT NULL DEFAULT 0.0,
            last_reps INTEGER NOT NULL DEFAULT 12,
            updated_at TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (user_id, exercise_id)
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
        "#,
    )?;

    if !has_column(&conn, "users", "notify_timer") {
        let _ = conn.execute(
            "ALTER TABLE users ADD COLUMN notify_timer INTEGER NOT NULL DEFAULT 1",
            [],
        );
    }
    if !has_column(&conn, "users", "last_sync_at") {
        let _ = conn.execute(
            "ALTER TABLE users ADD COLUMN last_sync_at TEXT NOT NULL DEFAULT ''",
            [],
        );
    }

    // Убедимся, что есть хотя бы один пользователь
    let user_cnt: i64 = conn.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))?;
    if user_cnt == 0 {
        conn.execute(
            "INSERT INTO users (name, default_rest_sec, notify_timer) VALUES ('Атлет', 60, 1)",
            [],
        )?;
    }

    // Одноразовая миграция: отдых по умолчанию 90 -> 60 сек
    if get_setting(&conn, "migrated_rest_60").is_none() {
        let _ = conn.execute(
            "UPDATE users SET default_rest_sec = 60 WHERE default_rest_sec = 90",
            [],
        );
        set_setting(&conn, "migrated_rest_60", "1");
    }

    // Одноразовая миграция: переносим старые OAuth-ключи и избранное в новые таблицы
    if get_setting(&conn, "migrated_multi_account").is_none() {
        if let Ok((cid, csec, gsub, gemail, gname, gref)) = conn.query_row(
            "SELECT google_client_id, google_client_secret, google_sub, google_email, name, google_refresh_token FROM users ORDER BY id ASC LIMIT 1",
            [],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            },
        ) {
            if !cid.trim().is_empty() {
                set_setting(&conn, "google_client_id", &cid);
            }
            if !csec.trim().is_empty() {
                set_setting(&conn, "google_client_secret", &csec);
            }
            if !gsub.trim().is_empty() {
                let first_uid: i64 = conn
                    .query_row("SELECT id FROM users ORDER BY id ASC LIMIT 1", [], |r| r.get(0))
                    .unwrap_or(1);
                let _ = conn.execute(
                    "INSERT OR IGNORE INTO google_accounts (google_sub, user_id, email, display_name, refresh_token, last_sync_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, '')",
                    params![gsub, first_uid, gemail, gname, gref],
                );
            }
        }

        let first_uid: i64 = conn
            .query_row("SELECT id FROM users ORDER BY id ASC LIMIT 1", [], |r| r.get(0))
            .unwrap_or(1);
        let _ = conn.execute(
            "INSERT OR IGNORE INTO user_favorites (user_id, exercise_id)
             SELECT ?1, id FROM exercises WHERE is_favorite = 1",
            params![first_uid],
        );
        set_setting(&conn, "migrated_multi_account", "1");
    }

    // Проверяем активный user_id
    let first_uid: i64 = conn
        .query_row("SELECT id FROM users ORDER BY id ASC LIMIT 1", [], |r| r.get(0))
        .unwrap_or(1);
    let active_valid = get_setting(&conn, "active_user_id")
        .and_then(|s| s.parse::<i64>().ok())
        .and_then(|uid| {
            conn.query_row("SELECT id FROM users WHERE id = ?1", params![uid], |r| {
                r.get::<_, i64>(0)
            })
            .optional()
            .ok()
            .flatten()
        });
    if active_valid.is_none() {
        set_setting(&conn, "active_user_id", &first_uid.to_string());
    }

    // Заполняем/дополняем справочник всех упражнений (INSERT OR IGNORE сохраняет существующие ID)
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

pub fn active_user_id_from_conn(conn: &Connection) -> i64 {
    if let Some(uid) = get_setting(conn, "active_user_id").and_then(|s| s.parse::<i64>().ok()) {
        if conn
            .query_row("SELECT id FROM users WHERE id = ?1", params![uid], |r| {
                r.get::<_, i64>(0)
            })
            .optional()
            .ok()
            .flatten()
            .is_some()
        {
            return uid;
        }
    }
    conn.query_row("SELECT id FROM users ORDER BY id ASC LIMIT 1", [], |r| r.get(0))
        .unwrap_or(1)
}

pub fn load_all_data() -> AppData {
    let _ = init_db();
    let Ok(conn) = open_conn() else {
        return AppData::default();
    };

    let active_uid = active_user_id_from_conn(&conn);
    let google_client_id = get_setting(&conn, "google_client_id").unwrap_or_default();
    let google_client_secret = get_setting(&conn, "google_client_secret").unwrap_or_default();

    let profile = conn
        .query_row(
            "SELECT id, google_sub, google_email, name, height_cm, weight_kg, chest_cm, waist_cm,
                    biceps_cm, thigh_cm, default_rest_sec, notify_timer, google_refresh_token, last_sync_at
             FROM users WHERE id = ?1",
            params![active_uid],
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
                    notify_timer: r.get::<_, i64>(11)? != 0,
                    google_refresh_token: r.get(12)?,
                    last_sync_at: r.get(13)?,
                })
            },
        )
        .unwrap_or_default();

    // Все аккаунты на устройстве
    let mut accounts = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT u.id, u.name, u.google_email, u.last_sync_at,
                (SELECT COUNT(*) FROM workouts w WHERE w.user_id = u.id)
         FROM users u ORDER BY u.id ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok(AccountSummary {
                id: r.get(0)?,
                name: r.get(1)?,
                google_email: r.get(2)?,
                last_sync_at: r.get(3)?,
                workouts_count: r.get::<_, i64>(4)?.max(0) as usize,
            })
        }) {
            for a in rows.flatten() {
                accounts.push(a);
            }
        }
    }

    // База Google-аккаунтов
    let mut google_accounts = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT google_sub, user_id, email, display_name, last_sync_at
         FROM google_accounts ORDER BY email ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok(GoogleAccountRecord {
                google_sub: r.get(0)?,
                user_id: r.get(1)?,
                email: r.get(2)?,
                display_name: r.get(3)?,
                last_sync_at: r.get(4)?,
            })
        }) {
            for ga in rows.flatten() {
                google_accounts.push(ga);
            }
        }
    }

    // Каталог с учётом избранного текущего пользователя
    let mut catalog = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT e.name, m.name, e.equipment, e.description, e.video_url, e.is_custom,
                CASE WHEN uf.exercise_id IS NOT NULL THEN 1 ELSE 0 END
         FROM exercises e
         JOIN muscle_groups m ON m.id = e.muscle_group_id
         LEFT JOIN user_favorites uf ON uf.exercise_id = e.id AND uf.user_id = ?1
         ORDER BY e.id ASC",
    ) {
        if let Ok(rows) = stmt.query_map(params![active_uid], |r| {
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

    // История тренировок активного пользователя
    let mut history = Vec::new();
    if let Ok(mut w_stmt) = conn.prepare(
        "SELECT id, title, date_display, iso_date, total_volume, done_sets
         FROM workouts WHERE user_id = ?1 ORDER BY id DESC",
    ) {
        let workouts_raw: Vec<(i64, String, String, String, f64, usize)> = w_stmt
            .query_map(params![active_uid], |r| {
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
                        expanded: false,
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

    // Сохранённые веса по упражнениям для активного пользователя
    let mut last_weights: HashMap<String, (f64, i64)> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT e.name, uw.last_weight, uw.last_reps
         FROM user_exercise_weights uw
         JOIN exercises e ON e.id = uw.exercise_id
         WHERE uw.user_id = ?1",
    ) {
        if let Ok(rows) = stmt.query_map(params![active_uid], |r| {
            Ok((
                r.get::<_, String>(0)?,
                clean_zero(r.get::<_, f64>(1)?),
                r.get::<_, i64>(2)?.max(1),
            ))
        }) {
            for (name, w, reps) in rows.flatten() {
                last_weights.insert(name, (w, reps));
            }
        }
    }

    // Дополняем из истории (если были старые тренировки до обновления)
    for w in &history {
        for ex in &w.exercises {
            if !last_weights.contains_key(&ex.name) {
                if let Some(s) = ex
                    .sets
                    .iter()
                    .rev()
                    .find(|s| s.done && s.set_type == SetType::Working)
                    .or_else(|| ex.sets.iter().rev().find(|s| s.done))
                {
                    let wt = clean_zero(parse_num(&s.weight));
                    let rp = parse_num(&s.reps).round().max(1.0) as i64;
                    last_weights.insert(ex.name.clone(), (wt, rp));
                }
            }
        }
    }

    AppData {
        profile,
        accounts,
        google_accounts,
        google_client_id,
        google_client_secret,
        catalog,
        history,
        last_weights,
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
                notify_timer = ?11,
                google_refresh_token = ?12,
                last_sync_at = ?13
             WHERE id = ?14",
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
                if p.notify_timer { 1i64 } else { 0i64 },
                p.google_refresh_token,
                p.last_sync_at,
                p.id,
            ],
        );
    }
}

pub fn save_google_oauth_config(client_id: &str, client_secret: &str) {
    if let Ok(conn) = open_conn() {
        set_setting(&conn, "google_client_id", client_id.trim());
        set_setting(&conn, "google_client_secret", client_secret.trim());
    }
}

pub fn create_local_account(name: &str) -> Result<i64, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Введите имя нового аккаунта.".into());
    }
    let conn = open_conn().map_err(|e| format!("Ошибка БД: {e}"))?;
    conn.execute(
        "INSERT INTO users (name, default_rest_sec, notify_timer) VALUES (?1, ?2, 1)",
        params![trimmed, DEFAULT_REST_SEC as i64],
    )
    .map_err(|e| format!("Не удалось создать аккаунт: {e}"))?;
    let uid = conn.last_insert_rowid();
    set_setting(&conn, "active_user_id", &uid.to_string());
    Ok(uid)
}

pub fn switch_active_account(user_id: i64) {
    if let Ok(conn) = open_conn() {
        set_setting(&conn, "active_user_id", &user_id.to_string());
    }
}

pub fn delete_account(user_id: i64) -> Result<(), String> {
    let conn = open_conn().map_err(|e| format!("Ошибка БД: {e}"))?;
    let total: i64 = conn
        .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
        .unwrap_or(1);
    if total <= 1 {
        return Err("Нельзя удалить единственный аккаунт на устройстве.".into());
    }
    conn.execute("DELETE FROM users WHERE id = ?1", params![user_id])
        .map_err(|e| format!("Не удалось удалить аккаунт: {e}"))?;

    let fallback_uid: i64 = conn
        .query_row("SELECT id FROM users ORDER BY id ASC LIMIT 1", [], |r| r.get(0))
        .unwrap_or(1);
    set_setting(&conn, "active_user_id", &fallback_uid.to_string());
    Ok(())
}

pub fn upsert_google_account(
    sub: &str,
    email: &str,
    display_name: &str,
    refresh_token: &str,
    attach_to_current: bool,
) -> Result<i64, String> {
    let conn = open_conn().map_err(|e| format!("Ошибка БД: {e}"))?;

    // 1. Проверяем, есть ли уже такой Google-аккаунт в локальной базе
    let existing_uid: Option<i64> = conn
        .query_row(
            "SELECT user_id FROM google_accounts WHERE google_sub = ?1",
            params![sub],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| format!("Ошибка чтения google_accounts: {e}"))?;

    let uid = if let Some(uid) = existing_uid {
        if !refresh_token.is_empty() {
            let _ = conn.execute(
                "UPDATE google_accounts SET email = ?1, display_name = ?2, refresh_token = ?3 WHERE google_sub = ?4",
                params![email, display_name, refresh_token, sub],
            );
            let _ = conn.execute(
                "UPDATE users SET google_email = ?1, google_refresh_token = ?2 WHERE id = ?3",
                params![email, refresh_token, uid],
            );
        } else {
            let _ = conn.execute(
                "UPDATE google_accounts SET email = ?1, display_name = ?2 WHERE google_sub = ?3",
                params![email, display_name, sub],
            );
            let _ = conn.execute(
                "UPDATE users SET google_email = ?1 WHERE id = ?2",
                params![email, uid],
            );
        }
        uid
    } else {
        let current_uid = active_user_id_from_conn(&conn);
        let current_sub: String = conn
            .query_row(
                "SELECT google_sub FROM users WHERE id = ?1",
                params![current_uid],
                |r| r.get(0),
            )
            .unwrap_or_default();

        let target_uid = if attach_to_current && current_sub.trim().is_empty() {
            let final_name = if display_name.trim().is_empty() {
                "Атлет"
            } else {
                display_name.trim()
            };
            let _ = conn.execute(
                "UPDATE users SET google_sub = ?1, google_email = ?2, name = CASE WHEN name = 'Атлет' THEN ?3 ELSE name END, google_refresh_token = ?4 WHERE id = ?5",
                params![sub, email, final_name, refresh_token, current_uid],
            );
            current_uid
        } else {
            let final_name = if display_name.trim().is_empty() {
                email
            } else {
                display_name.trim()
            };
            conn.execute(
                "INSERT INTO users (google_sub, google_email, name, default_rest_sec, notify_timer, google_refresh_token)
                 VALUES (?1, ?2, ?3, ?4, 1, ?5)",
                params![sub, email, final_name, DEFAULT_REST_SEC as i64, refresh_token],
            )
            .map_err(|e| format!("Не удалось создать профиль Google: {e}"))?;
            conn.last_insert_rowid()
        };

        let _ = conn.execute(
            "INSERT OR REPLACE INTO google_accounts (google_sub, user_id, email, display_name, refresh_token, last_sync_at)
             VALUES (?1, ?2, ?3, ?4, ?5, '')",
            params![sub, target_uid, email, display_name, refresh_token],
        );

        target_uid
    };

    set_setting(&conn, "active_user_id", &uid.to_string());
    Ok(uid)
}

pub fn mark_google_synced(user_id: i64) {
    let ts = Local::now().format("%d.%m.%Y %H:%M").to_string();
    if let Ok(conn) = open_conn() {
        let _ = conn.execute(
            "UPDATE users SET last_sync_at = ?1 WHERE id = ?2",
            params![ts, user_id],
        );
        let _ = conn.execute(
            "UPDATE google_accounts SET last_sync_at = ?1 WHERE user_id = ?2",
            params![ts, user_id],
        );
    }
}

pub fn toggle_favorite(exercise_name: &str) {
    if let Ok(conn) = open_conn() {
        let uid = active_user_id_from_conn(&conn);
        if let Ok(Some(ex_id)) = conn
            .query_row(
                "SELECT id FROM exercises WHERE name = ?1",
                params![exercise_name],
                |r| r.get::<_, i64>(0),
            )
            .optional()
        {
            let exists: bool = conn
                .query_row(
                    "SELECT 1 FROM user_favorites WHERE user_id = ?1 AND exercise_id = ?2",
                    params![uid, ex_id],
                    |_| Ok(true),
                )
                .optional()
                .ok()
                .flatten()
                .unwrap_or(false);
            if exists {
                let _ = conn.execute(
                    "DELETE FROM user_favorites WHERE user_id = ?1 AND exercise_id = ?2",
                    params![uid, ex_id],
                );
            } else {
                let _ = conn.execute(
                    "INSERT OR IGNORE INTO user_favorites (user_id, exercise_id) VALUES (?1, ?2)",
                    params![uid, ex_id],
                );
            }
        }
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
    let active_uid = active_user_id_from_conn(&conn);
    let tx = conn.transaction()?;

    tx.execute(
        "INSERT INTO workouts (user_id, title, date_display, iso_date, total_volume, done_sets)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            active_uid,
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

        let mut remembered_weight: Option<(f64, i64)> = None;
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
            // Запоминаем рабочий вес выполненного подхода как новый вес по умолчанию
            if s.done && (s.set_type == SetType::Working || remembered_weight.is_none()) {
                remembered_weight = Some((w, r.max(1)));
            }
        }

        if let Some((last_w, last_r)) = remembered_weight {
            tx.execute(
                "INSERT INTO user_exercise_weights (user_id, exercise_id, last_weight, last_reps, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(user_id, exercise_id) DO UPDATE SET
                    last_weight = excluded.last_weight,
                    last_reps = excluded.last_reps,
                    updated_at = excluded.updated_at",
                params![active_uid, ex_id, last_w, last_r, date_display],
            )?;
        }
    }

    tx.commit()?;
    Ok(())
}

pub fn export_user_sync_payload(user_id: i64) -> Result<UserSyncPayload, String> {
    let conn = open_conn().map_err(|e| format!("Ошибка БД: {e}"))?;

    let (name, height_cm, weight_kg, chest_cm, waist_cm, biceps_cm, thigh_cm, default_rest_sec, notify_timer) = conn
        .query_row(
            "SELECT name, height_cm, weight_kg, chest_cm, waist_cm, biceps_cm, thigh_cm, default_rest_sec, notify_timer
             FROM users WHERE id = ?1",
            params![user_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, i64>(7)?.clamp(15, 600) as u32,
                    r.get::<_, i64>(8)? != 0,
                ))
            },
        )
        .map_err(|e| format!("Не найден профиль пользователя: {e}"))?;

    let mut favorites = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT e.name FROM user_favorites uf JOIN exercises e ON e.id = uf.exercise_id WHERE uf.user_id = ?1",
    ) {
        if let Ok(rows) = stmt.query_map(params![user_id], |r| r.get::<_, String>(0)) {
            favorites.extend(rows.flatten());
        }
    }

    let mut custom_exercises = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT e.name, m.name, e.equipment, e.description, e.video_url
         FROM exercises e JOIN muscle_groups m ON m.id = e.muscle_group_id WHERE e.is_custom = 1",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok(ExerciseInfo {
                name: r.get(0)?,
                muscle_group: r.get(1)?,
                equipment: r.get(2)?,
                description: r.get(3)?,
                video_url: r.get(4)?,
            })
        }) {
            custom_exercises.extend(rows.flatten());
        }
    }

    let mut last_weights = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT e.name, uw.last_weight, uw.last_reps
         FROM user_exercise_weights uw JOIN exercises e ON e.id = uw.exercise_id WHERE uw.user_id = ?1",
    ) {
        if let Ok(rows) = stmt.query_map(params![user_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                clean_zero(r.get::<_, f64>(1)?),
                r.get::<_, i64>(2)?.max(1),
            ))
        }) {
            for (k, w, r) in rows.flatten() {
                last_weights.insert(k, (w, r));
            }
        }
    }

    let mut workouts = Vec::new();
    if let Ok(mut w_stmt) = conn.prepare(
        "SELECT id, title, date_display, iso_date, total_volume, done_sets
         FROM workouts WHERE user_id = ?1 ORDER BY id ASC",
    ) {
        let raw: Vec<(i64, String, String, String, f64, usize)> = w_stmt
            .query_map(params![user_id], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    clean_zero(r.get(4)?),
                    r.get::<_, i64>(5)?.max(0) as usize,
                ))
            })
            .map(|it| it.flatten().collect())
            .unwrap_or_default();

        for (wid, title, date_display, iso_date, total_volume, done_sets) in raw {
            let mut exercises = Vec::new();
            if let Ok(mut ex_stmt) = conn.prepare(
                "SELECT we.id, e.name, m.name, e.description, e.video_url
                 FROM workout_exercises we
                 JOIN exercises e ON e.id = we.exercise_id
                 JOIN muscle_groups m ON m.id = e.muscle_group_id
                 WHERE we.workout_id = ?1 ORDER BY we.position ASC",
            ) {
                let ex_rows: Vec<(i64, String, String, String, String)> = ex_stmt
                    .query_map(params![wid], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                    })
                    .map(|it| it.flatten().collect())
                    .unwrap_or_default();

                for (we_id, ex_name, mg, desc, url) in ex_rows {
                    let mut sets = Vec::new();
                    if let Ok(mut s_stmt) = conn.prepare(
                        "SELECT weight, reps, rpe, set_type, done
                         FROM workout_sets WHERE workout_exercise_id = ?1 ORDER BY set_order ASC",
                    ) {
                        if let Ok(rows) = s_stmt.query_map(params![we_id], |r| {
                            Ok(WorkoutSet {
                                weight: fmt_num(clean_zero(r.get::<_, f64>(0)?)),
                                reps: r.get::<_, i64>(1)?.max(0).to_string(),
                                rpe: r.get(2)?,
                                set_type: SetType::from_db(&r.get::<_, String>(3)?),
                                done: r.get::<_, i64>(4)? != 0,
                            })
                        }) {
                            sets.extend(rows.flatten());
                        }
                    }
                    exercises.push(SyncExercise {
                        name: ex_name,
                        muscle_group: mg,
                        description: desc,
                        video_url: url,
                        sets,
                    });
                }
            }
            workouts.push(SyncWorkout {
                title,
                date_display,
                iso_date,
                total_volume,
                done_sets,
                exercises,
            });
        }
    }

    Ok(UserSyncPayload {
        version: 2,
        exported_at: Local::now().format("%d.%m.%Y %H:%M").to_string(),
        name,
        height_cm,
        weight_kg,
        chest_cm,
        waist_cm,
        biceps_cm,
        thigh_cm,
        default_rest_sec,
        notify_timer,
        favorites,
        custom_exercises,
        last_weights,
        workouts,
    })
}

pub fn import_user_sync_payload(user_id: i64, payload: UserSyncPayload) -> Result<usize, String> {
    let mut conn = open_conn().map_err(|e| format!("Ошибка БД: {e}"))?;
    let tx = conn.transaction().map_err(|e| format!("Ошибка транзакции: {e}"))?;

    tx.execute(
        "UPDATE users SET
            name = ?1,
            height_cm = ?2,
            weight_kg = ?3,
            chest_cm = ?4,
            waist_cm = ?5,
            biceps_cm = ?6,
            thigh_cm = ?7,
            default_rest_sec = ?8,
            notify_timer = ?9
         WHERE id = ?10",
        params![
            payload.name,
            payload.height_cm,
            payload.weight_kg,
            payload.chest_cm,
            payload.waist_cm,
            payload.biceps_cm,
            payload.thigh_cm,
            payload.default_rest_sec.clamp(15, 600) as i64,
            if payload.notify_timer { 1i64 } else { 0i64 },
            user_id,
        ],
    )
    .map_err(|e| format!("Ошибка обновления профиля: {e}"))?;

    // Пользовательские упражнения
    for info in &payload.custom_exercises {
        if let Ok(gid) = ensure_muscle_group(&tx, &info.muscle_group) {
            let _ = tx.execute(
                "INSERT OR IGNORE INTO exercises (name, muscle_group_id, equipment, description, video_url, is_custom, is_favorite)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, 0)",
                params![info.name, gid, info.equipment, info.description, info.video_url],
            );
        }
    }

    // Избранное
    for fav_name in &payload.favorites {
        if let Ok(Some(ex_id)) = tx
            .query_row(
                "SELECT id FROM exercises WHERE name = ?1",
                params![fav_name],
                |r| r.get::<_, i64>(0),
            )
            .optional()
        {
            let _ = tx.execute(
                "INSERT OR IGNORE INTO user_favorites (user_id, exercise_id) VALUES (?1, ?2)",
                params![user_id, ex_id],
            );
        }
    }

    // Последние рабочие веса
    for (ex_name, (w, r)) in &payload.last_weights {
        if let Ok(Some(ex_id)) = tx
            .query_row(
                "SELECT id FROM exercises WHERE name = ?1",
                params![ex_name],
                |r| r.get::<_, i64>(0),
            )
            .optional()
        {
            let _ = tx.execute(
                "INSERT INTO user_exercise_weights (user_id, exercise_id, last_weight, last_reps, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(user_id, exercise_id) DO UPDATE SET
                    last_weight = excluded.last_weight,
                    last_reps = excluded.last_reps,
                    updated_at = excluded.updated_at",
                params![user_id, ex_id, clean_zero(*w), (*r).max(1), payload.exported_at],
            );
        }
    }

    // Тренировки (с защитой от дублей по дате, названию и числу подходов)
    let mut imported_workouts = 0usize;
    for w in &payload.workouts {
        let already: bool = tx
            .query_row(
                "SELECT 1 FROM workouts WHERE user_id = ?1 AND date_display = ?2 AND title = ?3 AND done_sets = ?4 LIMIT 1",
                params![user_id, w.date_display, w.title, w.done_sets as i64],
                |_| Ok(true),
            )
            .optional()
            .ok()
            .flatten()
            .unwrap_or(false);

        if already {
            continue;
        }

        tx.execute(
            "INSERT INTO workouts (user_id, title, date_display, iso_date, total_volume, done_sets)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                user_id,
                w.title,
                w.date_display,
                w.iso_date,
                clean_zero(w.total_volume),
                w.done_sets as i64
            ],
        )
        .map_err(|e| format!("Ошибка импорта тренировки: {e}"))?;
        let wid = tx.last_insert_rowid();

        for (pos, ex) in w.exercises.iter().enumerate() {
            let ex_id = match tx
                .query_row(
                    "SELECT id FROM exercises WHERE name = ?1",
                    params![ex.name],
                    |r| r.get::<_, i64>(0),
                )
                .optional()
                .map_err(|e| format!("Ошибка поиска упражнения: {e}"))?
            {
                Some(id) => id,
                None => {
                    let gid = ensure_muscle_group(&tx, &ex.muscle_group)
                        .map_err(|e| format!("Ошибка группы мышц: {e}"))?;
                    tx.execute(
                        "INSERT INTO exercises (name, muscle_group_id, equipment, description, video_url, is_custom, is_favorite)
                         VALUES (?1, ?2, 'Зал', ?3, ?4, 1, 0)",
                        params![ex.name, gid, ex.description, ex.video_url],
                    )
                    .map_err(|e| format!("Ошибка создания упражнения: {e}"))?;
                    tx.last_insert_rowid()
                }
            };

            tx.execute(
                "INSERT INTO workout_exercises (workout_id, exercise_id, position) VALUES (?1, ?2, ?3)",
                params![wid, ex_id, pos as i64],
            )
            .map_err(|e| format!("Ошибка связи упражнения: {e}"))?;
            let we_id = tx.last_insert_rowid();

            for (s_idx, s) in ex.sets.iter().enumerate() {
                let wt = clean_zero(parse_num(&s.weight).max(0.0));
                let rp = parse_num(&s.reps).round().max(0.0) as i64;
                let _ = tx.execute(
                    "INSERT INTO workout_sets (workout_exercise_id, set_order, weight, reps, rpe, set_type, done)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        we_id,
                        s_idx as i64,
                        wt,
                        if rp == 0 { DEFAULT_REPS.parse::<i64>().unwrap_or(12) } else { rp },
                        s.rpe,
                        s.set_type.as_db(),
                        if s.done { 1i64 } else { 0i64 }
                    ],
                );
            }
        }
        imported_workouts += 1;
    }

    tx.commit().map_err(|e| format!("Ошибка фиксации импорта: {e}"))?;
    Ok(imported_workouts)
}