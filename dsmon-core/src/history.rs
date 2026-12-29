//! History aggregation: summaries, CSV export and the busy-hour rate estimate.

use std::collections::BTreeMap;

use chrono::{Datelike, Duration as ChronoDuration, Local, NaiveDate, NaiveDateTime};

use crate::model::{ConsumptionRate, HistoryRecord, HistorySummary, SubscriptionPoint, WindowRate};
use crate::storage;
use crate::time;

/// Groups records by currency and computes the per-currency aggregate.
pub fn summarize_history(records: &[HistoryRecord]) -> Vec<HistorySummary> {
    let mut grouped: BTreeMap<String, Vec<&HistoryRecord>> = BTreeMap::new();
    for record in records {
        grouped
            .entry(record.currency.clone())
            .or_default()
            .push(record);
    }

    grouped
        .into_iter()
        .filter_map(|(currency, items)| {
            let first = items.first()?;
            let latest = items.last()?;
            let min_total = items
                .iter()
                .map(|record| record.total)
                .fold(f64::INFINITY, f64::min);
            let max_total = items
                .iter()
                .map(|record| record.total)
                .fold(f64::NEG_INFINITY, f64::max);
            let avg_total =
                items.iter().map(|record| record.total).sum::<f64>() / items.len() as f64;

            Some(HistorySummary {
                currency,
                records: items.len(),
                first_time: first.timestamp.clone(),
                last_time: latest.timestamp.clone(),
                latest_total: latest.total,
                latest_topped: latest.topped,
                latest_granted: latest.granted,
                min_total,
                max_total,
                avg_total,
                change_total: latest.total - first.total,
            })
        })
        .collect()
}

/// Busy-hour rate over the last `hours`, for the most recently seen currency.
pub fn consumption_rate(
    account_id: &str,
    hours: i64,
    interval_minutes: u64,
) -> Result<Option<ConsumptionRate>, String> {
    let conn = storage::open_db()?;
    let currency = match conn.query_row(
        "SELECT currency FROM balance_history
         WHERE account_id = ?1
         GROUP BY currency
         ORDER BY MAX(timestamp) DESC, MAX(total) DESC
         LIMIT 1",
        rusqlite::params![account_id],
        |row| row.get::<_, String>(0),
    ) {
        Ok(value) => value,
        Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };

    let cutoff = time::format_local(Local::now() - ChronoDuration::hours(hours.max(1)));
    let mut stmt = conn
        .prepare(
            "SELECT timestamp, currency, total, topped, granted, service_status
             FROM balance_history
             WHERE account_id = ?1 AND timestamp >= ?2 AND currency = ?3
             ORDER BY timestamp ASC",
        )
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![account_id, cutoff, currency], |row| {
            Ok(HistoryRecord {
                timestamp: row.get(0)?,
                currency: row.get(1)?,
                total: row.get(2)?,
                topped: row.get(3)?,
                granted: row.get(4)?,
                service_status: row.get(5)?,
            })
        })
        .map_err(|error| error.to_string())?;

    let mut records = Vec::new();
    for row in rows {
        records.push(row.map_err(|error| error.to_string())?);
    }
    consumption_rate_from_records(&records, interval_minutes)
}

/// Seven days of data, widening to the retention window when that is empty.
pub fn consumption_rate_with_fallback(
    account_id: &str,
    retention_days: u64,
    interval_minutes: u64,
) -> Result<Option<ConsumptionRate>, String> {
    if let Some(rate) = consumption_rate(account_id, 7 * 24, interval_minutes)? {
        return Ok(Some(rate));
    }

    let fallback_hours = retention_days
        .max(1)
        .saturating_mul(24)
        .min(i64::MAX as u64) as i64;
    if fallback_hours <= 7 * 24 {
        return Ok(None);
    }
    consumption_rate(account_id, fallback_hours, interval_minutes)
}

/// The newest `limit` readings within `days`, optionally filtered to one
/// currency, oldest first.
///
/// Unlike `storage::history_records_since`, the limit keeps the latest rows:
/// truncation happens before the order is turned back to ascending, so a long
/// history cannot hide today's readings behind older ones.
pub fn recent_records(
    account_id: &str,
    days: u64,
    currency: Option<&str>,
    limit: usize,
) -> Result<Vec<HistoryRecord>, String> {
    let cutoff = time::format_local(Local::now() - ChronoDuration::days(days as i64));
    recent_records_since(account_id, &cutoff, currency, limit)
}

/// The newest `limit` readings from `since` onward, optionally filtered to one
/// currency, oldest first.
pub fn recent_records_since(
    account_id: &str,
    since: &str,
    currency: Option<&str>,
    limit: usize,
) -> Result<Vec<HistoryRecord>, String> {
    let conn = storage::open_db()?;
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let mut records = Vec::new();

    match currency {
        Some(currency) => {
            let mut stmt = conn
                .prepare(
                    "SELECT timestamp, currency, total, topped, granted, service_status FROM (
                        SELECT timestamp, currency, total, topped, granted, service_status
                        FROM balance_history
                        WHERE account_id = ?1 AND timestamp >= ?2 AND currency = ?3
                        ORDER BY timestamp DESC
                        LIMIT ?4
                     ) ORDER BY timestamp ASC",
                )
                .map_err(|error| error.to_string())?;
            let rows = stmt
                .query_map(
                    rusqlite::params![account_id, since, currency, limit],
                    record_from_row,
                )
                .map_err(|error| error.to_string())?;
            for row in rows {
                records.push(row.map_err(|error| error.to_string())?);
            }
        }
        None => {
            let mut stmt = conn
                .prepare(
                    "SELECT timestamp, currency, total, topped, granted, service_status FROM (
                        SELECT timestamp, currency, total, topped, granted, service_status
                        FROM balance_history
                        WHERE account_id = ?1 AND timestamp >= ?2
                        ORDER BY timestamp DESC
                        LIMIT ?3
                     ) ORDER BY timestamp ASC",
                )
                .map_err(|error| error.to_string())?;
            let rows = stmt
                .query_map(rusqlite::params![account_id, since, limit], record_from_row)
                .map_err(|error| error.to_string())?;
            for row in rows {
                records.push(row.map_err(|error| error.to_string())?);
            }
        }
    }

    Ok(records)
}

fn record_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryRecord> {
    Ok(HistoryRecord {
        timestamp: row.get(0)?,
        currency: row.get(1)?,
        total: row.get(2)?,
        topped: row.get(3)?,
        granted: row.get(4)?,
        service_status: row.get(5)?,
    })
}

/// Estimates the burn rate from `total` readings.
///
/// Three rules keep idle periods out of the average:
/// 1. a top-up starts a new interval;
/// 2. a gap longer than the busy threshold slices the interval;
/// 3. a flat run longer than the threshold is discarded.
///
/// The rate is read from `total` (total_balance = topped_up + granted), NOT
/// from `topped`: consumption can be drawn from the granted bucket, so a
/// topped-only series stays flat — or negative — while the real usable
/// balance drops, and the rate then reads zero. A granted arrival is an
/// increase and gets sliced as a top-up, same as a recharge.
pub fn consumption_rate_from_records(
    records: &[HistoryRecord],
    interval_minutes: u64,
) -> Result<Option<ConsumptionRate>, String> {
    if records.len() < 2 {
        return Ok(None);
    }

    let currency = records[0].currency.clone();
    let parsed: Vec<(NaiveDateTime, f64)> = records
        .iter()
        .map(|record| {
            let timestamp = NaiveDateTime::parse_from_str(&record.timestamp, "%Y-%m-%d %H:%M:%S")
                .map_err(|error| error.to_string())?;
            Ok((timestamp, record.total))
        })
        .collect::<Result<Vec<_>, String>>()?;

    // A reading gap above this counts as idle time.
    let threshold_minutes = 30i64.max(2 * interval_minutes as i64);
    let threshold_seconds = (threshold_minutes * 60) as f64;

    let mut intervals: Vec<(f64, NaiveDateTime, f64, NaiveDateTime)> = Vec::new();
    let mut segment_start_value = parsed[0].1;
    let mut segment_start_time = parsed[0].0;
    let mut previous_value = segment_start_value;
    let mut previous_time = segment_start_time;
    let mut equal_run_start: Option<usize> = None;

    for index in 1..parsed.len() {
        let (current_time, current_value) = parsed[index];
        let gap_seconds = (current_time - previous_time).num_seconds() as f64;

        if current_value > previous_value {
            // Rule 1: a top-up closes the interval and starts a new one.
            if let Some(run_start) = equal_run_start {
                let run_seconds = (previous_time - parsed[run_start].0).num_seconds() as f64;
                if run_seconds > threshold_seconds {
                    if parsed[run_start].0 > segment_start_time {
                        intervals.push((
                            segment_start_value,
                            segment_start_time,
                            parsed[run_start].1,
                            parsed[run_start].0,
                        ));
                    }
                    segment_start_value = current_value;
                    segment_start_time = current_time;
                    previous_value = current_value;
                    previous_time = current_time;
                    equal_run_start = None;
                    continue;
                }
                equal_run_start = None;
            }

            if previous_time > segment_start_time {
                intervals.push((
                    segment_start_value,
                    segment_start_time,
                    previous_value,
                    previous_time,
                ));
            }
            segment_start_value = current_value;
            segment_start_time = current_time;
        } else if current_value < previous_value {
            if gap_seconds > threshold_seconds {
                // Rule 2: long idle gap, slice the interval. A pending equal run
                // is resolved first so flat periods are not folded in.
                if let Some(run_start) = equal_run_start {
                    let run_seconds = (previous_time - parsed[run_start].0).num_seconds() as f64;
                    if run_seconds > threshold_seconds {
                        if parsed[run_start].0 > segment_start_time {
                            intervals.push((
                                segment_start_value,
                                segment_start_time,
                                parsed[run_start].1,
                                parsed[run_start].0,
                            ));
                        }
                        segment_start_value = previous_value;
                        segment_start_time = previous_time;
                    }
                    equal_run_start = None;
                }
                if previous_time > segment_start_time {
                    intervals.push((
                        segment_start_value,
                        segment_start_time,
                        previous_value,
                        previous_time,
                    ));
                }
                segment_start_value = current_value;
                segment_start_time = current_time;
            } else if let Some(run_start) = equal_run_start {
                let run_seconds = (previous_time - parsed[run_start].0).num_seconds() as f64;
                if run_seconds > threshold_seconds {
                    // Rule 3: a long flat run is dropped, but the drop that
                    // ends it is a real interval and must not disappear with
                    // the idle stretch.
                    if parsed[run_start].0 > segment_start_time {
                        intervals.push((
                            segment_start_value,
                            segment_start_time,
                            parsed[run_start].1,
                            parsed[run_start].0,
                        ));
                    }
                    intervals.push((previous_value, previous_time, current_value, current_time));
                    segment_start_value = current_value;
                    segment_start_time = current_time;
                    previous_value = current_value;
                    previous_time = current_time;
                    equal_run_start = None;
                    continue;
                }
                equal_run_start = None;
            }
        } else if equal_run_start.is_none() {
            // Rule 3: track how long the value has been flat.
            equal_run_start = Some(index - 1);
        }

        previous_value = current_value;
        previous_time = current_time;
    }

    // A trailing flat run never got resolved because the value stopped moving.
    if let Some(run_start) = equal_run_start {
        let last = parsed.last().expect("records is not empty");
        let run_seconds = (last.0 - parsed[run_start].0).num_seconds() as f64;
        if run_seconds > threshold_seconds {
            if parsed[run_start].0 > segment_start_time {
                intervals.push((
                    segment_start_value,
                    segment_start_time,
                    parsed[run_start].1,
                    parsed[run_start].0,
                ));
            }
            segment_start_time = last.0;
        }
    }

    if parsed.last().expect("records is not empty").0 > segment_start_time {
        intervals.push((
            segment_start_value,
            segment_start_time,
            previous_value,
            previous_time,
        ));
    }

    // Weighted average of the per-interval hourly rates.
    //
    // Minimum length for a rate sample: half the poll interval, never under a
    // minute. Shorter intervals come from extra or manual checks, not from a
    // real measurement span — extrapolating a small balance delta over
    // seconds yields an absurd hourly rate, and when such an interval is the
    // only one carrying a drop it owns the whole weighted average. (The old
    // floor was 0.01 h — 36 seconds — which let a single 46-second interval
    // with a 0.08 drop report 6.26/h by itself.)
    let min_sample_hours = (60.0_f64).max(0.5 * interval_minutes as f64 * 60.0) / 3600.0;
    let mut total_weight = 0.0;
    let mut weighted_sum = 0.0;
    for (start_value, start_time, end_value, end_time) in intervals {
        if end_value >= start_value {
            continue;
        }
        let delta_hours = (end_time - start_time).num_seconds() as f64 / 3600.0;
        if delta_hours < min_sample_hours {
            continue;
        }
        let hourly_rate = (start_value - end_value) / delta_hours;
        weighted_sum += hourly_rate * delta_hours;
        total_weight += delta_hours;
    }

    if total_weight == 0.0 {
        return Ok(None);
    }
    let average_hourly = weighted_sum / total_weight;
    if average_hourly <= 0.0 {
        return Ok(None);
    }

    // Clamp the remaining-quota base at 0: a non-positive balance (account in
    // arrears, e.g. before a grant arrives) would otherwise yield a negative
    // "hours left" — meaningless as a figure.
    let remaining = parsed.last().expect("records is not empty").1.max(0.0);
    Ok(Some(ConsumptionRate {
        hourly_rate: average_hourly,
        busy_hours_left: remaining / average_hourly,
        currency,
    }))
}

/// One day's consumption, derived from consecutive readings.
#[derive(Debug, Clone, PartialEq)]
pub struct DailyUsage {
    /// `YYYY-MM-DD`.
    pub date: String,
    pub used: f64,
}

/// Consumption aggregated over one billing cycle.
#[derive(Debug, Clone, PartialEq)]
pub struct CycleUsage {
    /// First day of the cycle (inclusive).
    pub start: NaiveDate,
    /// Last day of the cycle (inclusive).
    pub end: NaiveDate,
    /// Sum of positive rises inside this cycle.
    pub total: f64,
    /// One entry per calendar day from `start` through `end.min(today)`,
    /// with zero on idle days so the time axis stays even.
    pub days: Vec<DailyUsage>,
}

/// One stretch of readings that shared a service status.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusSpan {
    /// The status the readings reported, in the interface's vocabulary.
    pub status: String,
    /// How many readings the stretch covers.
    pub readings: usize,
}

/// The service status over a run of readings, as contiguous stretches.
///
/// The readings are equally spaced by the poll interval, so a stretch's share
/// of the readings is its share of the window — which is what a band drawn from
/// these gives, and why the stretches are not measured in time.
pub fn service_status_spans(records: &[HistoryRecord]) -> Vec<StatusSpan> {
    let mut spans: Vec<StatusSpan> = Vec::new();
    for record in records {
        match spans.last_mut() {
            Some(span) if span.status == record.service_status => span.readings += 1,
            _ => spans.push(StatusSpan {
                status: record.service_status.clone(),
                readings: 1,
            }),
        }
    }
    spans
}

/// The share of the readable readings that were healthy, 0-100.
///
/// Readings that could not be read at all are left out of the figure: they say
/// nothing about the vendor's service, and counting them as downtime would
/// blame the vendor for this program's own trouble. `None` when every reading
/// in the window was unreadable.
pub fn availability_percent(spans: &[StatusSpan]) -> Option<f64> {
    let healthy: usize = spans
        .iter()
        .filter(|span| span.status == "none")
        .map(|span| span.readings)
        .sum();
    let readable: usize = spans
        .iter()
        .filter(|span| span.status != "unknown")
        .map(|span| span.readings)
        .sum();

    (readable > 0).then_some(healthy as f64 / readable as f64 * 100.0)
}

/// The pace of one quota window, from the readings logged inside its cycle.
///
/// The cycle begins at the last drop in the readings — a window's usage falls
/// back when it resets — or at the earliest reading there is, which is all a
/// plan first seen mid-cycle has to offer. The average runs from there to the
/// latest reading, so idle time counts towards it: the clock runs whether the
/// quota is used or not, and the pace is what has to be weighed against it.
pub fn window_rate(points: &[SubscriptionPoint], reset_in_sec: i64) -> Option<WindowRate> {
    let latest = points.last()?;
    // A reset is a drop of more than one percentage point; smaller jitter is
    // not a new cycle.
    let start = points
        .windows(2)
        .rposition(|pair| pair[0].percent() - pair[1].percent() > 1.0)
        .map_or(0, |index| index + 1);
    let first = points.get(start)?;
    if first.timestamp == latest.timestamp {
        return None;
    }

    let seconds = (parse_timestamp(&latest.timestamp)? - parse_timestamp(&first.timestamp)?)
        .num_seconds() as f64;
    if seconds < 300.0 {
        return None;
    }
    let hours = seconds / 3600.0;

    let pace = (latest.percent() - first.percent()) / hours;
    if pace <= 0.0 {
        return None;
    }

    let left = (100.0 - latest.percent()).max(0.0);
    Some(WindowRate {
        percent_per_hour: pace,
        hours_left: Some(left / pace),
        reset_in_sec,
    })
}

/// The store's own timestamp format, which orders as it reads.
fn parse_timestamp(text: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").ok()
}
/// Collapses subscription readings into per-day consumption.
///
/// Each day's readings are summed as positive increases relative to the
/// previous reading (which may be the last reading of the previous day). A
/// drop is a renewal and never subtracts; the increases after it in the same
/// day still count. Summing within the day — rather than subtracting daily
/// snapshots — is what keeps a renewal day from hiding its own consumption.
pub fn daily_usage(points: &[SubscriptionPoint]) -> Vec<DailyUsage> {
    let mut usage: Vec<DailyUsage> = Vec::new();
    let mut current_date: Option<String> = None;
    let mut day_used = 0.0;
    let mut previous: Option<f64> = None;

    for point in points {
        let Some(date) = point.timestamp.get(..10) else {
            continue;
        };
        if current_date.as_deref() != Some(date) {
            if let Some(previous_date) = current_date.take() {
                if day_used > 0.0 {
                    usage.push(DailyUsage {
                        date: previous_date,
                        used: day_used,
                    });
                }
            }
            current_date = Some(date.to_owned());
            day_used = 0.0;
        }
        if let Some(previous) = previous {
            let rise = point.used - previous;
            if rise > 0.0 {
                day_used += rise;
            }
        }
        previous = Some(point.used);
    }

    if let Some(date) = current_date {
        if day_used > 0.0 {
            usage.push(DailyUsage {
                date,
                used: day_used,
            });
        }
    }
    usage
}

/// What one day has spent of a quota window: the day's positive rises added
/// up, in percentage points — the package counterpart of the balance day
/// figure, aggregated the same way. A drop (a renewal) never subtracts; the
/// points handed in are already the day's own readings.
pub fn window_day_spend(points: &[SubscriptionPoint]) -> f64 {
    let mut spent = 0.0;
    for pair in points.windows(2) {
        let rise = pair[1].percent() - pair[0].percent();
        if rise > 0.0 {
            spent += rise;
        }
    }
    spent
}

/// Start of the billing cycle containing `today`.
///
/// When this month's billing date has not arrived yet, the cycle began last
/// month.
/// A quota percentage as the interface writes it.
///
/// Whole percents stay whole; an exact Console meter can carry a decimal part,
/// which is shown to two places instead of being rounded away.
pub fn format_percent(value: f64) -> String {
    if (value - value.round()).abs() < 0.005 {
        format!("{value:.0}%")
    } else {
        format!("{value:.2}%")
    }
}

pub fn cycle_start(today: NaiveDate, billing_day: u8) -> NaiveDate {
    let day = u32::from(billing_day.clamp(1, crate::config::MAX_BILLING_DAY));
    match date_in_month(today.year(), today.month(), day) {
        Some(date) if date <= today => date,
        _ => {
            let (year, month) = if today.month() == 1 {
                (today.year() - 1, 12)
            } else {
                (today.year(), today.month() - 1)
            };
            date_in_month(year, month, day).unwrap_or(today)
        }
    }
}

fn next_cycle_start(start: NaiveDate, billing_day: u8) -> NaiveDate {
    let day = u32::from(billing_day.clamp(1, crate::config::MAX_BILLING_DAY));
    let (year, month) = if start.month() == 12 {
        (start.year() + 1, 1)
    } else {
        (start.year(), start.month() + 1)
    };
    date_in_month(year, month, day).unwrap_or(start)
}

/// Inclusive last day of the billing cycle starting at `start`.
pub fn cycle_end(start: NaiveDate, billing_day: u8) -> NaiveDate {
    next_cycle_start(start, billing_day)
        .pred_opt()
        .unwrap_or(start)
}

/// Splits subscription readings into billing cycles according to `billing_day`,
/// filling idle calendar days with zero so bar charts keep an even time axis.
pub fn cycle_usages(
    points: &[SubscriptionPoint],
    billing_day: u8,
    today: NaiveDate,
) -> Vec<CycleUsage> {
    if points.len() < 2 {
        return Vec::new();
    }

    let mut daily_map: BTreeMap<NaiveDate, f64> = BTreeMap::new();
    let mut seen_cycles: std::collections::BTreeSet<NaiveDate> = std::collections::BTreeSet::new();
    let mut previous: Option<f64> = None;

    for point in points {
        let Some(date_text) = point.timestamp.get(..10) else {
            continue;
        };
        let Ok(date) = NaiveDate::parse_from_str(date_text, "%Y-%m-%d") else {
            continue;
        };
        if let Some(prev) = previous {
            let rise = point.used - prev;
            if rise > 0.0 {
                *daily_map.entry(date).or_insert(0.0) += rise;
            }
        }
        previous = Some(point.used);
        if date <= today {
            seen_cycles.insert(cycle_start(date, billing_day));
        }
    }

    let Some(&first_cycle) = seen_cycles.iter().next() else {
        return Vec::new();
    };
    let current_start = cycle_start(today, billing_day);
    let mut cycles = Vec::new();
    let mut cursor = first_cycle;
    let mut steps = 0usize;

    while cursor <= current_start && steps < 24 {
        steps += 1;
        if seen_cycles.contains(&cursor) || cursor == current_start {
            let end = cycle_end(cursor, billing_day);
            let visible_end = end.min(today);
            if visible_end >= cursor {
                let mut days = Vec::new();
                let mut total = 0.0;
                let mut day = cursor;
                while day <= visible_end {
                    let used = daily_map.get(&day).copied().unwrap_or(0.0);
                    total += used;
                    days.push(DailyUsage {
                        date: day.format("%Y-%m-%d").to_string(),
                        used,
                    });
                    let Some(next) = day.succ_opt() else {
                        break;
                    };
                    day = next;
                }
                cycles.push(CycleUsage {
                    start: cursor,
                    end,
                    total,
                    days,
                });
            }
        }
        let next = next_cycle_start(cursor, billing_day);
        if next <= cursor {
            break;
        }
        cursor = next;
    }

    cycles
}

/// The given day of a month, or that month's last day when it is shorter.
///
/// A billing day of 31 lands on the 30th of April and the 28th of February,
/// rather than being rejected.
fn date_in_month(year: i32, month: u32, day: u32) -> Option<NaiveDate> {
    let next_month = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)?
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)?
    };
    let last_day = next_month.pred_opt()?.day();
    NaiveDate::from_ymd_opt(year, month, day.min(last_day))
}

/// Renders records as CSV, matching the column order the old CLI exported.
pub fn history_csv(records: &[HistoryRecord]) -> String {
    let mut output = String::with_capacity(records.len().saturating_mul(48) + 64);
    output.push_str("timestamp,currency,total,topped,granted,service_status\n");
    for record in records {
        output.push_str(&format!(
            "{},{},{},{},{},{}\n",
            csv_escape(&record.timestamp),
            csv_escape(&record.currency),
            format_amount(record.total),
            format_amount(record.topped),
            format_amount(record.granted),
            csv_escape(&record.service_status)
        ));
    }
    output
}

fn csv_escape(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\n') || value.contains('\r') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

/// Two decimals, the format the exports and the interface both use.
pub fn format_amount(value: f64) -> String {
    format!("{value:.2}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(timestamp: &str, topped: f64) -> HistoryRecord {
        HistoryRecord {
            timestamp: timestamp.to_owned(),
            currency: "CNY".to_owned(),
            total: topped,
            topped,
            granted: 0.0,
            service_status: "ok".to_owned(),
        }
    }

    /// A record whose total differs from its topped bucket, for the cases
    /// where the granted balance moves.
    fn record_of(timestamp: &str, total: f64, topped: f64) -> HistoryRecord {
        HistoryRecord {
            total,
            ..record(timestamp, topped)
        }
    }

    #[test]
    fn summarises_each_currency() {
        let records = vec![
            record("2026-01-01 10:00:00", 100.0),
            record("2026-01-01 11:00:00", 90.0),
        ];
        let summaries = summarize_history(&records);
        assert_eq!(summaries.len(), 1);
        let summary = &summaries[0];
        assert_eq!(summary.currency, "CNY");
        assert_eq!(summary.records, 2);
        assert_eq!(summary.min_total, 90.0);
        assert_eq!(summary.max_total, 100.0);
        assert_eq!(summary.change_total, -10.0);
        assert_eq!(summary.avg_total, 95.0);
    }

    #[test]
    fn needs_two_records_for_a_rate() {
        assert!(consumption_rate_from_records(&[], 10).unwrap().is_none());
        assert!(
            consumption_rate_from_records(&[record("2026-01-01 10:00:00", 10.0)], 10)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn estimates_a_rate_from_steady_consumption() {
        // 10 units burned every 10 minutes over one hour: 60 units/hour.
        let records: Vec<HistoryRecord> = (0..7)
            .map(|step| {
                let minutes = step * 10;
                let timestamp =
                    format!("2026-01-01 {:02}:{:02}:00", 10 + minutes / 60, minutes % 60);
                record(&timestamp, 100.0 - step as f64 * 10.0)
            })
            .collect();

        let rate = consumption_rate_from_records(&records, 10)
            .unwrap()
            .expect("a rate is produced");
        assert_eq!(rate.currency, "CNY");
        assert!(
            (rate.hourly_rate - 60.0).abs() < 1.0,
            "expected about 60/hour, got {}",
            rate.hourly_rate
        );
        assert!(rate.busy_hours_left > 0.0);
    }

    /// The rate must be read from `total`: consumption drawn from the granted
    /// bucket leaves a topped-only series flat, and the rate would read zero.
    #[test]
    fn the_rate_reads_total_so_granted_balance_counts() {
        // Topped sits at 10 all along; the granted bucket is drawn down by
        // 0.6 an hour.
        let records: Vec<HistoryRecord> = (0..7)
            .map(|step| {
                let minutes = step * 10;
                let timestamp =
                    format!("2026-01-01 {:02}:{:02}:00", 10 + minutes / 60, minutes % 60);
                record_of(&timestamp, 16.0 - step as f64 * 0.6, 10.0)
            })
            .collect();

        let rate = consumption_rate_from_records(&records, 10)
            .unwrap()
            .expect("a rate is produced");
        assert!(
            (rate.hourly_rate - 3.6).abs() < 0.5,
            "expected about 3.6/hour from total, got {}",
            rate.hourly_rate
        );
        assert!(rate.busy_hours_left > 0.0);
    }

    /// A non-positive balance is treated as spent: "hours left" must not go
    /// negative.
    #[test]
    fn a_non_positive_balance_yields_no_hours_left() {
        let records = vec![
            record_of("2026-01-01 10:00:00", -0.10, -0.10),
            record_of("2026-01-01 10:10:00", -0.23, -0.23),
        ];

        let rate = consumption_rate_from_records(&records, 10)
            .unwrap()
            .expect("a rate is produced");
        assert_eq!(rate.busy_hours_left, 0.0);
    }

    /// A top-up, then a manual re-check 46 seconds later: the drop is real
    /// but the span is not a measurement, and extrapolated it reads 6.26/h by
    /// itself. It must not be sampled.
    #[test]
    fn a_short_interval_alone_yields_no_rate() {
        let records = vec![
            record("2026-01-01 10:00:00", 10.0),
            record("2026-01-01 10:10:00", 10.5),
            record("2026-01-01 10:10:46", 10.42),
        ];

        assert!(consumption_rate_from_records(&records, 10)
            .unwrap()
            .is_none());
    }

    #[test]
    fn a_top_up_starts_a_fresh_interval() {
        // Balance rises mid-series, so the drop after it is measured on its own.
        let records = vec![
            record("2026-01-01 10:00:00", 100.0),
            record("2026-01-01 10:10:00", 90.0),
            record("2026-01-01 10:20:00", 200.0),
            record("2026-01-01 10:30:00", 180.0),
        ];
        let rate = consumption_rate_from_records(&records, 10)
            .unwrap()
            .expect("a rate is produced");
        assert!(rate.hourly_rate > 0.0);
    }

    /// Two accounts of the same platform keep separate histories: the rate
    /// query filters by account id, not by platform, so neither sees the
    /// other's readings and an empty account finds nothing.
    #[test]
    fn consumption_rate_keeps_same_platform_accounts_apart() {
        crate::test_support::state_in_a_scratch_directory();
        let _db = crate::test_support::database_in_turn();

        let first_timestamp = time::format_local(Local::now() - ChronoDuration::hours(2));
        let second_timestamp = time::format_local(Local::now() - ChronoDuration::hours(1));
        let account_a = "history-rate-test-a";
        let account_b = "history-rate-test-b";
        let account_empty = "history-rate-test-empty";

        let conn = storage::open_db().expect("the database opens");
        for (account_id, start, end) in [(account_a, 100.0, 90.0), (account_b, 500.0, 400.0)] {
            for (timestamp, total) in [
                (first_timestamp.as_str(), start),
                (second_timestamp.as_str(), end),
            ] {
                conn.execute(
                    "INSERT INTO balance_history
                        (account_id, platform, timestamp, currency, total, topped, granted, service_status)
                     VALUES (?1, ?2, ?3, 'CNY', ?4, ?4, 0.0, 'none')",
                    rusqlite::params![account_id, "deepseek", timestamp, total],
                )
                .expect("a reading is stored");
            }
        }
        drop(conn);

        let rate_a = consumption_rate(account_a, 7 * 24, 60)
            .expect("the query works")
            .expect("account a has a rate");
        let rate_b = consumption_rate(account_b, 7 * 24, 60)
            .expect("the query works")
            .expect("account b has a rate");
        assert!(
            (rate_a.hourly_rate - 10.0).abs() < 0.5,
            "account a burns about 10/hour, got {}",
            rate_a.hourly_rate
        );
        assert!(
            (rate_b.hourly_rate - 100.0).abs() < 0.5,
            "account b burns about 100/hour, got {}",
            rate_b.hourly_rate
        );
        assert!(
            consumption_rate(account_empty, 7 * 24, 60)
                .expect("the query works")
                .is_none(),
            "an empty account must not inherit another account's readings"
        );

        let conn = storage::open_db().expect("the database opens");
        conn.execute(
            "DELETE FROM balance_history WHERE account_id IN (?1, ?2)",
            rusqlite::params![account_a, account_b],
        )
        .expect("the test readings are removed");
    }

    fn point(timestamp: &str, used: f64) -> SubscriptionPoint {
        SubscriptionPoint {
            timestamp: timestamp.to_owned(),
            used,
            cap: 100.0,
        }
    }

    #[test]
    fn computes_per_day_usage() {
        let points = vec![
            point("2026-01-01 10:00:00", 10.0),
            point("2026-01-01 22:00:00", 12.0),
            point("2026-01-02 09:00:00", 15.0),
            point("2026-01-03 09:00:00", 20.0),
        ];
        let usage = daily_usage(&points);
        // The first day has an intraday rise to compare; each later day sums
        // its own readings against the previous reading.
        assert_eq!(usage.len(), 3);
        assert_eq!(usage[0].date, "2026-01-01");
        assert_eq!(usage[0].used, 2.0);
        assert_eq!(usage[1].date, "2026-01-02");
        assert_eq!(usage[1].used, 3.0);
        assert_eq!(usage[2].date, "2026-01-03");
        assert_eq!(usage[2].used, 5.0);
    }

    #[test]
    fn a_renewal_is_not_negative_usage() {
        let points = vec![
            point("2026-01-01 09:00:00", 90.0),
            point("2026-01-02 09:00:00", 2.0),
            point("2026-01-03 09:00:00", 6.0),
        ];
        let usage = daily_usage(&points);
        assert_eq!(usage.len(), 1, "the reset day is skipped");
        assert_eq!(usage[0].date, "2026-01-03");
        assert_eq!(usage[0].used, 4.0);
    }

    #[test]
    fn a_day_of_window_spend_adds_the_rises() {
        let points = vec![
            point("2026-01-01 00:10:00", 20.0),
            point("2026-01-01 08:00:00", 24.0),
            // A renewal: the drop is not negative spend.
            point("2026-01-01 16:00:00", 21.0),
            point("2026-01-01 20:00:00", 22.5),
        ];

        assert!((window_day_spend(&points) - 5.5).abs() < 1e-9);
    }

    #[test]
    fn one_reading_has_no_window_spend() {
        assert_eq!(window_day_spend(&[]), 0.0);
        assert_eq!(window_day_spend(&[point("2026-01-01 10:00:00", 10.0)]), 0.0);
    }

    #[test]
    fn reads_the_pace_of_the_current_cycle() {
        // Ten points of usage in twenty-four hours, with half the window left.
        let points = vec![
            point("2026-01-01 00:00:00", 20.0),
            point("2026-01-01 12:00:00", 25.0),
            point("2026-01-02 00:00:00", 30.0),
        ];
        let rate = window_rate(&points, 3600).expect("a pace");
        assert!((rate.percent_per_hour - 10.0 / 24.0).abs() < 0.0001);
        assert!((rate.percent_per_day() - 10.0).abs() < 0.0001);
        assert!((rate.hours_left.expect("hours left") - 168.0).abs() < 0.0001);
        // Seventy points left at ten a day is a week of use, so an hour of
        // window is not the clock that ends it.
        assert!(!rate.runs_out_first());

        // A month of window is: a week of use runs out long before it does.
        let monthly = window_rate(&points, 30 * 24 * 3600).expect("a pace");
        assert!(monthly.runs_out_first());
    }

    #[test]
    fn a_reset_starts_the_cycle_over() {
        // The first two readings belong to a cycle that has ended; only what
        // followed the drop describes the pace now.
        let points = vec![
            point("2026-01-01 00:00:00", 80.0),
            point("2026-01-01 12:00:00", 95.0),
            point("2026-01-02 00:00:00", 2.0),
            point("2026-01-02 06:00:00", 8.0),
        ];
        let rate = window_rate(&points, 0).expect("a pace");
        assert!(
            (rate.percent_per_hour - 1.0).abs() < 0.0001,
            "6 points in 6 hours"
        );
        assert_eq!(rate.reset_in_sec, 0);
        assert!(
            !rate.runs_out_first(),
            "a window with no stated reset cannot run out first"
        );
    }

    #[test]
    fn folds_a_run_of_statuses_into_stretches() {
        let mut records = vec![
            record("2026-01-01 10:00:00", 100.0),
            record("2026-01-01 10:10:00", 99.0),
            record("2026-01-01 10:20:00", 98.0),
        ];
        records[1].service_status = "minor".to_owned();
        records[2].service_status = "unknown".to_owned();

        let spans = service_status_spans(&records);
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[0].status, "ok");
        assert_eq!(spans[0].readings, 1);
        assert_eq!(spans[1].status, "minor");
        assert_eq!(spans[2].status, "unknown");

        // The same status twice in a row is one stretch, not two.
        records[2].service_status = "minor".to_owned();
        let spans = service_status_spans(&records);
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[1].readings, 2);
    }

    #[test]
    fn availability_counts_only_readings_that_were_read() {
        let spans = vec![
            StatusSpan {
                status: "none".to_owned(),
                readings: 9,
            },
            StatusSpan {
                status: "major".to_owned(),
                readings: 1,
            },
            // Ten unreadable readings say nothing about the service, so they
            // neither count as downtime nor leave the window.
            StatusSpan {
                status: "unknown".to_owned(),
                readings: 10,
            },
        ];
        assert_eq!(availability_percent(&spans), Some(90.0));

        let all_unreadable = vec![StatusSpan {
            status: "unknown".to_owned(),
            readings: 4,
        }];
        assert_eq!(availability_percent(&all_unreadable), None);
        assert_eq!(availability_percent(&[]), None);
    }

    #[test]
    fn a_steady_window_has_no_pace_to_report() {
        let points = vec![
            point("2026-01-01 00:00:00", 40.0),
            point("2026-01-01 12:00:00", 40.0),
        ];
        assert_eq!(window_rate(&points, 600), None);
    }

    #[test]
    fn one_reading_is_not_a_pace() {
        assert_eq!(
            window_rate(&[point("2026-01-01 00:00:00", 10.0)], 600),
            None
        );
        assert_eq!(window_rate(&[], 600), None);
    }

    #[test]
    fn finds_the_cycle_start() {
        let day = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        // Billing day 1: the cycle starts this month.
        assert_eq!(cycle_start(day(2026, 3, 15), 1), day(2026, 3, 1));
        // Billing day 20: not reached yet, so the cycle began last month.
        assert_eq!(cycle_start(day(2026, 3, 15), 20), day(2026, 2, 20));
        assert_eq!(cycle_start(day(2026, 3, 25), 20), day(2026, 3, 20));
        // January wraps back into the previous year.
        assert_eq!(cycle_start(day(2026, 1, 5), 20), day(2025, 12, 20));
        // A billing day past the end of a month uses that month's last day.
        assert_eq!(cycle_start(day(2026, 3, 15), 31), day(2026, 2, 28));
        assert_eq!(cycle_start(day(2026, 4, 15), 31), day(2026, 3, 31));
        assert_eq!(cycle_start(day(2026, 5, 15), 31), day(2026, 4, 30));
        // And the date itself is honoured when the month is long enough.
        assert_eq!(cycle_start(day(2026, 1, 31), 31), day(2026, 1, 31));
        assert_eq!(cycle_start(day(2026, 3, 31), 31), day(2026, 3, 31));
    }

    #[test]
    fn cycle_end_spans_to_the_day_before_the_next_billing_date() {
        let day = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        assert_eq!(cycle_end(day(2026, 12, 12), 12), day(2027, 1, 11));
        assert_eq!(cycle_end(day(2026, 4, 1), 1), day(2026, 4, 30));
        assert_eq!(cycle_end(day(2026, 1, 31), 31), day(2026, 2, 27));
        assert_eq!(cycle_end(day(2026, 2, 28), 31), day(2026, 3, 30));
    }

    #[test]
    fn cycle_usages_splits_readings_by_billing_day_and_fills_idle_days() {
        let points = vec![
            SubscriptionPoint {
                timestamp: "2026-11-16 09:00:00".to_owned(),
                used: 10.0,
                cap: 100.0,
            },
            SubscriptionPoint {
                timestamp: "2026-11-16 12:00:00".to_owned(),
                used: 18.0,
                cap: 100.0,
            },
            SubscriptionPoint {
                timestamp: "2026-12-15 08:00:00".to_owned(),
                used: 2.0,
                cap: 100.0,
            },
            SubscriptionPoint {
                timestamp: "2026-12-17 10:00:00".to_owned(),
                used: 7.0,
                cap: 100.0,
            },
        ];
        let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        let cycles = cycle_usages(&points, 15, today);
        assert_eq!(cycles.len(), 2);
        assert_eq!(
            cycles[0].start,
            NaiveDate::from_ymd_opt(2026, 11, 15).unwrap()
        );
        assert_eq!(
            cycles[0].end,
            NaiveDate::from_ymd_opt(2026, 12, 14).unwrap()
        );
        assert!((cycles[0].total - 8.0).abs() < 1e-6);
        assert_eq!(cycles[0].days.len(), 30);
        assert_eq!(cycles[0].days[0].used, 0.0);
        assert!((cycles[0].days[1].used - 8.0).abs() < 1e-6);
        assert_eq!(
            cycles[1].start,
            NaiveDate::from_ymd_opt(2026, 12, 15).unwrap()
        );
        assert!((cycles[1].total - 5.0).abs() < 1e-6);
        assert_eq!(cycles[1].days.len(), 4);
        assert_eq!(cycles[1].days[1].used, 0.0);
        assert!((cycles[1].days[2].used - 5.0).abs() < 1e-6);
    }

    #[test]
    fn cycle_usages_returns_empty_for_fewer_than_two_readings() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        assert!(cycle_usages(&[], 1, today).is_empty());
        let one = vec![SubscriptionPoint {
            timestamp: "2026-12-18 10:00:00".to_owned(),
            used: 12.0,
            cap: 100.0,
        }];
        assert!(cycle_usages(&one, 1, today).is_empty());
    }

    #[test]
    fn csv_carries_a_header_and_escapes_values() {
        let mut item = record("2026-01-01 10:00:00", 12.5);
        item.currency = "C,N".to_owned();
        let csv = history_csv(&[item]);
        let mut lines = csv.lines();
        assert_eq!(
            lines.next().unwrap(),
            "timestamp,currency,total,topped,granted,service_status"
        );
        assert!(lines.next().unwrap().contains("\"C,N\""));
        assert!(csv.ends_with('\n'));
    }

    #[test]
    fn a_percent_keeps_decimals_only_when_it_has_some() {
        assert_eq!(format_percent(86.0), "86%");
        assert_eq!(format_percent(100.0), "100%");
        assert_eq!(format_percent(0.0), "0%");

        // What the Console meters can produce, and what the interface shows.
        assert_eq!(format_percent(70.428), "70.43%");
        assert_eq!(format_percent(41.5), "41.50%");
    }
}
