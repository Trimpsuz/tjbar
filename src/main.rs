use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, Weekday};
use clap::{Parser, ValueEnum};
use serde_json::json;

#[derive(Parser, Debug)]
#[command(
    name = "tjbar",
    version,
    about = "TJ for waybar"
)]
struct Args {
    /// Saapumiserä, e.g. "1/25" or "2/26"
    #[arg(short = 'c', long)]
    contingent: String,

    /// Service length in days: 165, 255 or 347
    #[arg(short = 'l', long = "length")]
    service_length: u32,

    /// Naisten varusraha
    #[arg(long)]
    equipment_allowance: bool,

    /// Override the start date (YYYY-MM-DD) instead of computing it
    #[arg(long)]
    start_date: Option<String>,

    /// Output language for the tooltip text
    #[arg(long, value_enum, default_value = "fi")]
    lang: Lang,

    /// Hide icons in the bar text
    #[arg(long)]
    hide_icon: bool,

    #[arg(long, default_value = "⏳")]
    icon_not_started: String,

    #[arg(long, default_value = "🪖")]
    icon_in_service: String,

    #[arg(long, default_value = "☀️")]
    icon_ended: String,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
enum Lang {
    En,
    Fi,
}

/// Päiväraha tiers (since 1.2.2026)
const RATE_TIER1: f64 = 6.15;
const RATE_TIER2: f64 = 10.20;
const RATE_TIER3: f64 = 14.25;

/// Naisten varusraha, on top of the normal rate
const EQUIPMENT_ALLOWANCE: f64 = 1.5;

fn daily_rate(day_number: i64, equipment_allowance: bool) -> f64 {
    let base = if day_number <= 165 {
        RATE_TIER1
    } else if day_number <= 255 {
        RATE_TIER2
    } else {
        RATE_TIER3
    };
    base + if equipment_allowance { EQUIPMENT_ALLOWANCE } else { 0.0 }
}

/// Total accrued allowance over `days` days of service (clamped to >= 0)
fn cumulative_pay(days: i64, equipment_allowance: bool) -> f64 {
    let days = days.max(0);
    let d1 = days.clamp(0, 165);
    let d2 = (days - 165).clamp(0, 90); // 255 - 165
    let d3 = (days - 255).max(0);
    let base = d1 as f64 * RATE_TIER1 + d2 as f64 * RATE_TIER2 + d3 as f64 * RATE_TIER3;
    let extra = if equipment_allowance {
        days as f64 * EQUIPMENT_ALLOWANCE
    } else {
        0.0
    };
    base + extra
}

fn first_monday(year: i32, month: u32) -> NaiveDate {
    let mut d = NaiveDate::from_ymd_opt(year, month, 1).unwrap();
    while d.weekday() != Weekday::Mon {
        d = d.succ_opt().unwrap();
    }
    d
}

fn parse_contingent(s: &str) -> Result<(u32, i32), String> {
    let parts: Vec<&str> = s.split('/').collect();
    if parts.len() != 2 {
        return Err(format!("Invalid contingent '{s}': expected format N/YY, e.g. 1/25"));
    }
    let batch: u32 = parts[0]
        .parse()
        .map_err(|_| format!("Invalid batch number '{}'", parts[0]))?;
    if batch != 1 && batch != 2 {
        return Err(format!("Batch number must be 1 or 2 (got {batch})"));
    }
    let yy: i32 = parts[1]
        .parse()
        .map_err(|_| format!("Invalid year '{}'", parts[1]))?;
    let year = if yy < 100 { 2000 + yy } else { yy };
    Ok((batch, year))
}

fn resolve_start_date(batch: u32, year: i32) -> NaiveDate {
    let month = if batch == 1 { 1 } else { 7 };
    first_monday(year, month)
}

fn weekday_name(d: NaiveDate, lang: Lang) -> String {
    let wd_fi = ["ma", "ti", "ke", "to", "pe", "la", "su"];
    let wd_en = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let idx = d.weekday().num_days_from_monday() as usize;
    let name = if lang == Lang::Fi { wd_fi[idx] } else { wd_en[idx] };
    format!("{} {}.{}.{}", name, d.day(), d.month(), d.year())
}

fn last_day_of_month(year: i32, month: u32) -> u32 {
    let (next_year, next_month) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    let next_first = NaiveDate::from_ymd_opt(next_year, next_month, 1).unwrap();
    (next_first - Duration::days(1)).day()
}

/// Add whole calendar months to a date, clamping the day if the target month is shorter
fn add_months_date(d: NaiveDate, months: i64) -> NaiveDate {
    let total_month0 = d.month0() as i64 + months;
    let year = d.year() + total_month0.div_euclid(12) as i32;
    let month = (total_month0.rem_euclid(12)) as u32 + 1;
    let day = d.day().min(last_day_of_month(year, month));
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

fn add_months_datetime(dt: NaiveDateTime, months: i64) -> NaiveDateTime {
    NaiveDateTime::new(add_months_date(dt.date(), months), dt.time())
}

/// Breaks down the time between `from` and `to` into whole months, then whole days
fn months_days_hours(from: NaiveDateTime, to: NaiveDateTime) -> (i64, i64, i64) {
    if to <= from {
        return (0, 0, 0);
    }
    let mut cursor = from;
    let mut months = 0i64;
    loop {
        let next = add_months_datetime(cursor, 1);
        if next <= to {
            cursor = next;
            months += 1;
        } else {
            break;
        }
    }
    let remaining = to - cursor;
    let days = remaining.num_days();
    let hours = (remaining - Duration::days(days)).num_hours();
    (months, days, hours)
}

/// Same span expressed as independent decimal quantities in each unit
fn decimal_breakdown(remaining: Duration) -> (f64, f64, f64, f64, f64) {
    let total_hours = remaining.num_seconds() as f64 / 3600.0;
    let days = total_hours / 24.0;
    let weeks = days / 7.0;
    let months = days / 30.44; // average month length
    let years = days / 365.25; // average year length (leap-aware)
    (years, months, weeks, days, total_hours)
}

fn error_out(msg: String) -> ! {
    println!("{}", json!({"text": "⚠ error", "tooltip": msg, "class": "error"}));
    std::process::exit(0);
}

fn main() {
    let args = Args::parse();
    let lang = args.lang;

    if ![165, 255, 347].contains(&args.service_length) {
        eprintln!(
            "Warning: service length is usually 165, 255 or 347 days (got {})",
            args.service_length
        );
    }

    let (batch, year) = match parse_contingent(&args.contingent) {
        Ok(v) => v,
        Err(e) => error_out(e),
    };

    let start_date = if let Some(sd) = &args.start_date {
        match NaiveDate::parse_from_str(sd, "%Y-%m-%d") {
            Ok(d) => d,
            Err(_) => error_out(format!("Invalid --start-date: {sd}")),
        }
    } else {
        resolve_start_date(batch, year)
    };

    let end_date = start_date + Duration::days(args.service_length as i64);
    let today = Local::now().date_naive();

    let (state, raw_main_number): (&str, i64) = if today < start_date {
        ("not-started", (start_date - today).num_days())
    } else if today > end_date {
        ("ended", (end_date - today).num_days()) // negative
    } else {
        ("in-service", (end_date - today).num_days())
    };

    let main_number = raw_main_number -1;

    let icon = if args.hide_icon {
        String::new()
    } else {
        match state {
            "not-started" => format!("{} ", args.icon_not_started),
            "in-service" => format!("{} ", args.icon_in_service),
            _ => format!("{} ", args.icon_ended),
        }
    };

    let text = match state {
        "not-started" => format!("{icon}T-{main_number}"),
        _ => format!("{icon}{main_number}"),
    };

    let elapsed = (today - start_date).num_days();
    let percentage: i64 = match state {
        "ended" => 100,
        "not-started" => 0,
        _ => ((elapsed as f64 / args.service_length as f64) * 100.0)
            .clamp(0.0, 100.0)
            .round() as i64,
    };

    // Remaining time breakdowns for "not-started" (until start) and "in-service" (until discharge)
    let time_breakdown = match state {
        "not-started" | "in-service" => {
            let target_date = if state == "not-started" { start_date } else { end_date };
            let target_dt = target_date.and_hms_opt(0, 0, 0).unwrap();
            let now_dt = Local::now().naive_local();
            let remaining = if target_dt > now_dt {
                target_dt - now_dt
            } else {
                Duration::zero()
            };
            let (bd_months, bd_days, bd_hours) = months_days_hours(now_dt, target_dt);
            let (years_f, months_f, weeks_f, days_f, hours_f) = decimal_breakdown(remaining);
            Some((bd_months, bd_days, bd_hours, years_f, months_f, weeks_f, days_f, hours_f))
        }
        _ => None,
    };

    let mut lines: Vec<String> = Vec::new();

    if lang == Lang::Fi {
        lines.push(format!("Saapumiserä {} ({} vrk)", args.contingent, args.service_length));
        lines.push(format!("Palveluksen alku: {}", weekday_name(start_date, lang)));
        lines.push(format!("Kotiutuminen: {}", weekday_name(end_date, lang)));
        match state {
            "not-started" => {
                lines.push(format!("Palvelukseen astumiseen: {main_number} vrk"));
                if let Some((bd_m, bd_d, bd_h, y, mo, w, d, h)) = time_breakdown {
                    lines.push(format!("{bd_m} kk {bd_d} vrk {bd_h} h"));
                    lines.push(format!("Vuosina: {y:.2}"));
                    lines.push(format!("Kuukausina: {mo:.2}"));
                    lines.push(format!("Viikkoina: {w:.2}"));
                    lines.push(format!("Päivinä: {d:.2}"));
                    lines.push(format!("Tunteina: {h:.2}"));
                }
            }
            "in-service" => {
                let day_number = elapsed + 1;
                let rate = daily_rate(day_number, args.equipment_allowance);
                let paid = cumulative_pay(elapsed, args.equipment_allowance);
                let total_service_pay =
                    cumulative_pay(args.service_length as i64, args.equipment_allowance);
                let remaining_pay = total_service_pay - paid;
                let pay_7d = paid - cumulative_pay((elapsed - 7).max(0), args.equipment_allowance);
                let pay_30d = paid - cumulative_pay((elapsed - 30).max(0), args.equipment_allowance);

                lines.push(format!("Palvelusta jäljellä: {main_number} vrk ({percentage} % suoritettu)"));
                if let Some((bd_m, bd_d, bd_h, y, mo, w, d, h)) = time_breakdown {
                    lines.push(format!("{bd_m} kk {bd_d} vrk {bd_h} h"));
                    lines.push(format!("Vuosina: {y:.2}"));
                    lines.push(format!("Kuukausina: {mo:.2}"));
                    lines.push(format!("Viikkoina: {w:.2}"));
                    lines.push(format!("Päivinä: {d:.2}"));
                    lines.push(format!("Tunteina: {h:.2}"));
                }
                lines.push(format!("Palveluspäivä: {day_number}/{}", args.service_length));
                lines.push(format!("Päiväraha tänään: {rate:.2} €"));
                lines.push(format!("Päivärahaa kertynyt: {paid:.2} €"));
                lines.push(format!("Päivärahaa jäljellä: {remaining_pay:.2} €"));
                lines.push(format!("Päivärahaa viim. 7 vrk: {pay_7d:.2} €"));
                lines.push(format!("Päivärahaa viim. 30 vrk: {pay_30d:.2} €"));
            }
            _ => {
                let total = cumulative_pay(args.service_length as i64, args.equipment_allowance);
                lines.push(format!("Kotiutunut {} vrk sitten", -main_number));
                lines.push(format!("Päivärahaa kertyi palveluksen aikana: {total:.2} €"));
            }
        }
    } else {
        lines.push(format!("Contingent {} ({} days)", args.contingent, args.service_length));
        lines.push(format!("Service start: {}", weekday_name(start_date, lang)));
        lines.push(format!("Discharge date: {}", weekday_name(end_date, lang)));
        match state {
            "not-started" => {
                lines.push(format!("Days until service starts: {main_number}"));
                if let Some((bd_m, bd_d, bd_h, y, mo, w, d, h)) = time_breakdown {
                    lines.push(format!("Time until start: {bd_m} mo {bd_d} d {bd_h} h"));
                    lines.push(format!("In years: {y:.2}"));
                    lines.push(format!("In months: {mo:.2}"));
                    lines.push(format!("In weeks: {w:.2}"));
                    lines.push(format!("In days: {d:.2}"));
                    lines.push(format!("In hours: {h:.2}"));
                }
            }
            "in-service" => {
                let day_number = elapsed + 1;
                let rate = daily_rate(day_number, args.equipment_allowance);
                let paid = cumulative_pay(elapsed, args.equipment_allowance);
                let total_service_pay =
                    cumulative_pay(args.service_length as i64, args.equipment_allowance);
                let remaining_pay = total_service_pay - paid;
                let pay_7d = paid - cumulative_pay((elapsed - 7).max(0), args.equipment_allowance);
                let pay_30d = paid - cumulative_pay((elapsed - 30).max(0), args.equipment_allowance);

                lines.push(format!("Days remaining: {main_number} ({percentage}% complete)"));
                if let Some((bd_m, bd_d, bd_h, y, mo, w, d, h)) = time_breakdown {
                    lines.push(format!("{bd_m} mo {bd_d} d {bd_h} h"));
                    lines.push(format!("In years: {y:.2}"));
                    lines.push(format!("In months: {mo:.2}"));
                    lines.push(format!("In weeks: {w:.2}"));
                    lines.push(format!("In days: {d:.2}"));
                    lines.push(format!("In hours: {h:.2}"));
                }
                lines.push(format!("Service day: {day_number}/{}", args.service_length));
                lines.push(format!("Today's daily allowance: {rate:.2} €"));
                lines.push(format!("Accrued allowance so far: {paid:.2} €"));
                lines.push(format!("Remaining allowance: {remaining_pay:.2} €"));
                lines.push(format!("Allowance, last 7 days: {pay_7d:.2} €"));
                lines.push(format!("Allowance, last 30 days: {pay_30d:.2} €"));
            }
            _ => {
                let total = cumulative_pay(args.service_length as i64, args.equipment_allowance);
                lines.push(format!("Discharged {} days ago", -main_number));
                lines.push(format!("Total allowance earned during service: {total:.2} €"));
            }
        }
    }

    let output = json!({
        "text": text,
        "tooltip": lines.join("\n"),
        "class": state,
        "percentage": percentage,
    });

    println!("{output}");
}