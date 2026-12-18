mod data;
mod db;
mod google_sync;

use chrono::{Datelike, Local, NaiveDate};
use data::{workout_plans, ExerciseInfo, WorkoutPlan};
use db::{
    add_custom_exercise, clean_zero, fmt_num, load_all_data, parse_num, save_completed_workout,
    save_profile, toggle_favorite, ActiveExercise, CompletedWorkout, SetType, WorkoutSet,
};
use dioxus::prelude::*;
use google_sync::{download_db_from_google, open_url, start_google_auth, upload_db_to_google};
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

fn last_performance(history: &[CompletedWorkout], ex_name: &str) -> Option<(String, String)> {
    for w in history {
        for ex in &w.exercises {
            if ex.name == ex_name {
                if let Some(best) = ex
                    .sets
                    .iter()
                    .filter(|s| s.done)
                    .max_by(|a, b| {
                        parse_num(&a.weight)
                            .partial_cmp(&parse_num(&b.weight))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                {
                    return Some((best.weight.clone(), best.reps.clone()));
                }
            }
        }
    }
    None
}

fn format_timer(sec: u32) -> String {
    format!("{:02}:{:02}", sec / 60, sec % 60)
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
    let mut active_exercises = use_signal(|| -> Vec<ActiveExercise> {
        let initial = load_all_data();
        if let Some(first) = initial.catalog.first() {
            vec![ActiveExercise {
                name: first.info.name.clone(),
                muscle_group: first.info.muscle_group.clone(),
                description: first.info.description.clone(),
                video_url: first.info.video_url.clone(),
                show_info: false,
                sets: vec![
                    WorkoutSet {
                        weight: "60".into(),
                        reps: "10".into(),
                        rpe: "7".into(),
                        set_type: SetType::Working,
                        done: false,
                    },
                    WorkoutSet {
                        weight: "70".into(),
                        reps: "8".into(),
                        rpe: "8".into(),
                        set_type: SetType::Working,
                        done: false,
                    },
                ],
            }]
        } else {
            Vec::new()
        }
    });

    // Таймер и уведомления
    let mut timer_seconds = use_signal(|| 0u32);
    let mut timer_running = use_signal(|| false);
    let mut status_toast = use_signal(|| Option::<String>::None);
    let mut sync_busy = use_signal(|| false);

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

    // Калькуляторы
    let mut rm_weight_in = use_signal(|| "80".to_string());
    let mut rm_reps_in = use_signal(|| "8".to_string());
    let mut plate_target_in = use_signal(|| "85".to_string());
    let mut plate_bar_in = use_signal(|| "20".to_string());

    // Фоновый тик таймера
    use_future(move || async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if *timer_running.read() {
                let current = *timer_seconds.read();
                if current > 1 {
                    timer_seconds.set(current - 1);
                } else {
                    timer_seconds.set(0);
                    timer_running.set(false);
                }
            }
        }
    });

    let data_snap = app_data.read().clone();
    let history_snapshot = data_snap.history.clone();
    let exercises_snapshot = active_exercises.read().clone();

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

            // Уведомление
            if let Some(msg) = status_toast.read().clone() {
                div {
                    style: "background: #14532d; border: 1px solid #22c55e; color: #dcfce7; padding: 10px 14px; border-radius: 12px; margin-bottom: 12px; font-size: 13px; display: flex; justify-content: space-between; align-items: center;",
                    span { "{msg}" }
                    button {
                        style: "background: transparent; color: #dcfce7; font-weight: 700;",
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
                        div { style: "font-size: 11px; color: #93c5fd; font-weight: 600;", "ОТДЫХ" }
                        div { style: "font-size: 22px; font-weight: 800; font-variant-numeric: tabular-nums;", "{format_timer(rest_sec_now)}" }
                    }
                    div {
                        style: "display: flex; gap: 6px;",
                        button {
                            style: "background: #334155; color: #fff; padding: 7px 10px; border-radius: 8px; font-size: 12px; font-weight: 600;",
                            onclick: move |_| {
                                let cur = *timer_seconds.read();
                                timer_seconds.set(cur.saturating_sub(15));
                            },
                            "-15с"
                        }
                        button {
                            style: "background: #334155; color: #fff; padding: 7px 10px; border-radius: 8px; font-size: 12px; font-weight: 600;",
                            onclick: move |_| {
                                let cur = *timer_seconds.read();
                                timer_seconds.set(cur + 15);
                            },
                            "+15с"
                        }
                        button {
                            style: "background: #3b82f6; color: #fff; padding: 7px 10px; border-radius: 8px; font-size: 12px; font-weight: 600;",
                            onclick: move |_| {
                                let r = *timer_running.read();
                                timer_running.set(!r);
                            },
                            if rest_active { "Пауза" } else { "Старт" }
                        }
                        button {
                            style: "background: #475569; color: #fff; padding: 7px 10px; border-radius: 8px; font-size: 12px;",
                            onclick: move |_| {
                                timer_running.set(false);
                                timer_seconds.set(0);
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
                        style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px;",
                        span {
                            style: "font-size: 11px; color: #3b82f6; font-weight: 700; text-transform: uppercase; letter-spacing: 0.06em;",
                            "Fit Journal Pro+ • SQLite"
                        }
                        button {
                            style: "background: #1e293b; color: #93c5fd; font-size: 12px; padding: 5px 10px; border-radius: 8px; font-weight: 600;",
                            onclick: move |_| {
                                let def = app_data.read().profile.default_rest_sec;
                                timer_seconds.set(def);
                                timer_running.set(true);
                            },
                            "⏱ Таймер {data_snap.profile.default_rest_sec}с"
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
                        let prev = last_performance(&history_snapshot, &ex.name);
                        let best_1rm = clean_zero(
                            ex.sets
                                .iter()
                                .filter(|s| s.done)
                                .map(|s| calc_1rm(parse_num(&s.weight), parse_num(&s.reps)))
                                .fold(0.0, f64::max),
                        );
                        let video_url = ex.video_url.clone();

                        rsx! {
                            div {
                                key: "{ex_idx}",
                                style: "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 14px; margin-bottom: 12px;",

                                div {
                                    style: "display: flex; justify-content: space-between; align-items: flex-start; gap: 8px; margin-bottom: 10px;",
                                    div {
                                        div { style: "font-size: 16px; font-weight: 700;", "{ex.name}" }
                                        div {
                                            style: "display: flex; gap: 8px; align-items: center; margin-top: 4px; flex-wrap: wrap;",
                                            span {
                                                style: "font-size: 11px; background: #1e293b; color: #93c5fd; padding: 2px 8px; border-radius: 999px;",
                                                "{ex.muscle_group}"
                                            }
                                            if let Some((pw, pr)) = prev {
                                                span {
                                                    style: "font-size: 11px; color: #9ca3af;",
                                                    "Прошлый раз: {pw} кг × {pr}"
                                                }
                                            }
                                            if best_1rm > 0.0 {
                                                span {
                                                    style: "font-size: 11px; color: #f59e0b; font-weight: 600;",
                                                    "1ПМ ~ {fmt_num(best_1rm)} кг"
                                                }
                                            }
                                        }
                                    }
                                    div {
                                        style: "display: flex; gap: 4px;",
                                        button {
                                            style: "background: #1e293b; color: #93c5fd; border-radius: 8px; padding: 4px 8px; font-size: 12px; font-weight: 600;",
                                            onclick: move |_| {
                                                let cur = active_exercises.read()[ex_idx].show_info;
                                                active_exercises.write()[ex_idx].show_info = !cur;
                                            },
                                            "Техника"
                                        }
                                        button {
                                            style: "background: transparent; color: #6b7280; font-size: 18px; padding: 0 6px;",
                                            onclick: move |_| {
                                                active_exercises.write().remove(ex_idx);
                                            },
                                            "×"
                                        }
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
                                                            let def = app_data.read().profile.default_rest_sec;
                                                            timer_seconds.set(def);
                                                            timer_running.set(true);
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
                                                weight: "20".into(),
                                                reps: "10".into(),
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
                                    status_toast.set(Some("Тренировка сохранена в базу данных SQLite!".into()));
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
            // ВКЛАДКА 2: ГОТОВЫЕ ПЛАНЫ
            // =====================================================
            if current_tab == Tab::Plans {
                h1 { style: "margin: 0 0 6px; font-size: 22px;", "Готовые планы" }
                p { style: "margin: 0 0 16px; font-size: 13px; color: #9ca3af;", "Выберите программу — упражнения и ваши прошлые рабочие веса подставятся автоматически." }

                for (p_idx, plan) in workout_plans().into_iter().enumerate() {
                    {
                        let plan_clone: WorkoutPlan = plan.clone();
                        let catalog_clone = data_snap.catalog.clone();
                        let hist_clone = history_snapshot.clone();
                        rsx! {
                            div {
                                key: "{p_idx}",
                                style: "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 16px; margin-bottom: 12px;",
                                div { style: "font-size: 16px; font-weight: 700; margin-bottom: 4px;", "{plan.title}" }
                                div { style: "font-size: 12px; color: #60a5fa; margin-bottom: 10px;", "{plan.subtitle}" }

                                div {
                                    style: "display: flex; flex-direction: column; gap: 4px; margin-bottom: 12px; font-size: 13px; color: #d1d5db;",
                                    for (i, pe) in plan.exercises.iter().enumerate() {
                                        div {
                                            key: "{i}",
                                            "• {pe.name} — {pe.sets} × {pe.reps}"
                                        }
                                    }
                                }

                                button {
                                    style: "width: 100%; padding: 11px; border-radius: 10px; background: #3b82f6; color: #fff; font-weight: 700; font-size: 14px;",
                                    onclick: move |_| {
                                        let mut built = Vec::new();
                                        for pe in &plan_clone.exercises {
                                            let info = catalog_clone.iter().find(|c| c.info.name == pe.name);
                                            let prev = last_performance(&hist_clone, pe.name);
                                            let weight = prev.as_ref().map(|(w, _)| w.clone()).unwrap_or_else(|| pe.default_weight.to_string());
                                            let reps = prev.as_ref().map(|(_, r)| r.clone()).unwrap_or_else(|| pe.reps.to_string());

                                            let sets = (0..pe.sets)
                                                .map(|_| WorkoutSet {
                                                    weight: weight.clone(),
                                                    reps: reps.clone(),
                                                    rpe: "8".into(),
                                                    set_type: SetType::Working,
                                                    done: false,
                                                })
                                                .collect();

                                            built.push(ActiveExercise {
                                                name: pe.name.to_string(),
                                                muscle_group: info.map(|i| i.info.muscle_group.clone()).unwrap_or_else(|| "Общее".into()),
                                                description: info.map(|i| i.info.description.clone()).unwrap_or_default(),
                                                video_url: info.map(|i| i.info.video_url.clone()).unwrap_or_default(),
                                                sets,
                                                show_info: false,
                                            });
                                        }
                                        workout_title.set(plan_clone.title.to_string());
                                        active_exercises.set(built);
                                        status_toast.set(Some(format!("План «{}» загружен!", plan_clone.title)));
                                        active_tab.set(Tab::Workout);
                                    },
                                    "Начать этот план"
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
                        let hist_clone = history_snapshot.clone();

                        rsx! {
                            div {
                                key: "{idx}",
                                style: "background: #141821; border: 1px solid #232a3a; border-radius: 14px; padding: 13px; margin-bottom: 10px;",

                                div {
                                    style: "display: flex; justify-content: space-between; align-items: center; gap: 8px;",
                                    div {
                                        div { style: "font-size: 15px; font-weight: 700;", "{item.info.name}" }
                                        div { style: "font-size: 12px; color: #9ca3af; margin-top: 2px;", "{item.info.muscle_group} • {item.info.equipment}" }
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
                                                let prev = last_performance(&hist_clone, &item_for_add.name);
                                                let w = prev.as_ref().map(|(w, _)| w.clone()).unwrap_or_else(|| "20".into());
                                                let r = prev.as_ref().map(|(_, r)| r.clone()).unwrap_or_else(|| "10".into());
                                                active_exercises.write().push(ActiveExercise {
                                                    name: item_for_add.name.clone(),
                                                    muscle_group: item_for_add.muscle_group.clone(),
                                                    description: item_for_add.description.clone(),
                                                    video_url: item_for_add.video_url.clone(),
                                                    show_info: false,
                                                    sets: vec![
                                                        WorkoutSet { weight: w.clone(), reps: r.clone(), rpe: "8".into(), set_type: SetType::Working, done: false },
                                                        WorkoutSet { weight: w.clone(), reps: r.clone(), rpe: "8".into(), set_type: SetType::Working, done: false },
                                                        WorkoutSet { weight: w, reps: r, rpe: "8".into(), set_type: SetType::Working, done: false },
                                                    ],
                                                });
                                                status_toast.set(Some(format!("«{}» добавлено в тренировку", item_for_add.name)));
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
                        h1 { style: "margin: 0 0 12px; font-size: 22px;", "Календарь и история" }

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
            // ВКЛАДКА 5: ПРОФИЛЬ, GOOGLE-АККАУНТ И КАЛЬКУЛЯТОРЫ
            // =====================================================
            if current_tab == Tab::Profile {
                {
                    let prof = data_snap.profile.clone();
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
                        h1 { style: "margin: 0 0 12px; font-size: 22px;", "Профиль и облако" }

                        // Блок Google-аккаунта и облачной синхронизации SQLite
                        div {
                            style: "background: #141821; border: 1px solid #232a3a; border-radius: 16px; padding: 14px; margin-bottom: 14px;",
                            div {
                                style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 10px;",
                                span { style: "font-size: 15px; font-weight: 700;", "Google-аккаунт и SQLite" }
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
                                    div { style: "font-size: 11px; color: #9ca3af; margin-top: 2px;", "База fit_journal.db привязана к аккаунту (Google Drive appDataFolder)" }
                                }
                            }

                            div {
                                style: "display: flex; flex-direction: column; gap: 8px; margin-bottom: 10px;",
                                input {
                                    value: "{prof.google_client_id}",
                                    placeholder: "Google OAuth Client ID...",
                                    oninput: move |evt| {
                                        let mut st = app_data.write();
                                        st.profile.google_client_id = evt.value();
                                        save_profile(&st.profile);
                                    }
                                }
                                input {
                                    r#type: "password",
                                    value: "{prof.google_client_secret}",
                                    placeholder: "Google OAuth Client Secret...",
                                    oninput: move |evt| {
                                        let mut st = app_data.write();
                                        st.profile.google_client_secret = evt.value();
                                        save_profile(&st.profile);
                                    }
                                }
                            }

                            div {
                                style: "display: grid; grid-template-columns: 1fr 1fr; gap: 8px;",
                                button {
                                    disabled: is_busy,
                                    style: "grid-column: span 2; padding: 10px; border-radius: 10px; background: #2563eb; color: #fff; font-weight: 700; font-size: 13px;",
                                    onclick: move |_| {
                                        let cid = app_data.read().profile.google_client_id.clone();
                                        let csec = app_data.read().profile.google_client_secret.clone();
                                        sync_busy.set(true);
                                        status_toast.set(Some("Открываю вход Google в браузере...".into()));
                                        spawn(async move {
                                            match start_google_auth(cid, csec).await {
                                                Ok(res) => {
                                                    {
                                                        let mut st = app_data.write();
                                                        st.profile.google_sub = res.sub;
                                                        st.profile.google_email = res.email.clone();
                                                        if !res.name.is_empty() {
                                                            st.profile.name = res.name;
                                                        }
                                                        if !res.refresh_token.is_empty() {
                                                            st.profile.google_refresh_token = res.refresh_token;
                                                        }
                                                        save_profile(&st.profile);
                                                    }
                                                    status_toast.set(Some(format!("Подключён аккаунт: {}", res.email)));
                                                }
                                                Err(e) => status_toast.set(Some(e)),
                                            }
                                            sync_busy.set(false);
                                        });
                                    },
                                    if is_busy { "Выполняется..." } else { "Войти через Google" }
                                }

                                button {
                                    disabled: is_busy || !is_linked,
                                    style: "padding: 9px; border-radius: 10px; background: #1e293b; color: #93c5fd; font-weight: 700; font-size: 12px;",
                                    onclick: move |_| {
                                        let p = app_data.read().profile.clone();
                                        sync_busy.set(true);
                                        spawn(async move {
                                            match upload_db_to_google(p.google_client_id, p.google_client_secret, p.google_refresh_token).await {
                                                Ok(_) => status_toast.set(Some("База fit_journal.db выгружена в Google Облако!".into())),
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
                                        let p = app_data.read().profile.clone();
                                        sync_busy.set(true);
                                        spawn(async move {
                                            match download_db_from_google(p.google_client_id, p.google_client_secret, p.google_refresh_token).await {
                                                Ok(_) => {
                                                    app_data.set(load_all_data());
                                                    status_toast.set(Some("База данных успешно загружена из Google Облака!".into()));
                                                }
                                                Err(e) => status_toast.set(Some(e)),
                                            }
                                            sync_busy.set(false);
                                        });
                                    },
                                    "↓ Загрузить из облака"
                                }
                            }
                        }

                        // Общая статистика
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

                        // Параметры тела и ИМТ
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
                                            let mut st = app_data.write();
                                            st.profile.name = evt.value();
                                            save_profile(&st.profile);
                                        }
                                    }
                                }
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Отдых по умолч. (сек)" }
                                    input {
                                        value: "{prof.default_rest_sec}",
                                        oninput: move |evt| {
                                            if let Ok(sec) = evt.value().trim().parse::<u32>() {
                                                let mut st = app_data.write();
                                                st.profile.default_rest_sec = sec.clamp(15, 600);
                                                save_profile(&st.profile);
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
                                            let mut st = app_data.write();
                                            st.profile.height_cm = evt.value();
                                            save_profile(&st.profile);
                                        }
                                    }
                                }
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Вес (кг)" }
                                    input {
                                        value: "{prof.weight_kg}",
                                        oninput: move |evt| {
                                            let mut st = app_data.write();
                                            st.profile.weight_kg = evt.value();
                                            save_profile(&st.profile);
                                        }
                                    }
                                }
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Грудь (см)" }
                                    input {
                                        value: "{prof.chest_cm}",
                                        placeholder: "—",
                                        oninput: move |evt| {
                                            let mut st = app_data.write();
                                            st.profile.chest_cm = evt.value();
                                            save_profile(&st.profile);
                                        }
                                    }
                                }
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Талия (см)" }
                                    input {
                                        value: "{prof.waist_cm}",
                                        placeholder: "—",
                                        oninput: move |evt| {
                                            let mut st = app_data.write();
                                            st.profile.waist_cm = evt.value();
                                            save_profile(&st.profile);
                                        }
                                    }
                                }
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Бицепс (см)" }
                                    input {
                                        value: "{prof.biceps_cm}",
                                        placeholder: "—",
                                        oninput: move |evt| {
                                            let mut st = app_data.write();
                                            st.profile.biceps_cm = evt.value();
                                            save_profile(&st.profile);
                                        }
                                    }
                                }
                                div {
                                    div { style: "font-size: 11px; color: #9ca3af; margin-bottom: 3px;", "Бедро (см)" }
                                    input {
                                        value: "{prof.thigh_cm}",
                                        placeholder: "—",
                                        oninput: move |evt| {
                                            let mut st = app_data.write();
                                            st.profile.thigh_cm = evt.value();
                                            save_profile(&st.profile);
                                        }
                                    }
                                }
                            }
                        }

                        // Калькулятор 1ПМ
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

                        // Калькулятор блинов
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

                        // Личные рекорды (PR)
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