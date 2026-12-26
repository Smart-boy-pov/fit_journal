mod data;
mod db;
mod google_sync;

use chrono::{Datelike, Local, NaiveDate};
use data::{workout_plans, ExerciseInfo, WorkoutPlan, DEFAULT_REPS, DEFAULT_SETS};
use db::{
    add_custom_exercise, clean_zero, create_local_account, delete_account, fmt_num, load_all_data,
    parse_num, save_completed_workout, save_google_oauth_config, save_profile,
    switch_active_account, toggle_favorite, upsert_google_account, ActiveExercise, AppData,
    CompletedWorkout, SetType, WorkoutSet,
};
use dioxus::prelude::*;
use google_sync::{
    download_user_from_google, open_url, start_google_auth, upload_user_to_google,
};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

const STYLES: &str = r#"
* { box-sizing: border-box; }
body {
    margin: 0;
    background: #0b0d12;
    color: #f3f4f6;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
}
input, select, textarea {
    background: #171c26;
    border: 1px solid #283042;
    border-radius: 10px;
    color: #ffffff;
    padding: 8px 10px;
    font-size: 14px;
    outline: none;
    width: 100%;
    font-family: inherit;
}
input:focus, select:focus, textarea:focus { border-color: #3b82f6; }
button {
    cursor: pointer;
    border: none;
    font-family: inherit;
    transition: opacity 0.15s, transform 0.1s;
}
button:hover { opacity: 0.92; }
button:active { transform: scale(0.97); }
button:disabled { opacity: 0.4; cursor: default; transform: none; }
::-webkit-scrollbar { width: 6px; height: 6px; }
::-webkit-scrollbar-thumb { background: #283042; border-radius: 4px; }
"#;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Workout,
    Plans,
    Catalog,
    History,
    Profile,
}

#[derive(Clone, Copy, PartialEq)]
enum PlanFilter {
    All,
    NoBarbell,
    WithBarbell,
}

fn adjust_weight(current: &str, delta: f64) -> String {
    let next = clean_zero((parse_num(current) + delta).max(0.0));
    fmt_num(next)
}

fn adjust_reps(current: &str, delta: i32) -> String {
    let cur = parse_num(current).round() as i32;
    (cur + delta).max(0).to_string()
}

fn calc_1rm(weight: f64, reps: f64) -> f64 {
    let w = clean_zero(weight);
    let r = clean_zero(reps);
    if w <= 0.0 || r <= 0.0 {
        return 0.0;
    }
    if r <= 1.0 {
        return w;
    }
    clean_zero(w * (1.0 + r / 30.0))
}

fn calc_bmi(weight_kg: f64, height_cm: f64) -> Option<(f64, &'static str, &'static str)> {
    if weight_kg <= 0.0 || height_cm < 50.0 {
        return None;
    }
    let h = height_cm / 100.0;
    let bmi = clean_zero(weight_kg / (h * h));
    let (label, color) = if bmi < 18.5 {
        ("Дефицит массы", "#60a5fa")
    } else if bmi < 25.0 {
        ("Норма", "#22c55e")
    } else if bmi < 30.0 {
        ("Избыточный вес", "#f59e0b")
    } else {
        ("Ожирение", "#ef4444")
    };
    Some((bmi, label, color))
}

fn calc_plates(target_kg: f64, bar_kg: f64) -> Vec<(f64, u32)> {
    let mut per_side = clean_zero((target_kg - bar_kg) / 2.0);
    if per_side <= 0.0 {
        return Vec::new();
    }
    let standard = [25.0, 20.0, 15.0, 10.0, 5.0, 2.5, 1.25];
    let mut result = Vec::new();
    for p in standard {
        let count = (per_side / p).floor() as u32;
        if count > 0 {
            result.push((p, count));
            per_side = clean_zero(per_side - p * (count as f64));
        }
    }
    result
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let (ny, nm) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap();
    let next = NaiveDate::from_ymd_opt(ny, nm, 1).unwrap();
    (next - first).num_days() as u32
}

fn month_name_ru(month: u32) -> &'static str {
    match month {
        1 => "Январь",
        2 => "Февраль",
        3 => "Март",
        4 => "Апрель",
        5 => "Май",
        6 => "Июнь",
        7 => "Июль",
        8 => "Август",
        9 => "Сентябрь",
        10 => "Октябрь",
        11 => "Ноябрь",
        _ => "Декабрь",
    }
}

fn format_timer(sec: u32) -> String {
    format!("{:02}:{:02}", sec / 60, sec % 60)
}

fn build_default_sets(
    ex_name: &str,
    last_weights: &HashMap<String, (f64, i64)>,
    fallback_weight: &str,
    sets_count: usize,
    reps: &str,
) -> Vec<WorkoutSet> {
    let weight = last_weights
        .get(ex_name)
        .map(|(w, _)| fmt_num(*w))
        .unwrap_or_else(|| fallback_weight.to_string());

    (0..sets_count.max(1))
        .map(|_| WorkoutSet {
            weight: weight.clone(),
            reps: reps.to_string(),
            rpe: "8".into(),
            set_type: SetType::Working,
            done: false,
        })
        .collect()
}

fn make_starter_exercises(data: &AppData) -> Vec<ActiveExercise> {
    if let Some(first) = data.catalog.first() {
        vec![ActiveExercise {
            name: first.info.name.clone(),
            muscle_group: first.info.muscle_group.clone(),
            description: first.info.description.clone(),
            video_url: first.info.video_url.clone(),
            show_info: false,
            expanded: false,
            sets: build_default_sets(
                &first.info.name,
                &data.last_weights,
                "40",
                DEFAULT_SETS,
                DEFAULT_REPS,
            ),
        }]
    } else {
        Vec::new()
    }
}

fn request_notification_permission() {
    let _ = dioxus::document::eval(
        r#"
        try {
            if (typeof Notification !== 'undefined' && Notification.permission === 'default') {
                Notification.requestPermission();
            }
        } catch (e) {}
        "#,
    );
}

fn trigger_timer_notification(title: &str, body: &str) {
    let title_js = serde_json::to_string(title).unwrap_or_else(|_| "\"Fit Journal\"".into());
    let body_js = serde_json::to_string(body).unwrap_or_else(|_| "\"Пора начинать подход!\"".into());
    let js = format!(
        r#"
        try {{
            const AudioCtx = window.AudioContext || window.webkitAudioContext;
            if (AudioCtx) {{
                const ctx = new AudioCtx();
                [0, 0.22, 0.44].forEach((offset, i) => {{
                    const osc = ctx.createOscillator();
                    const gain = ctx.createGain();
                    osc.type = 'sine';
                    osc.frequency.value = i === 2 ? 1046 : 880;
                    gain.gain.setValueAtTime(0.25, ctx.currentTime + offset);
                    gain.gain.exponentialRampToValueAtTime(0.001, ctx.currentTime + offset + 0.18);
                    osc.connect(gain);
                    gain.connect(ctx.destination);
                    osc.start(ctx.currentTime + offset);
                    osc.stop(ctx.currentTime + offset + 0.19);
                }});
            }}
        }} catch (e) {{}}
        try {{
            if (navigator.vibrate) {{
                navigator.vibrate([250, 120, 250, 120, 350]);
            }}
        }} catch (e) {{}}
        try {{
            if (typeof Notification !== 'undefined') {{
                if (Notification.permission === 'granted') {{
                    new Notification({title_js}, {{ body: {body_js} }});
                }} else if (Notification.permission === 'default') {{
                    Notification.requestPermission().then((perm) => {{
                        if (perm === 'granted') {{
                            new Notification({title_js}, {{ body: {body_js} }});
                        }}
                    }});
                }}
            }}
        }} catch (e) {{}}
        "#
    );
    let _ = dioxus::document::eval(&js);
}

fn start_rest_timer(
    sec: u32,
    mut timer_seconds: Signal<u32>,
    mut timer_running: Signal<bool>,
    mut timer_end_ts: Signal<Option<i64>>,
    notify_enabled: bool,
) {
    let dur = sec.max(1);
    timer_seconds.set(dur);
    timer_end_ts.set(Some(Local::now().timestamp() + dur as i64));
    timer_running.set(true);
    if notify_enabled {
        request_notification_permission();
    }
}

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let now = Local::now();
    let mut active_tab = use_signal(|| Tab::Workout);
    let mut app_data = use_signal(load_all_data);
    let mut workout_title = use_signal(|| "Свободная тренировка".to_string());
    let mut active_exercises = use_signal(|| {
        let snap = app_data.peek();
        make_starter_exercises(&snap)
    });

    // Таймер отдыха и уведомления
    let mut timer_seconds = use_signal(|| 0u32);
    let mut timer_running = use_signal(|| false);
    let mut timer_end_ts = use_signal(|| Option::<i64>::None);
    let mut status_toast = use_signal(|| Option::<String>::None);
    let mut sync_busy = use_signal(|| false);

    // Фильтр планов
    let mut plan_filter = use_signal(|| PlanFilter::All);

    // Фильтры каталога
    let mut search_query = use_signal(String::new);
    let mut selected_group = use_signal(|| "Все".to_string());
    let mut expanded_catalog_ex = use_signal(|| Option::<String>::None);

    // Поля для добавления своего упражнения
    let mut custom_name = use_signal(String::new);
    let mut custom_group = use_signal(|| "Грудь".to_string());
    let mut custom_equip = use_signal(|| "Тренажёр".to_string());
    let mut custom_desc = use_signal(String::new);

    // Календарь
    let mut cal_year = use_signal(|| now.year());
    let mut cal_month = use_signal(|| now.month());
    let mut selected_iso_date = use_signal(|| Option::<String>::None);

    // Мультиаккаунт
    let mut new_account_name = use_signal(String::new);

    // Калькуляторы
    let mut rm_weight_in = use_signal(|| "80".to_string());
    let mut rm_reps_in = use_signal(|| "8".to_string());
    let mut plate_target_in = use_signal(|| "85".to_string());
    let mut plate_bar_in = use_signal(|| "20".to_string());

    // Фоновый тик таймера с привязкой к реальному времени
    use_future(move || async move {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if *timer_running.read() {
                let end_opt = *timer_end_ts.read();
                if let Some(end_ts) = end_opt {
                    let rem = end_ts - Local::now().timestamp();
                    if rem > 0 {
                        let rem_u = rem as u32;
                        if *timer_seconds.read() != rem_u {
                            timer_seconds.set(rem_u);
                        }
                    } else {
                        timer_seconds.set(0);
                        timer_running.set(false);
                        timer_end_ts.set(None);
                        let notify_on = app_data.read().profile.notify_timer;
                        if notify_on {
                            trigger_timer_notification(
                                "Fit Journal — Отдых окончен!",
                                "Пора начинать следующий подход!",
                            );
                        }
                        status_toast.set(Some(
                            "🔔 Отдых окончен! Пора начинать следующий подход.".into(),
                        ));
                    }
                }
            }
        }
    });

    let data_snap = app_data.read().clone();
    let history_snapshot = data_snap.history.clone();
    let last_weights_snap = data_snap.last_weights.clone();
    let exercises_snapshot = active_exercises.read().clone();
    let total_exs_count = exercises_snapshot.len();

    let total_sets: usize = exercises_snapshot.iter().map(|e| e.sets.len()).sum();
    let done_sets: usize = exercises_snapshot
        .iter()
        .flat_map(|e| e.sets.iter())
        .filter(|s| s.done)
        .count();
    let total_volume = clean_zero(
        exercises_snapshot
            .iter()
            .flat_map(|e| e.sets.iter())
            .filter(|s| s.done)
            .map(|s| parse_num(&s.weight).max(0.0) * parse_num(&s.reps).max(0.0))
            .sum(),
    );

    let groups = [
        "Все",
        "★ Избранное",
        "Свои",
        "Грудь",
        "Спина",
        "Ноги",
        "Плечи",
        "Руки",
        "Пресс",
        "Кардио",
    ];

    let rest_sec_now = *timer_seconds.read();
    let rest_active = *timer_running.read();
    let current_tab = *active_tab.read();

    rsx! {
        style { "{STYLES}" }

        div {
            style: "max-width: 500px; margin: 0 auto; padding: 16px 14px 96px; min-height: 100vh;",

            // Уведомление (тост)
            if let Some(msg) = status_toast.read().clone() {
                div {
                    style: "background: #14532d; border: 1px solid #22c55e; color: #dcfce7; padding: 10px 14px; border-radius: 12px; margin-bottom: 12px; font-size: 13px; display: flex; justify-content: space-between; align-items: center; gap: 8px;",
                    span { "{msg}" }
                    button {
                        style: "background: transparent; color: #dcfce7; font-weight: 700; font-size: 16px;",
                        onclick: move |_| status_toast.set(None),
                        "×"
                    }
                }
            }

            // Глобальный таймер отдыха
            if rest_sec_now > 0 || rest_active {
                div {
                    style: "position: sticky; top: 8px; z-index: 20; background: #1e293b; border: 1px solid #3b82f6; border-radius: 14px; padding: 10px 14px; margin-bottom: 14px; display: flex; align-items: center; justify-content: space-between; gap: 8px; box-shadow: 0 8px 20px rgba(0,0,0,0.4);",
                    div {
                        div {
                            style: "font-size: 11px; color: #93c5fd; font-weight: 600;",
                            if data_snap.profile.notify_timer { "ОТДЫХ • 🔔" } else { "ОТДЫХ" }
                        }
                        div {
                            style: "font-size: 22px; font-weight: 800; font-variant-numeric: tabular-nums;",
                            "{format_timer(rest_sec_now)}"
                        }
                    }
                    div {
                        style: "display: flex; gap: 6px;",
                        button {
                            style: "background: #334155; color: #fff; padding: 7px 10px; border-radius: 8px; font-size: 12px; font-weight: 600;",
                            onclick: move |_| {
                                let cur = *timer_seconds.read();
                                let next = cur.saturating_sub(15);
                                timer_seconds.set(next);
                                if *timer_running.read() {
                                    if next == 0 {
                                        timer_running.set(false);
                                        timer_end_ts.set(None);
                                    } else {
                                        timer_end_ts.set(Some(Local::now().timestamp() + next as i64));
                                    }
                                }
                            },
                            "-15с"
                        }
                        button {
                            style: "background: #334155; color: #fff; padding: 7px 10px; border-radius: 8px; font-size: 12px; font-weight: 600;",
                            onclick: move |_| {
                                let next = *timer_seconds.read() + 15;
                                timer_seconds.set(next);
                                if *timer_running.read() {
                                    timer_end_ts.set(Some(Local::now().timestamp() + next as i64));
                                }
                            },
                            "+15с"
                        }
                        button {
                            style: "background: #3b82f6; color: #fff; padding: 7px 10px; border-radius: 8px; font-size: 12px; font-weight: 600;",
                            onclick: move |_| {
                                let running = *timer_running.read();
                                if running {
                                    timer_running.set(false);
                                    timer_end_ts.set(None);
                                } else {
                                    let cur = *timer_seconds.read();
                                    if cur > 0 {
                                        timer_end_ts.set(Some(Local::now().timestamp() + cur as i64));
                                        timer_running.set(true);
                                    }
                                }
                            },
                            if rest_active { "Пауза" } else { "Старт" }
                        }
                        button {
                            style: "background: #475569; color: #fff; padding: 7px 10px; border-radius: 8px; font-size: 12px;",
                            onclick: move |_| {
                                timer_running.set(false);
                                timer_seconds.set(0);
                                timer_end_ts.set(None);
                            },
                            "×"
                        }
                    }
                }
            }

            // =====================================================
            // ВКЛАДКА 1: АКТИВНАЯ ТРЕНИРОВКА
            // =====================================================
            if current_tab == Tab::Workout {
                div {
                    style: "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 16px; margin-bottom: 14px;",
                    div {
                        style: "display: flex; justify-content: space-between; align-items: center; gap: 8px; margin-bottom: 8px;",
                        span {
                            style: "font-size: 11px; color: #3b82f6; font-weight: 700; text-transform: uppercase; letter-spacing: 0.05em;",
                            "Fit Journal • {data_snap.profile.name}"
                        }
                        div {
                            style: "display: flex; gap: 6px; align-items: center;",
                            button {
                                title: "Включить/выключить уведомления таймера",
                                style: if data_snap.profile.notify_timer {
                                    "background: #14532d; color: #86efac; font-size: 12px; padding: 5px 8px; border-radius: 8px; font-weight: 700;"
                                } else {
                                    "background: #1e2433; color: #6b7280; font-size: 12px; padding: 5px 8px; border-radius: 8px; font-weight: 600;"
                                },
                                onclick: move |_| {
                                    let updated = {
                                        let mut st = app_data.write();
                                        st.profile.notify_timer = !st.profile.notify_timer;
                                        st.profile.clone()
                                    };
                                    save_profile(&updated);
                                    if updated.notify_timer {
                                        request_notification_permission();
                                        status_toast.set(Some("Уведомления таймера включены.".into()));
                                    } else {
                                        status_toast.set(Some("Уведомления таймера отключены.".into()));
                                    }
                                },
                                if data_snap.profile.notify_timer { "🔔" } else { "🔕" }
                            }
                            button {
                                style: "background: #1e293b; color: #93c5fd; font-size: 12px; padding: 5px 10px; border-radius: 8px; font-weight: 600;",
                                onclick: move |_| {
                                    let (def, notify_on) = {
                                        let st = app_data.read();
                                        (st.profile.default_rest_sec, st.profile.notify_timer)
                                    };
                                    start_rest_timer(def, timer_seconds, timer_running, timer_end_ts, notify_on);
                                },
                                "⏱ {data_snap.profile.default_rest_sec}с"
                            }
                        }
                    }

                    input {
                        style: "font-size: 18px; font-weight: 700; text-align: left; background: transparent; border: none; padding: 4px 0 12px; color: #fff;",
                        value: "{workout_title}",
                        oninput: move |evt| workout_title.set(evt.value()),
                    }

                    div {
                        style: "display: grid; grid-template-columns: 1fr 1fr; gap: 10px;",
                        div {
                            style: "background: #0b0d12; border-radius: 12px; padding: 10px 12px;",
                            div { style: "font-size: 12px; color: #9ca3af;", "Выполнено подходов" }
                            div { style: "font-size: 18px; font-weight: 700; margin-top: 2px;", "{done_sets} / {total_sets}" }
                        }
                        div {
                            style: "background: #0b0d12; border-radius: 12px; padding: 10px 12px;",
                            div { style: "font-size: 12px; color: #9ca3af;", "Тоннаж" }
                            div { style: "font-size: 18px; font-weight: 700; margin-top: 2px; color: #22c55e;", "{fmt_num(total_volume)} кг" }
                        }
                    }
                }

                if exercises_snapshot.is_empty() {
                    div {
                        style: "text-align: center; padding: 36px 20px; background: #141821; border: 1px dashed #283042; border-radius: 16px; margin-bottom: 14px; color: #9ca3af;",
                        div { style: "font-size: 15px; margin-bottom: 12px;", "В тренировке пока нет упражнений" }
                        div {
                            style: "display: flex; gap: 8px; justify-content: center;",
                            button {
                                style: "background: #3b82f6; color: #fff; padding: 10px 14px; border-radius: 10px; font-weight: 600;",
                                onclick: move |_| active_tab.set(Tab::Plans),
                                "Выбрать план"
                            }
                            button {
                                style: "background: #1f2937; color: #fff; padding: 10px 14px; border-radius: 10px; font-weight: 600;",
                                onclick: move |_| active_tab.set(Tab::Catalog),
                                "Открыть каталог"
                            }
                        }
                    }
                }

                for (ex_idx, ex) in exercises_snapshot.into_iter().enumerate() {
                    {
                        let prev = last_weights_snap.get(&ex.name).copied();
                        let ex_done = ex.sets.iter().filter(|s| s.done).count();
                        let ex_total = ex.sets.len();
                        let all_done = ex_total > 0 && ex_done == ex_total;
                        let preview_weight = ex
                            .sets
                            .first()
                            .map(|s| s.weight.clone())
                            .unwrap_or_else(|| "0".into());
                        let best_1rm = clean_zero(
                            ex.sets
                                .iter()
                                .filter(|s| s.done)
                                .map(|s| calc_1rm(parse_num(&s.weight), parse_num(&s.reps)))
                                .fold(0.0, f64::max),
                        );
                        let video_url = ex.video_url.clone();
                        let is_first = ex_idx == 0;
                        let is_last = ex_idx + 1 >= total_exs_count;
                        let card_border = if all_done {
                            "background: #141821; border: 1px solid rgba(34, 197, 94, 0.55); border-radius: 16px; padding: 14px; margin-bottom: 12px;"
                        } else if ex.expanded {
                            "background: #141821; border: 1px solid #3b82f6; border-radius: 16px; padding: 14px; margin-bottom: 12px;"
                        } else {
                            "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 14px; margin-bottom: 12px;"
                        };
                        let ex_name_for_add = ex.name.clone();
                        let lw_for_add = last_weights_snap.clone();

                        rsx! {
                            div {
                                key: "{ex_idx}-{ex.name}",
                                style: "{card_border}",

                                // Шапка карточки упражнения: клик слева раскрывает/сворачивает подходы, справа ↑ ↓ ×
                                div {
                                    style: "display: flex; justify-content: space-between; align-items: flex-start; gap: 8px;",

                                    // Кликабельная область для открытия подходов
                                    div {
                                        style: "flex: 1; cursor: pointer;",
                                        onclick: move |_| {
                                            let cur = active_exercises.read()[ex_idx].expanded;
                                            active_exercises.write()[ex_idx].expanded = !cur;
                                        },
                                        div {
                                            style: "display: flex; align-items: center; gap: 6px;",
                                            span {
                                                style: "font-size: 13px; color: #60a5fa; font-weight: 800;",
                                                if ex.expanded { "▾" } else { "▸" }
                                            }
                                            span {
                                                style: "font-size: 15px; font-weight: 700;",
                                                "{ex_idx + 1}. {ex.name}"
                                            }
                                        }
                                        div {
                                            style: "display: flex; gap: 6px; align-items: center; margin-top: 6px; flex-wrap: wrap;",
                                            span {
                                                style: "font-size: 11px; background: #1e293b; color: #93c5fd; padding: 2px 8px; border-radius: 999px;",
                                                "{ex.muscle_group}"
                                            }
                                            span {
                                                style: if all_done {
                                                    "font-size: 11px; background: #14532d; color: #86efac; padding: 2px 8px; border-radius: 999px; font-weight: 700;"
                                                } else {
                                                    "font-size: 11px; background: #0f131b; color: #d1d5db; padding: 2px 8px; border-radius: 999px; font-weight: 600;"
                                                },
                                                "{ex_done}/{ex_total} подх. • {preview_weight} кг"
                                            }
                                            if let Some((pw, pr)) = prev {
                                                span {
                                                    style: "font-size: 11px; color: #9ca3af;",
                                                    "Прошлый: {fmt_num(pw)} кг × {pr}"
                                                }
                                            }
                                            if best_1rm > 0.0 {
                                                span {
                                                    style: "font-size: 11px; color: #f59e0b; font-weight: 600;",
                                                    "1ПМ ~ {fmt_num(best_1rm)} кг"
                                                }
                                            }
                                        }
                                        if !ex.expanded {
                                            div {
                                                style: "font-size: 11px; color: #60a5fa; margin-top: 6px;",
                                                "Нажмите, чтобы открыть подходы"
                                            }
                                        }
                                    }

                                    // Кнопки перестановки вверх/вниз и удаления
                                    div {
                                        style: "display: flex; gap: 4px; align-items: center; flex-shrink: 0;",
                                        button {
                                            title: "Поднять выше",
                                            disabled: is_first,
                                            style: "width: 28px; height: 28px; border-radius: 8px; background: #1e293b; color: #e2e8f0; font-size: 13px; font-weight: 800;",
                                            onclick: move |_| {
                                                let mut exs = active_exercises.write();
                                                if ex_idx > 0 && ex_idx < exs.len() {
                                                    exs.swap(ex_idx, ex_idx - 1);
                                                }
                                            },
                                            "↑"
                                        }
                                        button {
                                            title: "Опустить ниже",
                                            disabled: is_last,
                                            style: "width: 28px; height: 28px; border-radius: 8px; background: #1e293b; color: #e2e8f0; font-size: 13px; font-weight: 800;",
                                            onclick: move |_| {
                                                let mut exs = active_exercises.write();
                                                if ex_idx + 1 < exs.len() {
                                                    exs.swap(ex_idx, ex_idx + 1);
                                                }
                                            },
                                            "↓"
                                        }
                                        button {
                                            title: "Удалить упражнение",
                                            style: "width: 28px; height: 28px; border-radius: 8px; background: transparent; color: #6b7280; font-size: 18px;",
                                            onclick: move |_| {
                                                active_exercises.write().remove(ex_idx);
                                            },
                                            "×"
                                        }
                                    }
                                }

                                // Раскрытое содержимое: техника и подходы
                                if ex.expanded {
                                    div {
                                        style: "margin-top: 12px; padding-top: 10px; border-top: 1px solid #232a3a;",

                                        div {
                                            style: "display: flex; justify-content: space-between; align-items: center; gap: 8px; margin-bottom: 10px;",
                                            button {
                                                style: "background: #1e293b; color: #93c5fd; border-radius: 8px; padding: 6px 10px; font-size: 12px; font-weight: 600;",
                                                onclick: move |_| {
                                                    let cur = active_exercises.read()[ex_idx].show_info;
                                                    active_exercises.write()[ex_idx].show_info = !cur;
                                                },
                                                if ex.show_info { "Скрыть технику" } else { "ℹ Техника и видео" }
                                            }
                                            button {
                                                style: "background: #1c2230; color: #9ca3af; border-radius: 8px; padding: 6px 10px; font-size: 12px; font-weight: 600;",
                                                onclick: move |_| {
                                                    active_exercises.write()[ex_idx].expanded = false;
                                                },
                                                "Свернуть ▲"
                                            }
                                        }

                                        if ex.show_info {
                                            div {
                                                style: "background: #0b0d12; border: 1px solid #232a3a; border-radius: 12px; padding: 10px 12px; margin: 0 0 10px; font-size: 13px; line-height: 1.45; color: #d1d5db;",
                                                p { style: "margin: 0 0 10px;", "{ex.description}" }
                                                button {
                                                    style: "background: #dc2626; color: #fff; padding: 7px 12px; border-radius: 8px; font-size: 12px; font-weight: 600;",
                                                    onclick: move |_| open_url(&video_url),
                                                    "▶ Смотреть видео техники на YouTube"
                                                }
                                            }
                                        }

                                        // Карточки подходов с крупными кнопками - / +
                                        for (set_idx, set) in ex.sets.into_iter().enumerate() {
                                            div {
                                                key: "{set_idx}",
                                                style: if set.done {
                                                    "margin-bottom: 8px; padding: 10px; border-radius: 12px; background: rgba(34, 197, 94, 0.14); border: 1px solid rgba(34, 197, 94, 0.35);"
                                                } else {
                                                    "margin-bottom: 8px; padding: 10px; border-radius: 12px; background: #0f131b; border: 1px solid #1e2433;"
                                                },

                                                // Верхняя строка подхода: номер, тип, RPE, галочка, удалить
                                                div {
                                                    style: "display: flex; justify-content: space-between; align-items: center; gap: 8px; margin-bottom: 8px;",
                                                    div {
                                                        style: "display: flex; align-items: center; gap: 6px;",
                                                        span {
                                                            style: "font-size: 12px; color: #9ca3af; font-weight: 700;",
                                                            "Подход {set_idx + 1}"
                                                        }
                                                        button {
                                                            title: "Р — рабочий, М — разминка, Д — дроп-сет",
                                                            style: "height: 26px; padding: 0 9px; border-radius: 7px; background: #1e2433; color: {set.set_type.color()}; font-weight: 800; font-size: 12px;",
                                                            onclick: move |_| {
                                                                let next = active_exercises.read()[ex_idx].sets[set_idx].set_type.next();
                                                                active_exercises.write()[ex_idx].sets[set_idx].set_type = next;
                                                            },
                                                            "{set.set_type.short()}"
                                                        }
                                                    }
                                                    div {
                                                        style: "display: flex; align-items: center; gap: 6px;",
                                                        span { style: "font-size: 11px; color: #9ca3af;", "RPE" }
                                                        input {
                                                            style: "width: 44px; text-align: center; padding: 4px; font-size: 13px; color: #fbbf24;",
                                                            value: "{set.rpe}",
                                                            placeholder: "8",
                                                            oninput: move |evt| {
                                                                active_exercises.write()[ex_idx].sets[set_idx].rpe = evt.value();
                                                            }
                                                        }
                                                        button {
                                                            style: if set.done {
                                                                "height: 32px; padding: 0 12px; border-radius: 9px; background: #22c55e; color: #052e16; font-weight: 800; font-size: 14px;"
                                                            } else {
                                                                "height: 32px; padding: 0 12px; border-radius: 9px; background: #232a3a; color: #9ca3af; font-weight: 700; font-size: 14px;"
                                                            },
                                                            onclick: move |_| {
                                                                let was_done = active_exercises.read()[ex_idx].sets[set_idx].done;
                                                                active_exercises.write()[ex_idx].sets[set_idx].done = !was_done;
                                                                if !was_done {
                                                                    let (def, notify_on) = {
                                                                        let st = app_data.read();
                                                                        (st.profile.default_rest_sec, st.profile.notify_timer)
                                                                    };
                                                                    start_rest_timer(def, timer_seconds, timer_running, timer_end_ts, notify_on);
                                                                }
                                                            },
                                                            "✓"
                                                        }
                                                        button {
                                                            style: "height: 32px; width: 28px; background: transparent; color: #6b7280; font-size: 16px;",
                                                            onclick: move |_| {
                                                                active_exercises.write()[ex_idx].sets.remove(set_idx);
                                                            },
                                                            "×"
                                                        }
                                                    }
                                                }

                                                // Нижняя строка: степперы веса (- / + 2.5 кг) и повторений (- / + 1)
                                                div {
                                                    style: "display: grid; grid-template-columns: 1fr 1fr; gap: 10px;",

                                                    // Вес
                                                    div {
                                                        div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 4px; text-align: center;", "Вес (кг)" }
                                                        div {
                                                            style: "display: grid; grid-template-columns: 36px 1fr 36px; gap: 5px; align-items: center;",
                                                            button {
                                                                style: "height: 36px; border-radius: 9px; background: #1e293b; color: #fff; font-size: 18px; font-weight: 700;",
                                                                onclick: move |_| {
                                                                    let cur = active_exercises.read()[ex_idx].sets[set_idx].weight.clone();
                                                                    active_exercises.write()[ex_idx].sets[set_idx].weight = adjust_weight(&cur, -2.5);
                                                                },
                                                                "−"
                                                            }
                                                            input {
                                                                style: "height: 36px; text-align: center; font-weight: 700; padding: 4px;",
                                                                value: "{set.weight}",
                                                                placeholder: "0",
                                                                oninput: move |evt| {
                                                                    active_exercises.write()[ex_idx].sets[set_idx].weight = evt.value();
                                                                }
                                                            }
                                                            button {
                                                                style: "height: 36px; border-radius: 9px; background: #1e293b; color: #60a5fa; font-size: 18px; font-weight: 700;",
                                                                onclick: move |_| {
                                                                    let cur = active_exercises.read()[ex_idx].sets[set_idx].weight.clone();
                                                                    active_exercises.write()[ex_idx].sets[set_idx].weight = adjust_weight(&cur, 2.5);
                                                                },
                                                                "+"
                                                            }
                                                        }
                                                    }

                                                    // Повторения
                                                    div {
                                                        div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 4px; text-align: center;", "Повторы" }
                                                        div {
                                                            style: "display: grid; grid-template-columns: 36px 1fr 36px; gap: 5px; align-items: center;",
                                                            button {
                                                                style: "height: 36px; border-radius: 9px; background: #1e293b; color: #fff; font-size: 18px; font-weight: 700;",
                                                                onclick: move |_| {
                                                                    let cur = active_exercises.read()[ex_idx].sets[set_idx].reps.clone();
                                                                    active_exercises.write()[ex_idx].sets[set_idx].reps = adjust_reps(&cur, -1);
                                                                },
                                                                "−"
                                                            }
                                                            input {
                                                                style: "height: 36px; text-align: center; font-weight: 700; padding: 4px;",
                                                                value: "{set.reps}",
                                                                placeholder: "0",
                                                                oninput: move |evt| {
                                                                    active_exercises.write()[ex_idx].sets[set_idx].reps = evt.value();
                                                                }
                                                            }
                                                            button {
                                                                style: "height: 36px; border-radius: 9px; background: #1e293b; color: #60a5fa; font-size: 18px; font-weight: 700;",
                                                                onclick: move |_| {
                                                                    let cur = active_exercises.read()[ex_idx].sets[set_idx].reps.clone();
                                                                    active_exercises.write()[ex_idx].sets[set_idx].reps = adjust_reps(&cur, 1);
                                                                },
                                                                "+"
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }

                                        button {
                                            style: "width: 100%; margin-top: 6px; padding: 9px; border-radius: 10px; background: #1c2230; color: #60a5fa; font-weight: 600; font-size: 13px;",
                                            onclick: move |_| {
                                                let mut exs = active_exercises.write();
                                                let fallback_w = lw_for_add
                                                    .get(&ex_name_for_add)
                                                    .map(|(w, _)| fmt_num(*w))
                                                    .unwrap_or_else(|| "20".into());
                                                let next_set = exs[ex_idx]
                                                    .sets
                                                    .last()
                                                    .map(|last| WorkoutSet {
                                                        weight: fmt_num(parse_num(&last.weight).max(0.0)),
                                                        reps: adjust_reps(&last.reps, 0),
                                                        rpe: last.rpe.clone(),
                                                        set_type: SetType::Working,
                                                        done: false,
                                                    })
                                                    .unwrap_or(WorkoutSet {
                                                        weight: fallback_w,
                                                        reps: DEFAULT_REPS.into(),
                                                        rpe: "8".into(),
                                                        set_type: SetType::Working,
                                                        done: false,
                                                    });
                                                exs[ex_idx].sets.push(next_set);
                                            },
                                            "+ Добавить подход"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                div {
                    style: "display: flex; flex-direction: column; gap: 10px; margin-top: 14px;",
                    button {
                        style: "width: 100%; padding: 12px; border-radius: 12px; background: #1e293b; color: #93c5fd; font-weight: 600; font-size: 14px;",
                        onclick: move |_| active_tab.set(Tab::Catalog),
                        "+ Добавить упражнение из каталога"
                    }
                    button {
                        style: "width: 100%; padding: 14px; border-radius: 12px; background: #22c55e; color: #052e16; font-weight: 800; font-size: 15px;",
                        onclick: move |_| {
                            let exs = active_exercises.read().clone();
                            let done_cnt: usize = exs.iter().flat_map(|e| e.sets.iter()).filter(|s| s.done).count();
                            if done_cnt == 0 {
                                status_toast.set(Some("Отметьте хотя бы один подход (✓), чтобы сохранить тренировку.".into()));
                                return;
                            }
                            let vol = clean_zero(
                                exs.iter()
                                    .flat_map(|e| e.sets.iter())
                                    .filter(|s| s.done)
                                    .map(|s| parse_num(&s.weight).max(0.0) * parse_num(&s.reps).max(0.0))
                                    .sum(),
                            );
                            let dt = Local::now();
                            let res = save_completed_workout(
                                &workout_title.read(),
                                &dt.format("%d.%m.%Y %H:%M").to_string(),
                                &dt.format("%Y-%m-%d").to_string(),
                                vol,
                                done_cnt,
                                &exs,
                            );
                            match res {
                                Ok(_) => {
                                    app_data.set(load_all_data());
                                    timer_running.set(false);
                                    timer_seconds.set(0);
                                    timer_end_ts.set(None);
                                    status_toast.set(Some("Тренировка сохранена! Рабочие веса обновлены по умолчанию.".into()));
                                    active_tab.set(Tab::History);
                                }
                                Err(e) => {
                                    status_toast.set(Some(format!("Ошибка сохранения в БД: {e}")));
                                }
                            }
                        },
                        "Завершить и сохранить тренировку"
                    }
                }
            }

            // =====================================================
            // ВКЛАДКА 2: ГОТОВЫЕ ПЛАНЫ (С ФИЛЬТРОМ БЕЗ ШТАНГИ)
            // =====================================================
            if current_tab == Tab::Plans {
                {
                    let all_plans = workout_plans();
                    let no_barbell_cnt = all_plans.iter().filter(|p| p.no_barbell).count();
                    let with_barbell_cnt = all_plans.len().saturating_sub(no_barbell_cnt);
                    let cur_pf = *plan_filter.read();
                    let filtered_plans: Vec<WorkoutPlan> = all_plans
                        .into_iter()
                        .filter(|p| match cur_pf {
                            PlanFilter::All => true,
                            PlanFilter::NoBarbell => p.no_barbell,
                            PlanFilter::WithBarbell => !p.no_barbell,
                        })
                        .collect();

                    rsx! {
                        h1 { style: "margin: 0 0 6px; font-size: 22px;", "Готовые планы" }
                        p {
                            style: "margin: 0 0 12px; font-size: 13px; color: #9ca3af;",
                            "По умолчанию {DEFAULT_SETS}×{DEFAULT_REPS}. Последние рабочие веса подставляются автоматически."
                        }

                        div {
                            style: "display: flex; gap: 6px; margin-bottom: 14px; flex-wrap: wrap;",
                            for (pf, lbl) in [
                                (PlanFilter::All, format!("Все ({})", no_barbell_cnt + with_barbell_cnt)),
                                (PlanFilter::NoBarbell, format!("Без штанги ({no_barbell_cnt})")),
                                (PlanFilter::WithBarbell, format!("Со штангой ({with_barbell_cnt})")),
                            ] {
                                button {
                                    key: "{lbl}",
                                    style: if cur_pf == pf {
                                        "padding: 7px 12px; border-radius: 999px; background: #3b82f6; color: #fff; font-size: 12px; font-weight: 700;"
                                    } else {
                                        "padding: 7px 12px; border-radius: 999px; background: #141821; border: 1px solid #232a3a; color: #9ca3af; font-size: 12px; font-weight: 600;"
                                    },
                                    onclick: move |_| plan_filter.set(pf),
                                    "{lbl}"
                                }
                            }
                        }

                        for (p_idx, plan) in filtered_plans.into_iter().enumerate() {
                            {
                                let plan_clone: WorkoutPlan = plan.clone();
                                let catalog_clone = data_snap.catalog.clone();
                                let lw_clone = last_weights_snap.clone();
                                rsx! {
                                    div {
                                        key: "{p_idx}-{plan.title}",
                                        style: "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 16px; margin-bottom: 12px;",
                                        div {
                                            style: "display: flex; justify-content: space-between; align-items: flex-start; gap: 8px; margin-bottom: 4px;",
                                            div { style: "font-size: 16px; font-weight: 700;", "{plan.title}" }
                                            span {
                                                style: if plan.no_barbell {
                                                    "font-size: 10px; background: #14532d; color: #86efac; padding: 3px 7px; border-radius: 999px; font-weight: 700; white-space: nowrap;"
                                                } else {
                                                    "font-size: 10px; background: #1e293b; color: #93c5fd; padding: 3px 7px; border-radius: 999px; font-weight: 700; white-space: nowrap;"
                                                },
                                                if plan.no_barbell { "Без штанги" } else { "Штанга" }
                                            }
                                        }
                                        div { style: "font-size: 12px; color: #60a5fa; margin-bottom: 10px;", "{plan.subtitle}" }

                                        div {
                                            style: "display: flex; flex-direction: column; gap: 4px; margin-bottom: 12px; font-size: 13px; color: #d1d5db;",
                                            for (i, pe) in plan.exercises.iter().enumerate() {
                                                {
                                                    let saved_hint = lw_clone
                                                        .get(pe.name)
                                                        .map(|(w, _)| format!(" ({} кг)", fmt_num(*w)))
                                                        .unwrap_or_default();
                                                    rsx! {
                                                        div {
                                                            key: "{i}",
                                                            "• {pe.name} — {pe.sets} × {pe.reps}{saved_hint}"
                                                        }
                                                    }
                                                }
                                            }
                                        }

                                        button {
                                            style: "width: 100%; padding: 11px; border-radius: 10px; background: #3b82f6; color: #fff; font-weight: 700; font-size: 14px;",
                                            onclick: move |_| {
                                                let mut built = Vec::new();
                                                for pe in &plan_clone.exercises {
                                                    let info = catalog_clone.iter().find(|c| c.info.name == pe.name);
                                                    let sets = build_default_sets(
                                                        pe.name,
                                                        &lw_clone,
                                                        pe.default_weight,
                                                        pe.sets,
                                                        pe.reps,
                                                    );
                                                    built.push(ActiveExercise {
                                                        name: pe.name.to_string(),
                                                        muscle_group: info
                                                            .map(|i| i.info.muscle_group.clone())
                                                            .unwrap_or_else(|| "Общее".into()),
                                                        description: info
                                                            .map(|i| i.info.description.clone())
                                                            .unwrap_or_default(),
                                                        video_url: info
                                                            .map(|i| i.info.video_url.clone())
                                                            .unwrap_or_default(),
                                                        sets,
                                                        show_info: false,
                                                        expanded: false,
                                                    });
                                                }
                                                workout_title.set(plan_clone.title.to_string());
                                                active_exercises.set(built);
                                                status_toast.set(Some(format!(
                                                    "План «{}» загружен! Нажмите на упражнение, чтобы открыть подходы.",
                                                    plan_clone.title
                                                )));
                                                active_tab.set(Tab::Workout);
                                            },
                                            "Начать этот план"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // =====================================================
            // ВКЛАДКА 3: КАТАЛОГ + ИЗБРАННОЕ + СВОИ
            // =====================================================
            if current_tab == Tab::Catalog {
                h1 { style: "margin: 0 0 12px; font-size: 22px;", "Каталог упражнений ({data_snap.catalog.len()})" }

                input {
                    style: "margin-bottom: 10px; padding: 11px 14px;",
                    value: "{search_query}",
                    placeholder: "Поиск по названию или тренажёру...",
                    oninput: move |evt| search_query.set(evt.value()),
                }

                div {
                    style: "display: flex; gap: 6px; overflow-x: auto; padding-bottom: 8px; margin-bottom: 12px;",
                    for g in groups {
                        {
                            let g_str = g.to_string();
                            let is_sel = *selected_group.read() == g_str;
                            rsx! {
                                button {
                                    key: "{g}",
                                    style: if is_sel {
                                        "padding: 7px 12px; border-radius: 999px; background: #3b82f6; color: #fff; font-size: 12px; font-weight: 700; white-space: nowrap;"
                                    } else {
                                        "padding: 7px 12px; border-radius: 999px; background: #141821; border: 1px solid #232a3a; color: #9ca3af; font-size: 12px; font-weight: 600; white-space: nowrap;"
                                    },
                                    onclick: move |_| selected_group.set(g_str.clone()),
                                    "{g}"
                                }
                            }
                        }
                    }
                }

                for (idx, item) in data_snap
                    .catalog
                    .iter()
                    .filter(|e| {
                        let q = search_query.read().to_lowercase();
                        let grp = selected_group.read().clone();
                        let match_group = match grp.as_str() {
                            "Все" => true,
                            "★ Избранное" => e.is_favorite,
                            "Свои" => e.is_custom,
                            other => e.info.muscle_group == other,
                        };
                        let match_q = q.is_empty()
                            || e.info.name.to_lowercase().contains(&q)
                            || e.info.equipment.to_lowercase().contains(&q);
                        match_group && match_q
                    })
                    .cloned()
                    .enumerate()
                {
                    {
                        let item_name = item.info.name.clone();
                        let item_name_toggle = item.info.name.clone();
                        let item_name_fav = item.info.name.clone();
                        let item_for_add = item.info.clone();
                        let video_url = item.info.video_url.clone();
                        let is_open = expanded_catalog_ex.read().as_deref() == Some(item_name.as_str());
                        let is_fav = item.is_favorite;
                        let lw_clone = last_weights_snap.clone();
                        let saved_w = lw_clone.get(&item_name).copied();

                        rsx! {
                            div {
                                key: "{idx}-{item_name}",
                                style: "background: #141821; border: 1px solid #232a3a; border-radius: 14px; padding: 13px; margin-bottom: 10px;",

                                div {
                                    style: "display: flex; justify-content: space-between; align-items: center; gap: 8px;",
                                    div {
                                        div { style: "font-size: 15px; font-weight: 700;", "{item.info.name}" }
                                        div {
                                            style: "font-size: 12px; color: #9ca3af; margin-top: 2px;",
                                            "{item.info.muscle_group} • {item.info.equipment}"
                                            if let Some((w, r)) = saved_w {
                                                span {
                                                    style: "color: #86efac; font-weight: 600;",
                                                    " • посл: {fmt_num(w)} кг × {r}"
                                                }
                                            }
                                        }
                                    }
                                    div {
                                        style: "display: flex; gap: 5px; flex-shrink: 0;",
                                        button {
                                            title: "В избранное",
                                            style: if is_fav {
                                                "background: #422006; color: #facc15; padding: 6px 9px; border-radius: 8px; font-size: 14px;"
                                            } else {
                                                "background: #1e2433; color: #6b7280; padding: 6px 9px; border-radius: 8px; font-size: 14px;"
                                            },
                                            onclick: move |_| {
                                                toggle_favorite(&item_name_fav);
                                                app_data.set(load_all_data());
                                            },
                                            if is_fav { "★" } else { "☆" }
                                        }
                                        button {
                                            style: "background: #1e293b; color: #93c5fd; padding: 7px 9px; border-radius: 8px; font-size: 12px; font-weight: 600;",
                                            onclick: move |_| {
                                                let cur = expanded_catalog_ex.read().clone();
                                                if cur.as_deref() == Some(item_name_toggle.as_str()) {
                                                    expanded_catalog_ex.set(None);
                                                } else {
                                                    expanded_catalog_ex.set(Some(item_name_toggle.clone()));
                                                }
                                            },
                                            if is_open { "Скрыть" } else { "Инфо" }
                                        }
                                        button {
                                            style: "background: #22c55e; color: #052e16; padding: 7px 10px; border-radius: 8px; font-size: 12px; font-weight: 800;",
                                            onclick: move |_| {
                                                let sets = build_default_sets(
                                                    &item_for_add.name,
                                                    &lw_clone,
                                                    "20",
                                                    DEFAULT_SETS,
                                                    DEFAULT_REPS,
                                                );
                                                active_exercises.write().push(ActiveExercise {
                                                    name: item_for_add.name.clone(),
                                                    muscle_group: item_for_add.muscle_group.clone(),
                                                    description: item_for_add.description.clone(),
                                                    video_url: item_for_add.video_url.clone(),
                                                    show_info: false,
                                                    expanded: false,
                                                    sets,
                                                });
                                                status_toast.set(Some(format!(
                                                    "«{}» добавлено ({DEFAULT_SETS}×{DEFAULT_REPS})",
                                                    item_for_add.name
                                                )));
                                                active_tab.set(Tab::Workout);
                                            },
                                            "+ В зал"
                                        }
                                    }
                                }

                                if is_open {
                                    div {
                                        style: "margin-top: 10px; padding-top: 10px; border-top: 1px solid #232a3a; font-size: 13px; line-height: 1.45; color: #d1d5db;",
                                        p { style: "margin: 0 0 10px;", "{item.info.description}" }
                                        button {
                                            style: "background: #dc2626; color: #fff; padding: 8px 12px; border-radius: 8px; font-size: 12px; font-weight: 600;",
                                            onclick: move |_| open_url(&video_url),
                                            "▶ Смотреть видео выполнения на YouTube"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // Создание своего упражнения
                div {
                    style: "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 14px; margin-top: 16px;",
                    div { style: "font-size: 15px; font-weight: 700; margin-bottom: 10px;", "Добавить своё упражнение" }
                    div {
                        style: "display: flex; flex-direction: column; gap: 8px;",
                        input {
                            value: "{custom_name}",
                            placeholder: "Название упражнения...",
                            oninput: move |evt| custom_name.set(evt.value()),
                        }
                        div {
                            style: "display: grid; grid-template-columns: 1fr 1fr; gap: 8px;",
                            select {
                                value: "{custom_group}",
                                onchange: move |evt| custom_group.set(evt.value()),
                                option { value: "Грудь", "Грудь" }
                                option { value: "Спина", "Спина" }
                                option { value: "Ноги", "Ноги" }
                                option { value: "Плечи", "Плечи" }
                                option { value: "Руки", "Руки" }
                                option { value: "Пресс", "Пресс" }
                                option { value: "Кардио", "Кардио" }
                            }
                            input {
                                value: "{custom_equip}",
                                placeholder: "Тренажёр / инвентарь",
                                oninput: move |evt| custom_equip.set(evt.value()),
                            }
                        }
                        textarea {
                            rows: "2",
                            value: "{custom_desc}",
                            placeholder: "Краткое описание техники...",
                            oninput: move |evt| custom_desc.set(evt.value()),
                        }
                        button {
                            style: "padding: 10px; border-radius: 10px; background: #3b82f6; color: #fff; font-weight: 700;",
                            onclick: move |_| {
                                let name = custom_name.read().trim().to_string();
                                if !name.is_empty() {
                                    let q = format!("техника {}", name).replace(' ', "+");
                                    let desc = custom_desc.read().trim().to_string();
                                    let new_ex = ExerciseInfo {
                                        name: name.clone(),
                                        muscle_group: custom_group.read().clone(),
                                        equipment: custom_equip.read().trim().to_string(),
                                        description: if desc.is_empty() {
                                            "Выполняйте упражнение подконтрольно в полной амплитуде.".into()
                                        } else {
                                            desc
                                        },
                                        video_url: format!("https://www.youtube.com/results?search_query={q}"),
                                    };
                                    add_custom_exercise(&new_ex);
                                    app_data.set(load_all_data());
                                    custom_name.set(String::new());
                                    custom_desc.set(String::new());
                                    status_toast.set(Some(format!("Упражнение «{name}» сохранено в БД!")));
                                }
                            },
                            "Сохранить в каталог"
                        }
                    }
                }
            }

            // =====================================================
            // ВКЛАДКА 4: КАЛЕНДАРЬ И ИСТОРИЯ
            // =====================================================
            if current_tab == Tab::History {
                {
                    let year = *cal_year.read();
                    let month = *cal_month.read();
                    let first_wd = NaiveDate::from_ymd_opt(year, month, 1)
                        .unwrap()
                        .weekday()
                        .num_days_from_monday() as usize;
                    let total_days = days_in_month(year, month);
                    let workout_dates: HashSet<String> = history_snapshot
                        .iter()
                        .map(|w| w.iso_date.clone())
                        .collect();
                    let sel_date = selected_iso_date.read().clone();
                    let filtered_history: Vec<CompletedWorkout> = history_snapshot
                        .iter()
                        .filter(|w| match &sel_date {
                            Some(d) => &w.iso_date == d,
                            None => true,
                        })
                        .cloned()
                        .collect();

                    rsx! {
                        h1 { style: "margin: 0 0 12px; font-size: 22px;", "Календарь • {data_snap.profile.name}" }

                        div {
                            style: "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 14px; margin-bottom: 14px;",
                            div {
                                style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 10px;",
                                button {
                                    style: "background: #1e293b; color: #fff; padding: 6px 12px; border-radius: 8px; font-weight: 700;",
                                    onclick: move |_| {
                                        let (y, m) = (*cal_year.read(), *cal_month.read());
                                        if m == 1 {
                                            cal_year.set(y - 1);
                                            cal_month.set(12);
                                        } else {
                                            cal_month.set(m - 1);
                                        }
                                    },
                                    "←"
                                }
                                div {
                                    style: "font-size: 15px; font-weight: 700;",
                                    "{month_name_ru(month)} {year}"
                                }
                                button {
                                    style: "background: #1e293b; color: #fff; padding: 6px 12px; border-radius: 8px; font-weight: 700;",
                                    onclick: move |_| {
                                        let (y, m) = (*cal_year.read(), *cal_month.read());
                                        if m == 12 {
                                            cal_year.set(y + 1);
                                            cal_month.set(1);
                                        } else {
                                            cal_month.set(m + 1);
                                        }
                                    },
                                    "→"
                                }
                            }

                            div {
                                style: "display: grid; grid-template-columns: repeat(7, 1fr); gap: 4px; text-align: center; font-size: 11px; color: #9ca3af; margin-bottom: 6px;",
                                for wd in ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"] {
                                    span { key: "{wd}", "{wd}" }
                                }
                            }

                            div {
                                style: "display: grid; grid-template-columns: repeat(7, 1fr); gap: 4px;",
                                for empty_i in 0..first_wd {
                                    div { key: "empty-{empty_i}" }
                                }
                                for day in 1..=total_days {
                                    {
                                        let iso = format!("{year:04}-{month:02}-{day:02}");
                                        let iso_click = iso.clone();
                                        let has_w = workout_dates.contains(&iso);
                                        let is_sel = sel_date.as_deref() == Some(iso.as_str());
                                        let btn_style = if is_sel {
                                            "height: 34px; border-radius: 8px; background: #3b82f6; color: #fff; font-weight: 800; font-size: 13px;"
                                        } else if has_w {
                                            "height: 34px; border-radius: 8px; background: rgba(34, 197, 94, 0.25); border: 1px solid #22c55e; color: #dcfce7; font-weight: 700; font-size: 13px;"
                                        } else {
                                            "height: 34px; border-radius: 8px; background: #0b0d12; color: #9ca3af; font-size: 13px;"
                                        };

                                        rsx! {
                                            button {
                                                key: "{iso}",
                                                style: "{btn_style}",
                                                onclick: move |_| {
                                                    let cur = selected_iso_date.read().clone();
                                                    if cur.as_deref() == Some(iso_click.as_str()) {
                                                        selected_iso_date.set(None);
                                                    } else {
                                                        selected_iso_date.set(Some(iso_click.clone()));
                                                    }
                                                },
                                                "{day}"
                                            }
                                        }
                                    }
                                }
                            }

                            if let Some(d) = sel_date {
                                div {
                                    style: "margin-top: 10px; display: flex; justify-content: space-between; align-items: center; font-size: 12px; color: #93c5fd;",
                                    span { "Фильтр по дате: {d}" }
                                    button {
                                        style: "background: #1e293b; color: #fff; padding: 4px 10px; border-radius: 8px; font-size: 12px;",
                                        onclick: move |_| selected_iso_date.set(None),
                                        "Показать все"
                                    }
                                }
                            }
                        }

                        if filtered_history.is_empty() {
                            div {
                                style: "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 24px; text-align: center; color: #9ca3af; font-size: 13px;",
                                "Тренировок за выбранный период нет."
                            }
                        }

                        for (h_idx, w) in filtered_history.into_iter().enumerate() {
                            {
                                let w_repeat = w.clone();
                                rsx! {
                                    div {
                                        key: "{w.id}",
                                        style: "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 14px; margin-bottom: 12px;",
                                        div {
                                            style: "display: flex; justify-content: space-between; align-items: flex-start; margin-bottom: 8px;",
                                            div {
                                                div { style: "font-size: 16px; font-weight: 700;", "{w.title}" }
                                                div { style: "font-size: 12px; color: #9ca3af; margin-top: 2px;", "{w.date} • {w.done_sets} подходов • {fmt_num(w.total_volume)} кг" }
                                            }
                                            button {
                                                style: "background: #1e293b; color: #93c5fd; padding: 6px 10px; border-radius: 8px; font-size: 12px; font-weight: 600;",
                                                onclick: move |_| {
                                                    let mut cloned_exs = w_repeat.exercises.clone();
                                                    for ex in &mut cloned_exs {
                                                        ex.show_info = false;
                                                        ex.expanded = false;
                                                        for s in &mut ex.sets {
                                                            s.done = false;
                                                        }
                                                    }
                                                    workout_title.set(w_repeat.title.clone());
                                                    active_exercises.set(cloned_exs);
                                                    status_toast.set(Some("Тренировка загружена для повтора!".into()));
                                                    active_tab.set(Tab::Workout);
                                                },
                                                "Повторить"
                                            }
                                        }

                                        for (ei, ex) in w.exercises.iter().enumerate() {
                                            {
                                                let done_list: Vec<String> = ex
                                                    .sets
                                                    .iter()
                                                    .filter(|s| s.done)
                                                    .map(|s| format!("{}×{}", s.weight, s.reps))
                                                    .collect();
                                                if done_list.is_empty() {
                                                    rsx! {}
                                                } else {
                                                    let joined = done_list.join(", ");
                                                    rsx! {
                                                        div {
                                                            key: "{h_idx}-{ei}",
                                                            style: "font-size: 13px; color: #d1d5db; padding: 3px 0;",
                                                            span { style: "font-weight: 600; color: #fff;", "{ex.name}: " }
                                                            span { "{joined}" }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // =====================================================
            // ВКЛАДКА 5: ПРОФИЛЬ, АККАУНТЫ, GOOGLE SYNC И КАЛЬКУЛЯТОРЫ
            // =====================================================
            if current_tab == Tab::Profile {
                {
                    let prof = data_snap.profile.clone();
                    let accounts_list = data_snap.accounts.clone();
                    let google_accounts_list = data_snap.google_accounts.clone();
                    let can_delete_acc = accounts_list.len() > 1;
                    let bmi_info = calc_bmi(parse_num(&prof.weight_kg), parse_num(&prof.height_cm));
                    let est_1rm = calc_1rm(parse_num(&rm_weight_in.read()), parse_num(&rm_reps_in.read()));
                    let plates = calc_plates(parse_num(&plate_target_in.read()), parse_num(&plate_bar_in.read()));

                    let total_workouts = history_snapshot.len();
                    let all_volume = clean_zero(history_snapshot.iter().map(|w| w.total_volume).sum());
                    let all_sets: usize = history_snapshot.iter().map(|w| w.done_sets).sum();

                    let mut records: HashMap<String, (f64, f64)> = HashMap::new();
                    for w in &history_snapshot {
                        for ex in &w.exercises {
                            for s in ex.sets.iter().filter(|s| s.done) {
                                let wt = clean_zero(parse_num(&s.weight));
                                let rp = clean_zero(parse_num(&s.reps));
                                let rm = calc_1rm(wt, rp);
                                let entry = records.entry(ex.name.clone()).or_insert((0.0, 0.0));
                                if wt > entry.0 {
                                    entry.0 = wt;
                                }
                                if rm > entry.1 {
                                    entry.1 = rm;
                                }
                            }
                        }
                    }
                    let mut sorted_records: Vec<(String, f64, f64)> = records
                        .into_iter()
                        .map(|(k, (w, rm))| (k, clean_zero(w), clean_zero(rm)))
                        .collect();
                    sorted_records.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));

                    let is_busy = *sync_busy.read();
                    let is_linked = !prof.google_email.is_empty();

                    rsx! {
                        h1 { style: "margin: 0 0 12px; font-size: 22px;", "Профиль и аккаунты" }

                        // 1. Мультиаккаунт на одном устройстве
                        div {
                            style: "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 14px; margin-bottom: 14px;",
                            div {
                                style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 10px;",
                                span { style: "font-size: 15px; font-weight: 700;", "Аккаунты на устройстве ({accounts_list.len()})" }
                                span { style: "font-size: 11px; color: #9ca3af;", "Отдельная история и веса" }
                            }

                            for acc in accounts_list {
                                {
                                    let is_cur = acc.id == prof.id;
                                    let acc_id = acc.id;
                                    let acc_name = acc.name.clone();
                                    let acc_name_del = acc.name.clone();
                                    rsx! {
                                        div {
                                            key: "acc-{acc.id}",
                                            style: if is_cur {
                                                "display: flex; justify-content: space-between; align-items: center; gap: 8px; padding: 10px 12px; border-radius: 12px; background: rgba(59, 130, 246, 0.14); border: 1px solid #3b82f6; margin-bottom: 8px;"
                                            } else {
                                                "display: flex; justify-content: space-between; align-items: center; gap: 8px; padding: 10px 12px; border-radius: 12px; background: #0b0d12; border: 1px solid #1e2433; margin-bottom: 8px;"
                                            },
                                            div {
                                                div {
                                                    style: "font-size: 14px; font-weight: 700; display: flex; align-items: center; gap: 6px;",
                                                    span { "{acc.name}" }
                                                    if is_cur {
                                                        span {
                                                            style: "font-size: 10px; background: #1d4ed8; color: #fff; padding: 2px 6px; border-radius: 999px;",
                                                            "Активный"
                                                        }
                                                    }
                                                }
                                                div {
                                                    style: "font-size: 11px; color: #9ca3af; margin-top: 2px;",
                                                    if acc.google_email.is_empty() {
                                                        "Локальный • тренировок: {acc.workouts_count}"
                                                    } else {
                                                        "{acc.google_email} • тренировок: {acc.workouts_count}"
                                                    }
                                                }
                                            }
                                            div {
                                                style: "display: flex; gap: 6px; flex-shrink: 0;",
                                                if !is_cur {
                                                    button {
                                                        style: "background: #1e293b; color: #93c5fd; padding: 6px 10px; border-radius: 8px; font-size: 12px; font-weight: 700;",
                                                        onclick: move |_| {
                                                            switch_active_account(acc_id);
                                                            let fresh = load_all_data();
                                                            let starter = make_starter_exercises(&fresh);
                                                            app_data.set(fresh);
                                                            active_exercises.set(starter);
                                                            workout_title.set("Свободная тренировка".into());
                                                            selected_iso_date.set(None);
                                                            status_toast.set(Some(format!("Переключён аккаунт: {acc_name}")));
                                                        },
                                                        "Выбрать"
                                                    }
                                                }
                                                if can_delete_acc {
                                                    button {
                                                        title: "Удалить профиль",
                                                        style: "background: #2b1418; color: #f87171; padding: 6px 9px; border-radius: 8px; font-size: 12px; font-weight: 700;",
                                                        onclick: move |_| {
                                                            match delete_account(acc_id) {
                                                                Ok(_) => {
                                                                    let fresh = load_all_data();
                                                                    let starter = make_starter_exercises(&fresh);
                                                                    app_data.set(fresh);
                                                                    active_exercises.set(starter);
                                                                    selected_iso_date.set(None);
                                                                    status_toast.set(Some(format!("Аккаунт «{acc_name_del}» удалён.")));
                                                                }
                                                                Err(e) => status_toast.set(Some(e)),
                                                            }
                                                        },
                                                        "×"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            div {
                                style: "display: flex; gap: 8px; margin-top: 8px;",
                                input {
                                    value: "{new_account_name}",
                                    placeholder: "Имя нового профиля...",
                                    oninput: move |evt| new_account_name.set(evt.value()),
                                }
                                button {
                                    style: "padding: 0 14px; border-radius: 10px; background: #3b82f6; color: #fff; font-weight: 700; font-size: 13px; white-space: nowrap;",
                                    onclick: move |_| {
                                        let name = new_account_name.read().trim().to_string();
                                        match create_local_account(&name) {
                                            Ok(_) => {
                                                let fresh = load_all_data();
                                                let starter = make_starter_exercises(&fresh);
                                                app_data.set(fresh);
                                                active_exercises.set(starter);
                                                workout_title.set("Свободная тренировка".into());
                                                selected_iso_date.set(None);
                                                new_account_name.set(String::new());
                                                status_toast.set(Some(format!("Создан и выбран профиль «{name}»!")));
                                            }
                                            Err(e) => status_toast.set(Some(e)),
                                        }
                                    },
                                    "+ Добавить"
                                }
                            }
                        }

                        // 2. База Google-аккаунтов и синхронизация
                        div {
                            style: "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 14px; margin-bottom: 14px;",
                            div {
                                style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 10px;",
                                span { style: "font-size: 15px; font-weight: 700;", "Google-аккаунты и облако" }
                                span {
                                    style: if is_linked {
                                        "font-size: 11px; background: #14532d; color: #86efac; padding: 3px 8px; border-radius: 999px; font-weight: 700;"
                                    } else {
                                        "font-size: 11px; background: #1e293b; color: #9ca3af; padding: 3px 8px; border-radius: 999px; font-weight: 600;"
                                    },
                                    if is_linked { "Подключён" } else { "Локально" }
                                }
                            }

                            if is_linked {
                                div {
                                    style: "background: #0b0d12; border-radius: 10px; padding: 10px 12px; margin-bottom: 10px; font-size: 13px;",
                                    div { style: "font-weight: 700; color: #fff;", "{prof.google_email}" }
                                    div {
                                        style: "font-size: 11px; color: #9ca3af; margin-top: 2px;",
                                        if prof.last_sync_at.is_empty() {
                                            "Синхронизация ещё не выполнялась (Google Drive appDataFolder)"
                                        } else {
                                            "Последняя синхронизация: {prof.last_sync_at}"
                                        }
                                    }
                                }
                            }

                            div {
                                style: "display: flex; flex-direction: column; gap: 8px; margin-bottom: 10px;",
                                input {
                                    value: "{data_snap.google_client_id}",
                                    placeholder: "Google OAuth Client ID...",
                                    oninput: move |evt| {
                                        let (cid, csec) = {
                                            let mut st = app_data.write();
                                            st.google_client_id = evt.value();
                                            (st.google_client_id.clone(), st.google_client_secret.clone())
                                        };
                                        save_google_oauth_config(&cid, &csec);
                                    }
                                }
                                input {
                                    r#type: "password",
                                    value: "{data_snap.google_client_secret}",
                                    placeholder: "Google OAuth Client Secret...",
                                    oninput: move |evt| {
                                        let (cid, csec) = {
                                            let mut st = app_data.write();
                                            st.google_client_secret = evt.value();
                                            (st.google_client_id.clone(), st.google_client_secret.clone())
                                        };
                                        save_google_oauth_config(&cid, &csec);
                                    }
                                }
                            }

                            div {
                                style: "display: grid; grid-template-columns: 1fr 1fr; gap: 8px; margin-bottom: 10px;",
                                button {
                                    disabled: is_busy,
                                    style: "padding: 10px; border-radius: 10px; background: #2563eb; color: #fff; font-weight: 700; font-size: 12px;",
                                    onclick: move |_| {
                                        let (cid, csec) = {
                                            let st = app_data.read();
                                            (st.google_client_id.clone(), st.google_client_secret.clone())
                                        };
                                        sync_busy.set(true);
                                        status_toast.set(Some("Открываю вход Google в браузере...".into()));
                                        spawn(async move {
                                            match start_google_auth(cid, csec).await {
                                                Ok(res) => {
                                                    match upsert_google_account(&res.sub, &res.email, &res.name, &res.refresh_token, true) {
                                                        Ok(_) => {
                                                            let fresh = load_all_data();
                                                            app_data.set(fresh);
                                                            status_toast.set(Some(format!("Google-аккаунт {} подключён!", res.email)));
                                                        }
                                                        Err(e) => status_toast.set(Some(e)),
                                                    }
                                                }
                                                Err(e) => status_toast.set(Some(e)),
                                            }
                                            sync_busy.set(false);
                                        });
                                    },
                                    if is_busy { "Ожидание..." } else if is_linked { "Обновить Google" } else { "Привязать Google" }
                                }

                                button {
                                    disabled: is_busy,
                                    style: "padding: 10px; border-radius: 10px; background: #1e293b; color: #93c5fd; font-weight: 700; font-size: 12px;",
                                    onclick: move |_| {
                                        let (cid, csec) = {
                                            let st = app_data.read();
                                            (st.google_client_id.clone(), st.google_client_secret.clone())
                                        };
                                        sync_busy.set(true);
                                        status_toast.set(Some("Открываю вход для нового Google-аккаунта...".into()));
                                        spawn(async move {
                                            match start_google_auth(cid, csec).await {
                                                Ok(res) => {
                                                    match upsert_google_account(&res.sub, &res.email, &res.name, &res.refresh_token, false) {
                                                        Ok(_) => {
                                                            let fresh = load_all_data();
                                                            let starter = make_starter_exercises(&fresh);
                                                            app_data.set(fresh);
                                                            active_exercises.set(starter);
                                                            selected_iso_date.set(None);
                                                            status_toast.set(Some(format!("Выполнен вход в Google-аккаунт: {}", res.email)));
                                                        }
                                                        Err(e) => status_toast.set(Some(e)),
                                                    }
                                                }
                                                Err(e) => status_toast.set(Some(e)),
                                            }
                                            sync_busy.set(false);
                                        });
                                    },
                                    "+ Другой Google"
                                }

                                button {
                                    disabled: is_busy || !is_linked,
                                    style: "padding: 9px; border-radius: 10px; background: #1e293b; color: #93c5fd; font-weight: 700; font-size: 12px;",
                                    onclick: move |_| {
                                        let (uid, cid, csec, rtok) = {
                                            let st = app_data.read();
                                            (
                                                st.profile.id,
                                                st.google_client_id.clone(),
                                                st.google_client_secret.clone(),
                                                st.profile.google_refresh_token.clone(),
                                            )
                                        };
                                        sync_busy.set(true);
                                        spawn(async move {
                                            match upload_user_to_google(uid, cid, csec, rtok).await {
                                                Ok(_) => {
                                                    app_data.set(load_all_data());
                                                    status_toast.set(Some("Данные профиля выгружены в Google Облако!".into()));
                                                }
                                                Err(e) => status_toast.set(Some(e)),
                                            }
                                            sync_busy.set(false);
                                        });
                                    },
                                    "↑ Выгрузить в облако"
                                }

                                button {
                                    disabled: is_busy || !is_linked,
                                    style: "padding: 9px; border-radius: 10px; background: #1e293b; color: #86efac; font-weight: 700; font-size: 12px;",
                                    onclick: move |_| {
                                        let (uid, cid, csec, rtok) = {
                                            let st = app_data.read();
                                            (
                                                st.profile.id,
                                                st.google_client_id.clone(),
                                                st.google_client_secret.clone(),
                                                st.profile.google_refresh_token.clone(),
                                            )
                                        };
                                        sync_busy.set(true);
                                        spawn(async move {
                                            match download_user_from_google(uid, cid, csec, rtok).await {
                                                Ok(added) => {
                                                    app_data.set(load_all_data());
                                                    status_toast.set(Some(format!(
                                                        "Синхронизация завершена! Загружено новых тренировок: {added}."
                                                    )));
                                                }
                                                Err(e) => status_toast.set(Some(e)),
                                            }
                                            sync_busy.set(false);
                                        });
                                    },
                                    "↓ Загрузить из облака"
                                }
                            }

                            if !google_accounts_list.is_empty() {
                                div {
                                    style: "border-top: 1px solid #232a3a; padding-top: 10px; margin-top: 4px;",
                                    div {
                                        style: "font-size: 12px; font-weight: 700; color: #9ca3af; margin-bottom: 6px;",
                                        "База подключённых Google-аккаунтов ({google_accounts_list.len()})"
                                    }
                                    for ga in google_accounts_list {
                                        {
                                            let ga_uid = ga.user_id;
                                            let ga_email = ga.email.clone();
                                            let is_cur_ga = ga.user_id == prof.id;
                                            rsx! {
                                                div {
                                                    key: "ga-{ga.google_sub}",
                                                    style: "display: flex; justify-content: space-between; align-items: center; gap: 8px; padding: 7px 10px; border-radius: 10px; background: #0b0d12; margin-bottom: 6px; font-size: 12px;",
                                                    div {
                                                        div { style: "font-weight: 700; color: #fff;", "{ga.email}" }
                                                        div {
                                                            style: "font-size: 11px; color: #9ca3af;",
                                                            if ga.last_sync_at.is_empty() {
                                                                "{ga.display_name} • без синхронизации"
                                                            } else {
                                                                "{ga.display_name} • синк: {ga.last_sync_at}"
                                                            }
                                                        }
                                                    }
                                                    if !is_cur_ga {
                                                        button {
                                                            style: "background: #1e293b; color: #93c5fd; padding: 5px 9px; border-radius: 8px; font-size: 11px; font-weight: 700;",
                                                            onclick: move |_| {
                                                                switch_active_account(ga_uid);
                                                                let fresh = load_all_data();
                                                                let starter = make_starter_exercises(&fresh);
                                                                app_data.set(fresh);
                                                                active_exercises.set(starter);
                                                                selected_iso_date.set(None);
                                                                status_toast.set(Some(format!("Выбран Google-аккаунт: {ga_email}")));
                                                            },
                                                            "Войти"
                                                        }
                                                    } else {
                                                        span { style: "color: #86efac; font-weight: 700; font-size: 11px;", "Активен" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        // 3. Уведомления таймера
                        div {
                            style: "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 14px; margin-bottom: 14px;",
                            div {
                                style: "display: flex; justify-content: space-between; align-items: center; gap: 8px;",
                                div {
                                    div { style: "font-size: 14px; font-weight: 700;", "Уведомления таймера отдыха" }
                                    div { style: "font-size: 11px; color: #9ca3af; margin-top: 2px;", "Звук, вибрация и системное уведомление о начале подхода" }
                                }
                                button {
                                    style: if prof.notify_timer {
                                        "padding: 7px 12px; border-radius: 10px; background: #22c55e; color: #052e16; font-weight: 800; font-size: 12px;"
                                    } else {
                                        "padding: 7px 12px; border-radius: 10px; background: #1e2433; color: #9ca3af; font-weight: 700; font-size: 12px;"
                                    },
                                    onclick: move |_| {
                                        let updated = {
                                            let mut st = app_data.write();
                                            st.profile.notify_timer = !st.profile.notify_timer;
                                            st.profile.clone()
                                        };
                                        save_profile(&updated);
                                        if updated.notify_timer {
                                            request_notification_permission();
                                        }
                                    },
                                    if prof.notify_timer { "Вкл" } else { "Выкл" }
                                }
                            }
                            button {
                                style: "width: 100%; margin-top: 10px; padding: 8px; border-radius: 10px; background: #1e293b; color: #93c5fd; font-weight: 600; font-size: 12px;",
                                onclick: move |_| {
                                    request_notification_permission();
                                    trigger_timer_notification(
                                        "Fit Journal — Проверка",
                                        "Уведомления о начале подхода работают!",
                                    );
                                    status_toast.set(Some("🔔 Тестовое уведомление отправлено!".into()));
                                },
                                "🔔 Разрешить и проверить уведомление"
                            }
                        }

                        // 4. Общая статистика
                        div {
                            style: "display: grid; grid-template-columns: 1fr 1fr 1fr; gap: 8px; margin-bottom: 14px;",
                            div {
                                style: "background: #141821; border: 1px solid #232a3a; border-radius: 14px; padding: 12px; text-align: center;",
                                div { style: "font-size: 11px; color: #9ca3af;", "Тренировок" }
                                div { style: "font-size: 20px; font-weight: 800; margin-top: 4px;", "{total_workouts}" }
                            }
                            div {
                                style: "background: #141821; border: 1px solid #232a3a; border-radius: 14px; padding: 12px; text-align: center;",
                                div { style: "font-size: 11px; color: #9ca3af;", "Подходов" }
                                div { style: "font-size: 20px; font-weight: 800; margin-top: 4px; color: #60a5fa;", "{all_sets}" }
                            }
                            div {
                                style: "background: #141821; border: 1px solid #232a3a; border-radius: 14px; padding: 12px; text-align: center;",
                                div { style: "font-size: 11px; color: #9ca3af;", "Тоннаж" }
                                div { style: "font-size: 18px; font-weight: 800; margin-top: 4px; color: #22c55e;", "{clean_zero(all_volume / 1000.0):.1} т" }
                            }
                        }

                        // 5. Параметры тела и ИМТ
                        div {
                            style: "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 14px; margin-bottom: 14px;",
                            div {
                                style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 10px;",
                                span { style: "font-size: 15px; font-weight: 700;", "Параметры тела и ИМТ" }
                                if let Some((bmi, label, col)) = bmi_info {
                                    span {
                                        style: "font-size: 12px; font-weight: 700; color: {col};",
                                        "ИМТ: {bmi:.1} ({label})"
                                    }
                                }
                            }

                            div {
                                style: "display: grid; grid-template-columns: 1fr 1fr; gap: 8px; margin-bottom: 8px;",
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Имя" }
                                    input {
                                        value: "{prof.name}",
                                        oninput: move |evt| {
                                            let p = {
                                                let mut st = app_data.write();
                                                st.profile.name = evt.value();
                                                st.profile.clone()
                                            };
                                            save_profile(&p);
                                        }
                                    }
                                }
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Отдых по умолч. (сек)" }
                                    input {
                                        value: "{prof.default_rest_sec}",
                                        oninput: move |evt| {
                                            if let Ok(sec) = evt.value().trim().parse::<u32>() {
                                                let p = {
                                                    let mut st = app_data.write();
                                                    st.profile.default_rest_sec = sec.clamp(15, 600);
                                                    st.profile.clone()
                                                };
                                                save_profile(&p);
                                            }
                                        }
                                    }
                                }
                            }

                            div {
                                style: "display: grid; grid-template-columns: 1fr 1fr 1fr; gap: 8px;",
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Рост (см)" }
                                    input {
                                        value: "{prof.height_cm}",
                                        oninput: move |evt| {
                                            let p = {
                                                let mut st = app_data.write();
                                                st.profile.height_cm = evt.value();
                                                st.profile.clone()
                                            };
                                            save_profile(&p);
                                        }
                                    }
                                }
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Вес (кг)" }
                                    input {
                                        value: "{prof.weight_kg}",
                                        oninput: move |evt| {
                                            let p = {
                                                let mut st = app_data.write();
                                                st.profile.weight_kg = evt.value();
                                                st.profile.clone()
                                            };
                                            save_profile(&p);
                                        }
                                    }
                                }
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Грудь (см)" }
                                    input {
                                        value: "{prof.chest_cm}",
                                        placeholder: "—",
                                        oninput: move |evt| {
                                            let p = {
                                                let mut st = app_data.write();
                                                st.profile.chest_cm = evt.value();
                                                st.profile.clone()
                                            };
                                            save_profile(&p);
                                        }
                                    }
                                }
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Талия (см)" }
                                    input {
                                        value: "{prof.waist_cm}",
                                        placeholder: "—",
                                        oninput: move |evt| {
                                            let p = {
                                                let mut st = app_data.write();
                                                st.profile.waist_cm = evt.value();
                                                st.profile.clone()
                                            };
                                            save_profile(&p);
                                        }
                                    }
                                }
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Бицепс (см)" }
                                    input {
                                        value: "{prof.biceps_cm}",
                                        placeholder: "—",
                                        oninput: move |evt| {
                                            let p = {
                                                let mut st = app_data.write();
                                                st.profile.biceps_cm = evt.value();
                                                st.profile.clone()
                                            };
                                            save_profile(&p);
                                        }
                                    }
                                }
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Бедро (см)" }
                                    input {
                                        value: "{prof.thigh_cm}",
                                        placeholder: "—",
                                        oninput: move |evt| {
                                            let p = {
                                                let mut st = app_data.write();
                                                st.profile.thigh_cm = evt.value();
                                                st.profile.clone()
                                            };
                                            save_profile(&p);
                                        }
                                    }
                                }
                            }
                        }

                        // 6. Калькулятор 1ПМ
                        div {
                            style: "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 14px; margin-bottom: 14px;",
                            div { style: "font-size: 15px; font-weight: 700; margin-bottom: 10px;", "Калькулятор 1ПМ (разовый максимум)" }
                            div {
                                style: "display: grid; grid-template-columns: 1fr 1fr; gap: 8px; margin-bottom: 10px;",
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Рабочий вес (кг)" }
                                    input {
                                        value: "{rm_weight_in}",
                                        oninput: move |evt| rm_weight_in.set(evt.value()),
                                    }
                                }
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Повторения" }
                                    input {
                                        value: "{rm_reps_in}",
                                        oninput: move |evt| rm_reps_in.set(evt.value()),
                                    }
                                }
                            }
                            div {
                                style: "background: #0b0d12; border-radius: 10px; padding: 10px 12px; display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px;",
                                span { style: "font-size: 13px; color: #9ca3af;", "Расчётный 1ПМ:" }
                                span { style: "font-size: 18px; font-weight: 800; color: #f59e0b;", "{fmt_num(est_1rm)} кг" }
                            }
                            div {
                                style: "display: grid; grid-template-columns: repeat(4, 1fr); gap: 6px; text-align: center; font-size: 12px;",
                                for pct in [90, 80, 70, 60] {
                                    {
                                        let w_pct = clean_zero(est_1rm * (pct as f64) / 100.0);
                                        rsx! {
                                            div {
                                                key: "{pct}",
                                                style: "background: #0b0d12; border-radius: 8px; padding: 6px;",
                                                div { style: "color: #9ca3af; font-size: 11px;", "{pct}%" }
                                                div { style: "font-weight: 700; margin-top: 2px;", "{fmt_num(w_pct)}" }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        // 7. Калькулятор блинов
                        div {
                            style: "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 14px; margin-bottom: 14px;",
                            div { style: "font-size: 15px; font-weight: 700; margin-bottom: 10px;", "Калькулятор блинов (на каждую сторону)" }
                            div {
                                style: "display: grid; grid-template-columns: 1fr 1fr; gap: 8px; margin-bottom: 10px;",
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Целевой вес (кг)" }
                                    input {
                                        value: "{plate_target_in}",
                                        oninput: move |evt| plate_target_in.set(evt.value()),
                                    }
                                }
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Вес грифа (кг)" }
                                    input {
                                        value: "{plate_bar_in}",
                                        oninput: move |evt| plate_bar_in.set(evt.value()),
                                    }
                                }
                            }
                            if plates.is_empty() {
                                div { style: "font-size: 13px; color: #9ca3af;", "Блины не требуются (достаточно пустого грифа)." }
                            } else {
                                div {
                                    style: "display: flex; flex-wrap: wrap; gap: 6px;",
                                    for (p, cnt) in plates {
                                        span {
                                            key: "{p}",
                                            style: "background: #1e293b; border: 1px solid #3b82f6; color: #dbeafe; padding: 6px 10px; border-radius: 10px; font-size: 13px; font-weight: 700;",
                                            "{fmt_num(p)} кг × {cnt}"
                                        }
                                    }
                                }
                            }
                        }

                        // 8. Личные рекорды (PR)
                        div {
                            style: "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 14px;",
                            div { style: "font-size: 15px; font-weight: 700; margin-bottom: 10px;", "Личные рекорды (PR)" }
                            if sorted_records.is_empty() {
                                div { style: "font-size: 13px; color: #9ca3af;", "Сохраните первую тренировку, чтобы увидеть рекорды по упражнениям." }
                            } else {
                                for (name, max_w, best_rm) in sorted_records {
                                    div {
                                        key: "{name}",
                                        style: "display: flex; justify-content: space-between; align-items: center; padding: 9px 0; border-bottom: 1px solid #1f2533; font-size: 13px;",
                                        span { style: "font-weight: 600;", "{name}" }
                                        span {
                                            style: "color: #f59e0b; font-weight: 700; white-space: nowrap;",
                                            "Макс: {fmt_num(max_w)} кг • 1ПМ: {fmt_num(best_rm)} кг"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // =====================================================
        // НИЖНЯЯ НАВИГАЦИЯ
        // =====================================================
        div {
            style: "position: fixed; bottom: 0; left: 0; right: 0; background: #11151e; border-top: 1px solid #232a3a; padding: 8px 6px; display: flex; justify-content: center;",
            div {
                style: "max-width: 500px; width: 100%; display: grid; grid-template-columns: repeat(5, 1fr); gap: 4px;",
                for (tab, label) in [
                    (Tab::Workout, "Зал"),
                    (Tab::Plans, "Планы"),
                    (Tab::Catalog, "Каталог"),
                    (Tab::History, "Календарь"),
                    (Tab::Profile, "Профиль"),
                ] {
                    button {
                        key: "{label}",
                        style: if current_tab == tab {
                            "padding: 10px 4px; border-radius: 10px; background: #1d4ed8; color: #fff; font-size: 12px; font-weight: 700;"
                        } else {
                            "padding: 10px 4px; border-radius: 10px; background: transparent; color: #9ca3af; font-size: 12px; font-weight: 600;"
                        },
                        onclick: move |_| active_tab.set(tab),
                        "{label}"
                    }
                }
            }
        }
    }
}