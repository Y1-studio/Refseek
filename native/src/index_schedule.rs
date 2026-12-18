//! Folder schedules belong to the catalog and are changed by its index worker.
use crate::{
    index_schedule_clock::next_daily,
    store::{Root, Stats},
    util::{Res, display_path, key, parse_json, save_json},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::ErrorKind,
    num::NonZeroU16,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const HOUR: i64 = 3600;
const RETRY_DELAY: Duration = Duration::from_secs(15 * 60);
pub(crate) const DEFAULT_HOURS: NonZeroU16 = NonZeroU16::new(24).unwrap();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimerMode {
    Off,
    Interval(NonZeroU16),
    Daily(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Schedule {
    pub hours: NonZeroU16,
    pub next: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_hour: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<i64>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self { hours: DEFAULT_HOURS, next: None, daily_hour: None, retry_at: None }
    }
}

impl Schedule {
    pub fn mode(self) -> TimerMode {
        if self.next.is_none() {
            TimerMode::Off
        } else if let Some(hour) = self.daily_hour {
            TimerMode::Daily(hour)
        } else {
            TimerMode::Interval(self.hours)
        }
    }
}

pub(crate) fn preview(schedule: Schedule, mode: TimerMode, now: i64) -> Res<Option<i64>> {
    if mode == schedule.mode() {
        return Ok(schedule.next.map(|next| next.max(schedule.retry_at.unwrap_or(next))));
    }
    match mode {
        TimerMode::Off => Ok(None),
        TimerMode::Interval(hours) => Ok(Some(run_after(now, hours))),
        TimerMode::Daily(hour) => next_daily(now, hour).map(Some),
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ScheduledResult {
    Complete,
    Cancelled,
    Failed,
}

pub(crate) type Schedules = BTreeMap<String, Schedule>;

pub(crate) struct ScheduleBook {
    file: PathBuf,
    pub entries: Schedules,
    retries: HashMap<String, Instant>,
    retry_save: Option<Instant>,
}

impl ScheduleBook {
    pub fn open(directory: &Path) -> Res<Self> {
        let file = directory.join("index-schedules.json");
        let mut entries: Schedules = match std::fs::read(&file) {
            Ok(bytes) => parse_json(&file, &bytes)?,
            Err(error) if error.kind() == ErrorKind::NotFound => Schedules::new(),
            Err(error) => return Err(format!("Cannot read indexing timers at {}: {error}", display_path(&file))),
        };
        let max_retry = now() + RETRY_DELAY.as_secs() as i64;
        for entry in entries.values_mut() {
            if entry.daily_hour.is_some_and(|hour| hour > 23)
                || entry.next.is_some_and(|stamp| time::OffsetDateTime::from_unix_timestamp(stamp).is_err())
            {
                return Err(format!("Invalid time in {}", display_path(&file)));
            }
            entry.retry_at = entry.retry_at.map(|stamp| stamp.min(max_retry));
        }
        Ok(Self { file, entries, retries: HashMap::new(), retry_save: None })
    }

    fn save(&mut self, entries: Schedules) -> Res<bool> {
        if self.entries == entries {
            return Ok(false);
        }
        save_json(&self.file, &entries)?;
        self.entries = entries;
        self.retry_save = None;
        Ok(true)
    }

    pub fn edit(&mut self, path: &Path, mode: TimerMode, now: i64) -> Res<bool> {
        let id = key(path);
        let mut entries = self.entries.clone();
        let previous = entries.get(&id).copied().unwrap_or_default();
        if previous.mode() == mode {
            return Ok(false);
        }
        let mut schedule = Schedule { next: preview(previous, mode, now)?, retry_at: None, ..previous };
        match mode {
            TimerMode::Off => {}
            TimerMode::Interval(hours) => {
                schedule.hours = hours;
                schedule.daily_hour = None;
            }
            TimerMode::Daily(hour) => schedule.daily_hour = Some(hour),
        }
        entries.insert(id.clone(), schedule);
        let saved = self.save(entries)?;
        self.retries.remove(&id);
        Ok(saved)
    }

    pub fn completed(&mut self, stats: &Stats, now: i64) -> Res<bool> {
        if stats.cancelled || stats.error.is_some() || stats.incomplete || stats.failed != 0 {
            return Ok(false);
        }
        let id = key(&stats.root);
        let Some(schedule) = self.entries.get(&id).copied() else {
            return Ok(false);
        };
        match schedule.mode() {
            TimerMode::Off => Ok(false),
            TimerMode::Interval(hours) => self.advance(id, schedule, run_after(now, hours)),
            TimerMode::Daily(hour) if schedule.next.is_some_and(|due| due <= now) => {
                self.advance(id, schedule, next_daily(now, hour)?)
            }
            TimerMode::Daily(_) => Ok(false),
        }
    }

    pub fn scheduled_result(&mut self, path: &Path, now: i64, result: ScheduledResult) -> Res<bool> {
        let id = key(path);
        let Some(schedule) = self.entries.get(&id).copied() else { return Ok(false); };
        let Some(due) = schedule.next else { return Ok(false); };
        // Install a cooldown even when persisting a failure or advancing a completed run fails.
        self.retries.insert(id.clone(), Instant::now() + RETRY_DELAY);
        if matches!(result, ScheduledResult::Failed) {
            let mut entries = self.entries.clone();
            entries.insert(id, Schedule { retry_at: Some(now + RETRY_DELAY.as_secs() as i64), ..schedule });
            return self.save_runtime_change(entries);
        }
        let next = match schedule.mode() {
            TimerMode::Off => return Ok(false),
            TimerMode::Interval(hours) => run_after(now, hours),
            TimerMode::Daily(hour) => next_daily(now.max(due), hour)?,
        };
        self.advance(id, schedule, next)
    }

    fn advance(&mut self, id: String, schedule: Schedule, next: i64) -> Res<bool> {
        let mut entries = self.entries.clone();
        entries.insert(id.clone(), Schedule { next: Some(next), retry_at: None, ..schedule });
        self.retries.remove(&id);
        self.save_runtime_change(entries)
    }

    fn save_runtime_change(&mut self, entries: Schedules) -> Res<bool> {
        match self.save(entries.clone()) {
            Ok(saved) => Ok(saved),
            Err(error) => {
                // Keep a completed run or its retry delay in effect while
                // recovering from a temporarily locked timer file.
                self.entries = entries;
                self.retry_save = Some(Instant::now() + Duration::from_secs(15));
                Err(error)
            }
        }
    }

    pub fn detach(&mut self, path: &Path) -> Res<Option<Schedule>> {
        let id = key(path);
        let mut entries = self.entries.clone();
        let previous = entries.remove(&id);
        if previous.is_some() {
            self.save(entries)?;
        }
        Ok(previous)
    }

    pub fn restore(&mut self, path: &Path, schedule: Schedule) -> Res<bool> {
        let mut entries = self.entries.clone();
        entries.insert(key(path), schedule);
        self.save(entries)
    }

    pub fn check_before_run(&mut self, path: &Path) -> Res<()> {
        // Avoid starting an automatic scan when its next run cannot be saved.
        if let Err(error) = save_json(&self.file, &self.entries) {
            self.retries.insert(key(path), Instant::now() + RETRY_DELAY);
            return Err(error);
        }
        self.retry_save = None;
        Ok(())
    }

    pub fn flush_pending(&mut self, shutting_down: bool) -> Res<()> {
        if !self.retry_save.is_some_and(|retry| shutting_down || Instant::now() >= retry) {
            return Ok(());
        }
        match save_json(&self.file, &self.entries) {
            Ok(()) => {
                self.retry_save = None;
                Ok(())
            }
            Err(error) => {
                self.retry_save = Some(Instant::now() + RETRY_DELAY);
                Err(error)
            }
        }
    }

    pub fn retain_roots(&mut self, roots: &[Root]) -> Res<bool> {
        if self.entries.is_empty() {
            return Ok(false);
        }
        let current: HashSet<_> = roots.iter().map(|root| key(&root.info.path)).collect();
        let mut entries = self.entries.clone();
        entries.retain(|id, _| current.contains(id));
        self.retries.retain(|id, _| current.contains(id));
        self.save(entries)
    }

    pub fn due(&self, roots: &[Root], now: i64, available: impl Fn(&Path) -> bool) -> Option<PathBuf> {
        let tick = Instant::now();
        let (path, _, _) = roots.iter().filter_map(|root| {
            let path = &root.info.path;
            let id = key(path);
            let schedule = self.entries.get(&id)?;
            let due = schedule.next?;
            (due <= now && schedule.retry_at.is_none_or(|retry| now >= retry)
                && self.retries.get(&id).is_none_or(|retry| tick >= *retry) && available(path))
                .then_some((path, id, due))
        }).min_by(|left, right| (left.2, &left.1).cmp(&(right.2, &right.1)))?;
        Some(path.clone())
    }
}

pub(crate) fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

pub(crate) fn run_after(start: i64, hours: NonZeroU16) -> i64 {
    start.saturating_add(i64::from(hours.get()) * HOUR)
}

pub(crate) fn hour_label(hour: u8) -> String {
    let clock_hour = (hour + 11) % 12 + 1;
    let period = if hour < 12 { "AM" } else { "PM" };
    format!("{clock_hour}:00 {period}")
}

pub(crate) fn countdown(target: i64, now: i64) -> String {
    if target <= now {
        return "Due for indexing".into();
    }
    let minutes = target.saturating_sub(now).saturating_add(59) / 60;
    let hours = minutes / 60;
    let minutes = minutes % 60;
    match (hours, minutes) {
        (0, _) => format!("{minutes} min from now"),
        (1, 0) => "1 hour from now".into(),
        (_, 0) => format!("{hours} hours from now"),
        (1, _) => format!("1 hour {minutes} min from now"),
        (_, _) => format!("{hours} hours {minutes} min from now"),
    }
}

pub(crate) fn local_time(target: i64, now: i64) -> String {
    let (Some((date, hour, minute, local)), Some((today, _, _, _))) =
        (local_parts(target), local_parts(now))
    else {
        return "Next update time unavailable".into();
    };
    let day = if date == today {
        "Today".into()
    } else if today.next_day() == Some(date) {
        "Tomorrow".into()
    } else if date.year() != today.year() {
        let month = date.month().to_string();
        format!("{:.3} {:02}, {}", month, date.day(), date.year())
    } else {
        let weekday = date.weekday().to_string();
        let month = date.month().to_string();
        format!("{:.3}, {:.3} {:02}", weekday, month, date.day())
    };
    let clock_hour = (hour + 11) % 12 + 1;
    let period = if hour < 12 { "AM" } else { "PM" };
    let zone = if local { "" } else { " UTC" };
    format!("{day} at {clock_hour}:{minute:02} {period}{zone}")
}

fn local_parts(stamp: i64) -> Option<(time::Date, u8, u8, bool)> {
    if let Ok(local) = crate::index_schedule_clock::local_date_time(stamp) {
        return Some((local.date(), local.hour(), local.minute(), true));
    }
    let utc = time::OffsetDateTime::from_unix_timestamp(stamp).ok()?;
    Some((utc.date(), utc.hour(), utc.minute(), false))
}
