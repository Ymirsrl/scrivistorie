//! Calendari inventati e date della storia (vedi `docs/calendari.md`).
//!
//! Un calendario è un elemento dello spazio di tipo `calendario`: mesi (nome e giorni), ere
//! (nome e anno d'inizio), ore al giorno. Uno è il **fondamentale**: i suoi giorni sono l'asse
//! del tempo dello spazio. Gli altri (aggiuntivi) cominciano in un anno del fondamentale e
//! contano i giorni a modo loro, con i loro nomi: una data di un calendario aggiuntivo diventa
//! un punto dell'asse contando i giorni dal suo inizio. Niente anni bisestili: ogni anno di un
//! calendario ha gli stessi giorni.
//!
//! Una data della storia (campo di genere `story_date`) è `{"calendario", "anno", "mese",
//! "giorno", "ora"}`: senza `calendario` vale il fondamentale. Un paragrafo prende una data nel
//! campo interno `date_paragrafi` del suo elemento: `{"<id del blocco>": <data>}`.

use std::collections::{BTreeMap, HashMap};

use cs_model::{plain_text, Block, BlockKind, Uuid};
use cs_schema::FieldKind;
use serde::Serialize;
use serde_json::{json, Value};

use crate::{lock, Actor, Core, CoreError, Op, Permission, Result};

/// The element type of the calendars of a space: `"calendario"`.
///
/// Objects with this type key are the calendars of the space; the index filter is applied
/// when building a `SpaceCalendars` (see `Core::calendars`).
pub const CALENDAR_TYPE: &str = "calendario";
/// The internal field holding the paragraph dates of an element: `"date_paragrafi"`.
///
/// Its value is an object mapping the id of each dated block to a `StoryDate` value. It is
/// internal: [`is_internal_field`] keeps it out of the fields shown to the app.
pub const BLOCK_DATES_FIELD: &str = "date_paragrafi";
/// The date of the whole element, «Quando»: `"quando"`.
///
/// Declared by the types of the core; for the other types the app offers it all the same,
/// and any value is a `StoryDate`.
pub const OBJECT_DATE_FIELD: &str = "quando";

/// Whether the app keeps the field for itself (`key` is not shown among the other fields).
///
/// At the moment only [`BLOCK_DATES_FIELD`] (`date_paragrafi`) is internal; these fields are
/// never listed as ordinary fields of the element.
pub fn is_internal_field(key: &str) -> bool {
    key == BLOCK_DATES_FIELD
}

/// The months of the Gregorian calendar (no leap years), for the calendars without valid months.
const GREGORIAN: [(&str, u32); 12] = [
    ("gennaio", 31),
    ("febbraio", 28),
    ("marzo", 31),
    ("aprile", 30),
    ("maggio", 31),
    ("giugno", 30),
    ("luglio", 31),
    ("agosto", 31),
    ("settembre", 30),
    ("ottobre", 31),
    ("novembre", 30),
    ("dicembre", 31),
];

/// A month of a calendar: its name and how many days it has.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Month {
    /// The name of the month, as it is written in dates («Brumaio»).
    pub name: String,
    /// How many days the month has in any year (no leap years: every year is the same).
    pub days: u32,
}

/// An era of a calendar: a span of years with its own counting and name.
///
/// The eras of a calendar are kept sorted by `start`; `Calendar::year_text` shows a year
/// with the latest era it falls into.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Era {
    /// The name of the era, as it is shown («Seconda Era»).
    pub name: String,
    /// The calendar year (absolute) in which the era begins: it becomes the epoch, year 1 of
    /// the era.
    pub start: i64,
}

/// A calendar, read from the fields of its element.
///
/// A calendar defines months (name and days), eras (name and starting year) and the hours in
/// a day. One calendar per family is the **fundamental**: its days are the axis of time; the
/// additional calendars count their days from the year of the fundamental in which they begin
/// (see the module documentation).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Calendar {
    /// The id of the calendar element.
    pub id: Uuid,
    /// The title of the element (a fallback name when empty).
    pub name: String,
    /// Whether this is the fundamental calendar: the parent in the tree is not a calendar.
    pub fundamental: bool,
    /// The parent in the tree: a calendar for an additional one, the scope for a fundamental.
    pub parent: Option<Uuid>,
    /// The months of the year, in order (at least one: without any valid line, the
    /// Gregorian months).
    pub months: Vec<Month>,
    /// The eras, sorted by their starting year.
    pub eras: Vec<Era>,
    /// The hours in a day (at least 1); the hour of a date is always less than this.
    pub hours: u32,
    /// The number of the first year of the calendar.
    pub first_year: i64,
    /// Only for the fundamental: the last year it covers (`None`: open-ended).
    pub last_year: Option<i64>,
    /// For an additional calendar: the fundamental year in which it begins.
    pub start: Option<i64>,
    /// For an additional calendar: the last fundamental year it covers (`None`: open-ended).
    pub end: Option<i64>,
    /// Problems found in the definition (month lines unread, missing start year…).
    pub warnings: Vec<String>,
}

impl Calendar {
    /// The number of days in a year of this calendar: the sum of the days of all its months,
    /// at least 1.
    ///
    /// The minimum of 1 matters for a calendar with no months (or only zero-day ones), so the
    /// axis of time stays well-defined.
    fn year_len(&self) -> i64 {
        self.months.iter().fold(0i64, |s, m| s.saturating_add(i64::from(m.days))).max(1)
    }

    /// The days before the given 1-based `month` since the start of the year.
    ///
    /// A `month` of 1 has offset 0; an out-of-range month counts the months that exist,
    /// without error (the check happens on the full date, in `check`).
    fn month_offset(&self, month: u32) -> i64 {
        self.months.iter().take(month.saturating_sub(1) as usize).fold(0i64, |s, m| s.saturating_add(i64::from(m.days)))
    }

    /// The name of the given 1-based `month`, as it is read out loud.
    ///
    /// If the month does not exist a localized fallback («mese N») is returned instead, so a
    /// wrong month in a date still shows something understandable.
    fn month_name(&self, month: u32) -> String {
        (month as usize).checked_sub(1).and_then(|i| self.months.get(i)).map_or_else(|| cs_i18n::tr!("core-mese", month = month), |m| m.name.clone())
    }

    /// The year as it is shown: the plain number, or the year within its era with the era
    /// name («312 (Seconda Era)») when the year falls in one.
    ///
    /// The era shown is the latest one whose `start` is at or before the year.
    pub fn year_text(&self, year: i64) -> String {
        match self.eras.iter().rev().find(|e| e.start <= year) {
            Some(e) => format!("{} ({})", year.saturating_sub(e.start).saturating_add(1), e.name),
            None => year.to_string(),
        }
    }

    /// Checks a date against this calendar: the month exists, the day fits it, the hour is
    /// less than the hours of a day, and the year is inside the years covered (`first_year`
    /// to `last_year` for the fundamental).
    ///
    /// Returns an error string (already localized) describing the first problem found, or
    /// `Ok(())` if the date is valid. The parts left `None` in the date are not checked.
    fn check(&self, d: &StoryDate) -> std::result::Result<(), String> {
        if d.year.unsigned_abs() > NUMERO_MAX.unsigned_abs() {
            return Err(cs_i18n::tr!("core-numero-fuori-scala", max = NUMERO_MAX));
        }
        if let Some(m) = d.month {
            let Some(month) = (m as usize).checked_sub(1).and_then(|i| self.months.get(i)) else {
                return Err(cs_i18n::tr!("core-ha-mesi", v0 = self.name, v1 = self.months.len()));
            };
            if let Some(g) = d.day {
                if g > month.days {
                    return Err(cs_i18n::tr!("core-ha-giorni", v0 = month.name, v1 = month.days));
                }
            }
        }
        if let Some(h) = d.hour {
            if !h.is_finite() || h < 0.0 {
                return Err(cs_i18n::tr!("core-ora-non-valida"));
            }
            if h >= f64::from(self.hours) {
                return Err(cs_i18n::tr!("core-giorno-ha-ore", v0 = self.name, v1 = self.hours));
            }
        }
        if d.year < self.first_year {
            return Err(cs_i18n::tr!("core-comincia-nell-anno", v0 = self.name, v1 = self.year_text(self.first_year)));
        }
        if let Some(l) = self.last_year.filter(|_| self.fundamental) {
            if d.year > l {
                return Err(cs_i18n::tr!("core-finisce-nell-anno", v0 = self.name, v1 = self.year_text(l)));
            }
        }
        Ok(())
    }

    /// The days from the first day of this calendar to the date `d`, fractional by the time
    /// of day.
    ///
    /// Only the day parts of `d` count: a date with only the year lands on the first day of
    /// that year. The calendar is not validated here, and dates before the first year give a
    /// negative result.
    fn days(&self, d: &StoryDate) -> f64 {
        // Aritmetica che satura: una data già nel file, con numeri al limite, non va in overflow (F8).
        let mut days = d.year.saturating_sub(self.first_year).saturating_mul(self.year_len());
        if let Some(m) = d.month {
            days = days.saturating_add(self.month_offset(m));
        }
        if let Some(g) = d.day {
            days = days.saturating_add(i64::from(g) - 1);
        }
        days as f64 + d.hour.map_or(0.0, |h| h / f64::from(self.hours.max(1)))
    }

    /// The (full) date `days` days after the first day of this calendar, with the fractional
    /// part as the time of day.
    ///
    /// It is the inverse of `days`: a point placed on the axis by `days` comes back as a
    /// `StoryDate` of this calendar (its id included). Points before the first day or beyond
    /// the last month give an out-of-range year, which the caller must check.
    pub(crate) fn date_at(&self, days: f64) -> StoryDate {
        let whole = days.floor() as i64;
        let len = self.year_len();
        let year = self.first_year.saturating_add(whole.div_euclid(len));
        let mut rest = whole.rem_euclid(len);
        let mut month = 1u32;
        for (i, m) in self.months.iter().enumerate() {
            if rest < i64::from(m.days) {
                month = i as u32 + 1;
                break;
            }
            rest -= i64::from(m.days);
        }
        let hour = (days - whole as f64) * f64::from(self.hours);
        StoryDate {
            calendar: Some(self.id),
            year,
            month: Some(month),
            day: Some(rest as u32 + 1),
            hour: (hour > 0.001).then_some((hour * 100.0).round() / 100.0),
        }
    }

    /// The date `d` as it reads, in the words of this calendar: «3 Brumaio 312 (Seconda
    /// Era), ore 18».
    ///
    /// Missing parts are left out (a year-only date shows just the year, with the era); the
    /// time, when present, is shown in hours and minutes. It never panics and always returns
    /// a readable string, even for dates outside the calendar.
    pub fn show(&self, d: &StoryDate) -> String {
        let mut s = String::new();
        if let Some(m) = d.month {
            if let Some(g) = d.day {
                s.push_str(&format!("{g} "));
            }
            s.push_str(&self.month_name(m));
            s.push(' ');
        }
        s.push_str(&self.year_text(d.year));
        if let Some(h) = d.hour {
            // Arrotondando, i minuti non arrivano a 60 («18:60»).
            let (hh, mm) = (h.floor() as i64, (((h - h.floor()) * 60.0).round() as i64).min(59));
            if mm == 0 {
                s.push_str(&cs_i18n::tr!("core-ore", hh = hh));
            } else {
                s.push_str(&cs_i18n::tr!("core-ore-2", hh = hh, mm = format!("{:02}", mm)));
            }
        }
        s
    }

    /// Reads a hand-written date: «3 Brumaio 312», «Brumaio 312», «312», «312 della Seconda
    /// Era», «2/3/312», with the time at the end («ore 18», «18:30»).
    ///
    /// Era and month names are matched case-insensitively, the longest name first; with an
    /// era the year is turned into the absolute calendar year. The date is validated against
    /// this calendar before returning; on failure the error string is localized and tells
    /// what was not understood.
    pub fn parse(&self, text: &str) -> std::result::Result<StoryDate, String> {
        let original = text.trim();
        let mut t = format!(" {} ", original.to_lowercase().replace([',', ';'], " ").replace(['\'', '’'], "' "));
        // L'era, poi il mese: il nome più lungo per primo («Seconda Era» prima di «Era»).
        let mut era: Option<&Era> = None;
        let mut eras: Vec<&Era> = self.eras.iter().collect();
        eras.sort_by_key(|e| std::cmp::Reverse(e.name.len()));
        for e in eras {
            let n = format!(" {} ", e.name.to_lowercase());
            if let Some(i) = t.find(&n) {
                t.replace_range(i..i + n.len(), " ");
                era = Some(e);
                break;
            }
        }
        let mut month: Option<u32> = None;
        let mut months: Vec<(usize, &Month)> = self.months.iter().enumerate().collect();
        months.sort_by_key(|(_, m)| std::cmp::Reverse(m.name.len()));
        for (i, m) in months {
            let n = format!(" {} ", m.name.to_lowercase());
            if let Some(p) = t.find(&n) {
                t.replace_range(p..p + n.len(), " ");
                month = Some(i as u32 + 1);
                break;
            }
        }
        // L'ora: «ore 18», «alle 18:30», «18:30».
        let mut hour: Option<f64> = None;
        let mut words: Vec<String> = Vec::new();
        let mut hour_next = false;
        for w in t.split_whitespace() {
            match w {
                "della" | "dell" | "dell'" | "del" | "di" | "anno" | "il" | "l'" | "nel" | "era" if era.is_some() || w != "era" => continue,
                "ore" | "alle" | "h" => {
                    hour_next = true;
                    continue;
                }
                _ => {}
            }
            let w = w.trim_start_matches("dell'").trim_start_matches("l'");
            if let Some((a, b)) = w.split_once(':') {
                let (a, b) = (a.parse::<f64>(), b.parse::<f64>());
                if let (Ok(a), Ok(b)) = (a, b) {
                    hour = Some(a + b / 60.0);
                    continue;
                }
            }
            if hour_next {
                hour = Some(w.parse::<f64>().map_err(|_| cs_i18n::tr!("core-non-ora", w = w))?);
                hour_next = false;
                continue;
            }
            words.push(w.to_owned());
        }
        let num = |s: &str| s.parse::<i64>().map_err(|_| cs_i18n::tr!("core-non-capisco", original = original, s = s));
        // Mese e giorno: un numero che non sta in `u32` non si tronca in uno valido (F8).
        let piccolo = |s: &str| u32::try_from(num(s)?).map_err(|_| cs_i18n::tr!("core-non-capisco", original = original, s = s));
        let (mut year, mut m, mut day): (i64, Option<u32>, Option<u32>);
        match (month, words.as_slice()) {
            (Some(mm), [y]) => (year, m, day) = (num(y)?, Some(mm), None),
            (Some(mm), [g, y]) => (year, m, day) = (num(y)?, Some(mm), Some(piccolo(g)?)),
            (Some(mm), [g, y, h]) if hour.is_none() => {
                hour = Some(h.parse::<f64>().map_err(|_| cs_i18n::tr!("core-non-ora-2", h = h))?);
                (year, m, day) = (num(y)?, Some(mm), Some(piccolo(g)?));
            }
            (None, [one]) if one.contains(['/', '-', '.']) && !one.starts_with('-') => {
                let parts: Vec<&str> = one.split(['/', '-', '.']).collect();
                match parts.as_slice() {
                    [mm, y] => (year, m, day) = (num(y)?, Some(piccolo(mm)?), None),
                    [g, mm, y] => (year, m, day) = (num(y)?, Some(piccolo(mm)?), Some(piccolo(g)?)),
                    _ => return Err(cs_i18n::tr!("core-non-data", original = original)),
                }
            }
            (None, [one, h]) if one.contains(['/', '.']) && hour.is_none() => {
                let parts: Vec<&str> = one.split(['/', '.']).collect();
                let [g, mm, y] = parts.as_slice() else { return Err(cs_i18n::tr!("core-non-data", original = original)) };
                (year, m, day) = (num(y)?, Some(piccolo(mm)?), Some(piccolo(g)?));
                hour = Some(h.parse::<f64>().map_err(|_| cs_i18n::tr!("core-non-ora-2", h = h))?);
            }
            (None, [y]) => (year, m, day) = (num(y)?, None, None),
            (_, []) => return Err(cs_i18n::tr!("core-manca-anno", original = original)),
            _ => return Err(cs_i18n::tr!("core-non-capisco-data-scrivi-esempio", original = original, v1 = self.month_name(1), v2 = self.first_year.max(1))),
        }
        if let Some(e) = era {
            year = e.start.saturating_add(year).saturating_sub(1);
        }
        if m == Some(0) || day == Some(0) {
            return Err(cs_i18n::tr!("core-mesi-giorni-contano-1"));
        }
        if hour.is_some() && day.is_none() {
            m = m.or(Some(1));
            day = Some(1);
        }
        let d = StoryDate { calendar: Some(self.id), year, month: m, day, hour };
        self.check(&d)?;
        Ok(d)
    }
}

/// A story date, read from the file.
///
/// A date is a point on the axis of a family: `year` is always present, while `month`, `day`
/// and `hour` are optional — a year-only or month-only date is legal and covers its whole
/// span. `hour` is fractional (hours and minutes) and less than the hours of a day.
#[derive(Clone, Debug, PartialEq)]
pub struct StoryDate {
    /// The calendar of the date; `None` means the fundamental one.
    pub calendar: Option<Uuid>,
    /// The year of the calendar (always present).
    pub year: i64,
    /// The 1-based month, if the date has one.
    pub month: Option<u32>,
    /// The 1-based day, if the date has one.
    pub day: Option<u32>,
    /// The fractional hour (0 ≤ hour < hours of a day), if the date has a time.
    pub hour: Option<f64>,
}

impl StoryDate {
    /// Reads a story date from a JSON value: the value is normalized through the schema
    /// first, then its fields (`calendario`, `anno`, `mese`, `giorno`, `ora`) are read.
    ///
    /// Returns `None` when the value is not a valid story date or misses the year.
    pub fn from_value(v: &Value) -> Option<StoryDate> {
        let v = cs_schema::normalize_value(&FieldKind::StoryDate, v).ok().flatten()?;
        let n = |k: &str| v.get(k).and_then(Value::as_i64);
        // Mese e giorno fuori da `u32` non si troncano: la data non è valida.
        let piccolo = |k: &str| n(k).map(|x| u32::try_from(x).ok()).map_or(Some(None), |x| x.map(Some));
        Some(StoryDate {
            calendar: v.get("calendario").and_then(Value::as_str).and_then(|s| s.parse().ok()),
            year: n("anno")?,
            month: piccolo("mese")?,
            day: piccolo("giorno")?,
            hour: v.get("ora").and_then(Value::as_f64),
        })
    }

    /// Serializes this date to the plain JSON value for the file, omitting the `calendario`
    /// field when it is the fundamental one.
    ///
    /// `fundamental` is the id of the fundamental calendar (from `Calendars::fundamental`); an
    /// hour without a fraction is written as an integer and the result is normalized again
    /// through the schema, so it should always be a valid story date value.
    pub fn to_value(&self, fundamental: Option<Uuid>) -> Value {
        let mut m = serde_json::Map::new();
        if let Some(c) = self.calendar.filter(|c| Some(*c) != fundamental) {
            m.insert("calendario".into(), Value::from(c.to_string()));
        }
        m.insert("anno".into(), json!(self.year));
        if let Some(x) = self.month {
            m.insert("mese".into(), json!(x));
        }
        if let Some(x) = self.day {
            m.insert("giorno".into(), json!(x));
        }
        if let Some(h) = self.hour {
            m.insert("ora".into(), if h.fract() == 0.0 { json!(h as i64) } else { json!((h * 100.0).round() / 100.0) });
        }
        cs_schema::normalize_value(&FieldKind::StoryDate, &Value::Object(m)).ok().flatten().unwrap_or(Value::Null)
    }
}

/// The calendars of a family of a space (a fundamental one and its additional ones).
///
/// This is not the whole set of the calendars of a space: a space may have several families, each
/// with its own `Calendars` (see `SpaceCalendars`).
#[derive(Clone, Debug, Default)]
pub struct Calendars {
    /// The calendars of the family; the fundamental one is `list[0]` as built.
    pub list: Vec<Calendar>,
}

impl Calendars {
    /// The fundamental calendar of the family, if there is one: the calendar whose parent in
    /// the tree is not a calendar.
    ///
    /// Returns `None` only when the family has no calendars at all (an empty `list`).
    pub fn fundamental(&self) -> Option<&Calendar> {
        self.list.iter().find(|c| c.fundamental)
    }

    /// The calendar with the given id; for `None`, the fundamental one.
    ///
    /// This is the lookup used when placing a date: a `StoryDate` without a calendar resolves
    /// to the fundamental. `None` when the id is not part of this family.
    pub fn get(&self, id: Option<Uuid>) -> Option<&Calendar> {
        match id {
            None => self.fundamental(),
            Some(id) => self.list.iter().find(|c| c.id == id),
        }
    }

    /// Where the calendar `cal` begins on the axis of its family: the days from the first day
    /// of the fundamental.
    ///
    /// For the fundamental itself (or when there is no fundamental) the origin is 0; for an
    /// additional calendar it is the days from the start of the fundamental to the calendar's
    /// own start year (its `start`, or the fundamental's `first_year` when missing).
    pub(crate) fn origin(&self, cal: &Calendar) -> f64 {
        match (cal.fundamental, self.fundamental()) {
            (true, _) | (_, None) => 0.0,
            (false, Some(f)) => cal.start.unwrap_or(f.first_year).saturating_sub(f.first_year).saturating_mul(f.year_len()) as f64,
        }
    }

    /// The point of the axis for a date `d`: the origin of its calendar plus its days.
    ///
    /// Returns an error string when the calendar is not known, the date is not valid in it,
    /// or (for an additional calendar) the point falls after its `end`. This is the check
    /// the API runs on every story date value.
    pub fn position(&self, d: &StoryDate) -> std::result::Result<f64, String> {
        let cal = self.get(d.calendar).ok_or_else(|| match d.calendar {
            None => cs_i18n::tr!("core-nello-spazio-non-c-calendario"),
            Some(_) => cs_i18n::tr!("core-calendario-questa-data-non-c"),
        })?;
        cal.check(d)?;
        let pos = self.origin(cal) + cal.days(d);
        if let (false, Some(f), Some(end)) = (cal.fundamental, self.fundamental(), cal.end) {
            let last = end.saturating_add(1).saturating_sub(f.first_year).saturating_mul(f.year_len()) as f64;
            if pos >= last {
                return Err(cs_i18n::tr!("core-copre-fino-all-anno", v0 = cal.name, end = end, v2 = f.name));
            }
        }
        Ok(pos)
    }

    /// The axis position of a date read from a JSON value (see [`StoryDate::from_value`]),
    /// valid and inside the years covered.
    ///
    /// `None` when the value is not a story date, the date is invalid, or its position does
    /// not exist.
    pub fn position_of_value(&self, v: &Value) -> Option<f64> {
        StoryDate::from_value(v).and_then(|d| self.position(&d).ok())
    }

    /// The date in its own calendar (`Calendar::show`), as it reads.
    ///
    /// `None` only when the date's calendar is not part of this family.
    pub fn show(&self, d: &StoryDate) -> Option<String> {
        self.get(d.calendar).map(|c| c.show(d))
    }

    /// The date read from a JSON value, in its own calendar, as it reads.
    ///
    /// `None` when the value is not a story date or its calendar is not in this family.
    pub fn show_value(&self, v: &Value) -> Option<String> {
        StoryDate::from_value(v).and_then(|d| self.show(&d))
    }

    /// The point `pos` of the axis as a date in the calendar `cal` (fundamental included),
    /// if `cal` covers it: `None` before its origin or after its `end` (for an additional
    /// one).
    ///
    /// The `end` of the calendar, if any, is compared in fundamental years, so a point right
    /// at the boundary of the period covered is excluded.
    pub fn date_in(&self, cal: &Calendar, pos: f64) -> Option<StoryDate> {
        let days = pos - self.origin(cal);
        if days < 0.0 {
            return None;
        }
        let d = cal.date_at(days);
        if let (false, Some(end)) = (cal.fundamental, cal.end) {
            let f = self.fundamental()?;
            if pos >= end.saturating_add(1).saturating_sub(f.first_year).saturating_mul(f.year_len()) as f64 {
                return None;
            }
        }
        Some(d)
    }

    /// A hand-written date in the calendar `cal` (`None`: the fundamental one) as a JSON
    /// value for the file.
    ///
    /// Empty text returns `Ok(None)`; otherwise the calendar is looked up (an error when it
    /// is unknown or no calendar exists yet), the text is parsed and checked against the
    /// family (`position`), and the date is serialized with the calendar always present.
    pub fn parse(&self, cal: Option<Uuid>, text: &str) -> std::result::Result<Option<Value>, String> {
        if text.trim().is_empty() {
            return Ok(None);
        }
        let c = self.get(cal).ok_or_else(|| {
            if self.list.is_empty() {
                cs_i18n::tr!("core-nello-spazio-non-c-ancora")
            } else {
                cs_i18n::tr!("core-calendario-sconosciuto")
            }
        })?;
        let d = c.parse(text)?;
        self.position(&d)?;
        Ok(Some(d.to_value(None)))
    }

    /// Checks a `StoryDate` value already in the file form (from the API) against the family:
    /// a valid date inside the years covered by its calendar.
    ///
    /// Returns an error string (localized) when the value is not a story date or the date is
    /// not valid.
    pub fn check_value(&self, v: &Value) -> std::result::Result<(), String> {
        let d = StoryDate::from_value(v).ok_or(cs_i18n::tr!("core-data-storia-non-valida"))?;
        self.position(&d).map(|_| ())
    }
}

/// A fundamental calendar with its additional ones (the calendars under it in the tree): an
/// axis of time.
///
/// The family applies to the siblings of the fundamental and to everything below them — the
/// **scope**: the parent of the fundamental, or the whole space if the fundamental is at the
/// top.
#[derive(Clone, Debug, Default)]
pub struct Family {
    /// The id of the fundamental calendar.
    pub fundamental: Uuid,
    /// The element that contains the fundamental; `None`: at the top of the space.
    pub scope: Option<Uuid>,
    /// The title of the scope («Condizionati»), or empty when the family is at the top of
    /// the space.
    pub scope_title: String,
    /// The calendars of the family (fundamental and additional).
    pub calendars: Calendars,
}

impl Family {
    /// The name of the fundamental calendar of the family, or an empty string when there is
    /// none.
    pub fn name(&self) -> String {
        self.calendars.fundamental().map(|c| c.name.clone()).unwrap_or_default()
    }

    /// The name of the family together with its scope («Condizionati»), to tell families in
    /// different scopes apart: `name (scope)`, or just `name` when the family is at the top
    /// of the space.
    pub fn label(&self) -> String {
        if self.scope_title.is_empty() {
            self.name()
        } else {
            format!("{} ({})", self.name(), self.scope_title)
        }
    }
}

/// All the calendars of a space, by family: each `Family` is a fundamental calendar with its
/// additional ones.
#[derive(Clone, Debug, Default)]
pub struct SpaceCalendars {
    /// The families of the space, in order of creation of their fundamental.
    pub families: Vec<Family>,
}

impl SpaceCalendars {
    /// Whether there are no families, and therefore no calendars, in the space.
    pub fn is_empty(&self) -> bool {
        self.families.is_empty()
    }

    /// The family that a calendar with the given id belongs to, if any.
    pub fn family_of(&self, calendar: Uuid) -> Option<&Family> {
        self.families.iter().find(|f| f.calendars.list.iter().any(|c| c.id == calendar))
    }

    /// The index in `families` of the family that owns the given calendar, if it is listed.
    pub fn family_index_of(&self, calendar: Uuid) -> Option<usize> {
        self.families.iter().position(|f| f.calendars.list.iter().any(|c| c.id == calendar))
    }

    /// The calendar with the given id, searching across all the families of the space.
    pub fn calendar(&self, id: Uuid) -> Option<&Calendar> {
        self.families.iter().flat_map(|f| f.calendars.list.iter()).find(|c| c.id == id)
    }

    /// The family of a date `d`: the family of its calendar, or the `default` family when the
    /// date has no calendar.
    ///
    /// The `default` is the family that applies to the element (dates written before the
    /// project had calendars carry none); it stays as `None` when the caller has none.
    pub fn resolve<'a>(&'a self, d: &StoryDate, default: Option<&'a Family>) -> Option<&'a Family> {
        match d.calendar {
            Some(c) => self.family_of(c),
            None => default,
        }
    }

    /// The date read from a JSON value, shown (as it reads) in the family it resolves to.
    ///
    /// `None` when the value is not a story date or the family cannot be resolved.
    pub fn show_value(&self, v: &Value, default: Option<&Family>) -> Option<String> {
        let d = StoryDate::from_value(v)?;
        self.resolve(&d, default)?.calendars.show(&d)
    }

    /// A sort key to order dates of different families: the family index first (so the dates
    /// stay grouped by family), then the point on the family's axis.
    ///
    /// `None` when the value is not a story date, the family cannot be resolved, or the date
    /// has no valid position.
    pub fn sort_key(&self, v: &Value, default: Option<&Family>) -> Option<f64> {
        let d = StoryDate::from_value(v)?;
        let fam = self.resolve(&d, default)?;
        let i = self.families.iter().position(|f| f.fundamental == fam.fundamental)? as f64;
        Some(i * 1e13 + fam.calendars.position(&d).ok()?)
    }

    /// Checks a date value against the family it resolves to: a valid story date inside the
    /// years its calendar covers.
    ///
    /// Returns an error string when the value is not a story date, its family is unknown, or
    /// the date is not valid in that family.
    pub fn check_value(&self, v: &Value, default: Option<&Family>) -> std::result::Result<(), String> {
        let d = StoryDate::from_value(v).ok_or(cs_i18n::tr!("core-data-storia-non-valida"))?;
        let fam = self.resolve(&d, default).ok_or(cs_i18n::tr!("core-calendario-questa-data-non-c"))?;
        fam.calendars.position(&d).map(|_| ())
    }
}

/// Il numero più grande (in valore assoluto) di un anno di un calendario o della sua definizione:
/// oltre, una data si rifiuta e la definizione si riporta al limite (F8, 14 dicembre 2026).
pub const NUMERO_MAX: i64 = 1_000_000_000_000;

/// Il massimo di ore in un giorno di un calendario (la definizione si riporta al limite).
const ORE_MAX: i64 = 1_000_000;

/// A calendar read from the fields of its element: the fields read are `mesi`, `ere`, `ore`,
/// `primo_anno`, `ultimo_anno`, `inizio` and `fine`.
///
/// Unreadable lines or missing values do not fail: they produce a warning in `warnings` and
/// a sensible fallback (Gregorian months, 24 hours, first year 0 for the fundamental and 1
/// for the additional ones). Months with zero days are dropped; with no valid month at all
/// the Gregorian months are used.
fn calendar_from(id: Uuid, name: String, f: &BTreeMap<String, Value>, parent: Option<Uuid>, fundamental: bool) -> Calendar {
    let text = |k: &str| f.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
    let int = |k: &str| f.get(k).and_then(Value::as_f64).map(|x| (x as i64).clamp(-NUMERO_MAX, NUMERO_MAX));
    let mut warnings = Vec::new();
    let mut months: Vec<Month> = Vec::new();
    for line in text("mesi").lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (name, days) = match line.rsplit_once(char::is_whitespace) {
            Some((n, d)) if d.parse::<u32>().is_ok() => (n.trim().to_owned(), d.parse::<u32>().unwrap_or(30)),
            _ => {
                warnings.push(cs_i18n::tr!("core-manca-numero-giorni-contati-30", line = line));
                (line.to_owned(), 30)
            }
        };
        if days == 0 {
            warnings.push(cs_i18n::tr!("core-ha-zero-giorni-non-conta", name = name));
            continue;
        }
        months.push(Month { name, days });
    }
    if months.is_empty() {
        months = GREGORIAN.iter().map(|(n, d)| Month { name: (*n).to_owned(), days: *d }).collect();
    }
    let mut eras: Vec<Era> = Vec::new();
    for line in text("ere").lines().map(str::trim).filter(|l| !l.is_empty()) {
        match line.rsplit_once(char::is_whitespace).and_then(|(n, y)| y.parse::<i64>().ok().map(|y| (n.trim(), y))) {
            Some((n, y)) => eras.push(Era { name: n.to_owned(), start: y }),
            None => warnings.push(cs_i18n::tr!("core-manca-anno-cui-comincia-era", line = line)),
        }
    }
    eras.sort_by_key(|e| e.start);
    Calendar {
        id,
        name: if name.trim().is_empty() { cs_i18n::tr!("core-calendario-senza-nome") } else { name },
        fundamental,
        parent,
        months,
        eras,
        hours: int("ore").filter(|h| *h > 0).map_or(24, |h| u32::try_from(h.min(ORE_MAX)).unwrap_or(24)),
        first_year: int("primo_anno").unwrap_or(if fundamental { 0 } else { 1 }),
        last_year: int("ultimo_anno"),
        start: int("inizio"),
        end: int("fine"),
        warnings,
    }
}

/// An entry of the timeline: an element with a story date in one of its fields, or a
/// paragraph with its own date.
///
/// The date is placed on the axis of a family of calendars; `main` and `year` give it in the
/// fundamental calendar (the main line), `parallel` in the additional ones that cover the
/// point (the parallel lines).
#[derive(Clone, Debug, Serialize)]
pub struct TimelineItem {
    /// The element that carries the date.
    pub object: Uuid,
    /// The paragraph, for a paragraph date.
    pub block: Option<Uuid>,
    /// The title of the element.
    pub title: String,
    /// The type key of the element (serialized as `type`).
    #[serde(rename = "type")]
    pub type_key: String,
    /// The label of the type, as the app shows it.
    pub type_label: String,
    /// The field that carries the date («Quando»), or «Paragrafo».
    pub field: String,
    /// The date as it was written, in its own calendar.
    pub date: String,
    /// The name of the calendar of the date.
    pub calendar: String,
    /// The id of the calendar of the date.
    pub calendar_id: Uuid,
    /// The same date in the fundamental calendar (as precise as the written one): the main
    /// line.
    pub main: String,
    /// The year in the fundamental calendar, for the separators.
    pub year: String,
    /// The same date in every additional calendar that covers that point: the parallel lines.
    pub parallel: Vec<ParallelDate>,
    /// The point on the axis (days from the first day of the fundamental).
    pub pos: f64,
    /// The first lines of the text.
    pub excerpt: String,
}

/// A date read in an additional calendar, on a parallel line of the timeline.
#[derive(Clone, Debug, Serialize)]
pub struct ParallelDate {
    /// The additional calendar that reads the point.
    pub calendar: Uuid,
    /// The date as it reads in that calendar.
    pub date: String,
    /// The year as it reads in that calendar.
    pub year: String,
    /// Whether the date was written in this calendar (its own line, always present).
    pub own: bool,
}

/// The start or the end of an additional calendar, on the timeline.
#[derive(Clone, Debug, Serialize)]
pub struct TimelineMark {
    /// The additional calendar that begins or ends.
    pub calendar: Uuid,
    /// The name of the calendar.
    pub name: String,
    /// The kind of the mark: `"start"` or `"end"`.
    pub kind: &'static str,
    /// The point on the axis of the fundamental.
    pub pos: f64,
    /// The date in the fundamental calendar (the year only).
    pub main: String,
    /// The year in the fundamental calendar.
    pub year: String,
    /// The date as it reads in the calendar itself (the year only).
    pub date: String,
}

/// A date that has no place on the timeline: the element is kept out of the items and the
/// reason is reported here.
#[derive(Clone, Debug, Serialize)]
pub struct TimelineProblem {
    /// The element whose date was not placed.
    pub object: Uuid,
    /// The block, for a paragraph date; `None` for an element date.
    pub block: Option<Uuid>,
    /// The title of the element.
    pub title: String,
    /// Why the date has no place on the timeline (localized).
    pub problem: String,
}

/// A calendar of the timeline, as shown to pick the family or the calendars of it.
#[derive(Clone, Debug, Serialize)]
pub struct CalendarInfo {
    /// The id of the calendar.
    pub id: Uuid,
    /// The name of the calendar.
    pub name: String,
    /// Whether it is the fundamental of its family.
    pub fundamental: bool,
    /// The parent in the tree: a calendar for an additional one, the scope for a fundamental.
    pub parent: Option<Uuid>,
    /// The period it covers, in words.
    pub span: String,
    /// The problems of its definition (see `Calendar::warnings`).
    pub warnings: Vec<String>,
}

/// A family of calendars in the timeline (to pick it).
#[derive(Clone, Debug, Serialize)]
pub struct FamilyInfo {
    /// The id of the fundamental calendar.
    pub id: Uuid,
    /// The name of the fundamental calendar.
    pub name: String,
    /// The element that contains the fundamental; `None` when it is at the top of the space.
    pub scope: Option<Uuid>,
    /// The title of the scope («Condizionati»).
    pub scope_title: String,
}

/// The timeline of a family of calendars: the dated elements and paragraphs of the space, in
/// order on the axis of the family's fundamental, with the data of its calendars.
#[derive(Clone, Debug, Serialize)]
pub struct Timeline {
    /// All the families of the space, and the one shown.
    pub families: Vec<FamilyInfo>,
    /// The id of the fundamental of the family shown.
    pub family: Option<Uuid>,
    /// The calendars of the family shown: the fundamental first.
    pub calendars: Vec<CalendarInfo>,
    /// The dated entries, in order on the axis.
    pub items: Vec<TimelineItem>,
    /// The marks of the start and end of the additional calendars.
    pub marks: Vec<TimelineMark>,
    /// The dates that found no place, with the reason.
    pub problems: Vec<TimelineProblem>,
}

/// The first `lines` non-empty blocks of a text, as plain text joined with newlines, at most
/// 400 characters.
///
/// It walks every block (quotes and lists included); if the result is longer than 400
/// characters it is cut and an ellipsis is appended.
fn first_lines(blocks: &[Block], lines: usize) -> String {
    let mut out: Vec<String> = Vec::new();
    for b in blocks {
        b.walk(&mut |_, content| {
            if out.len() < lines {
                if let Some(c) = content {
                    let t = plain_text(c).trim().to_owned();
                    if !t.is_empty() {
                        out.push(t);
                    }
                }
            }
        });
        if out.len() >= lines {
            break;
        }
    }
    let s = out.join("\n");
    if s.chars().count() > 400 {
        s.chars().take(400).collect::<String>() + "…"
    } else {
        s
    }
}

/// Finds the block with the given `id` inside a list of blocks, searching inside quotes and
/// lists (and their items).
///
/// For a list whose own item has the `id`, the list block itself is returned (the item is
/// part of it). It returns `None` when the id is not in the list.
fn find_block(blocks: &[Block], id: Uuid) -> Option<&Block> {
    for b in blocks {
        if b.id == id {
            return Some(b);
        }
        let inner: Option<&Block> = match &b.kind {
            BlockKind::Quote { children } => find_block(children, id),
            BlockKind::List { items, .. } if items.iter().any(|i| i.id == id) => Some(b),
            BlockKind::List { items, .. } => items.iter().find_map(|i| find_block(&i.children, id)),
            _ => None,
        };
        if inner.is_some() {
            return inner;
        }
    }
    None
}

impl Core {
    /// The calendars of a space, by family. A calendar whose tree parent is not a calendar is
    /// a **fundamental** one; the calendars under it (even lower down) are its additional ones.
    /// The families are in order of creation of the fundamental.
    ///
    /// The fields of every calendar element are read (see `calendar_from`); an additional
    /// calendar without a start year gets a warning and is counted from the first year of its
    /// fundamental. It never fails: `Result` only surfaces the index errors.
    pub fn calendars(&self, space: Uuid) -> Result<SpaceCalendars> {
        let (objects, values, parents, titles) = {
            let index = lock(&self.index);
            let all = index.objects_in_space(space)?;
            let titles: HashMap<Uuid, String> = all.iter().map(|o| (o.id, o.title.clone())).collect();
            let objects: Vec<_> = all.into_iter().filter(|o| o.type_key == CALENDAR_TYPE).collect();
            let mut parents = HashMap::new();
            for o in &objects {
                parents.insert(o.id, index.parent_of(o.id)?);
            }
            (objects, index.field_values_in_space(space, Some(CALENDAR_TYPE))?, parents, titles)
        };
        let mut fields: HashMap<Uuid, BTreeMap<String, Value>> = HashMap::new();
        for (o, k, v) in values {
            fields.entry(o).or_default().insert(k, v);
        }
        let is_cal = |id: &Uuid| parents.contains_key(id);
        // Il fondamentale di un calendario: si sale finché il genitore è un calendario.
        let root_of = |mut id: Uuid| {
            for _ in 0..64 {
                match parents.get(&id).copied().flatten() {
                    Some(p) if is_cal(&p) => id = p,
                    _ => break,
                }
            }
            id
        };
        let empty = BTreeMap::new();
        let mut families: Vec<Family> = Vec::new();
        let mut objects = objects;
        objects.sort_by_key(|o| o.id);
        for o in objects.iter().filter(|o| !parents.get(&o.id).copied().flatten().is_some_and(|p| is_cal(&p))) {
            let scope = parents.get(&o.id).copied().flatten();
            let fund = calendar_from(o.id, o.title.clone(), fields.get(&o.id).unwrap_or(&empty), scope, true);
            families.push(Family {
                fundamental: o.id,
                scope,
                scope_title: scope.and_then(|s| titles.get(&s).cloned()).unwrap_or_default(),
                calendars: Calendars { list: vec![fund] },
            });
        }
        for o in objects.iter().filter(|o| parents.get(&o.id).copied().flatten().is_some_and(|p| is_cal(&p))) {
            let root = root_of(o.id);
            let parent = parents.get(&o.id).copied().flatten();
            let mut c = calendar_from(o.id, o.title.clone(), fields.get(&o.id).unwrap_or(&empty), parent, false);
            if let Some(f) = families.iter_mut().find(|f| f.fundamental == root) {
                if c.start.is_none() {
                    let fc = &f.calendars.list[0];
                    c.warnings.push(cs_i18n::tr!("core-manca-anno-cui-comincia-contato", v0 = fc.name, v1 = fc.first_year));
                }
                f.calendars.list.push(c);
            }
        }
        Ok(SpaceCalendars { families })
    }

    /// The calendar families that apply to an element: those whose scope contains it, from the
    /// closest (the fundamental inside its novel) to those at the top of the space. Without an
    /// element: those at the top of the space, then the others.
    ///
    /// A calendar element itself uses the family it is part of (first), followed by the
    /// other families of the space. The chain of parents of the element is walked (up to 256
    /// steps) to find the scopes.
    pub fn families_for<'a>(&self, cals: &'a SpaceCalendars, object: Option<Uuid>) -> Vec<&'a Family> {
        let mut chain: Vec<Option<Uuid>> = Vec::new();
        if let Some(o) = object {
            let index = lock(&self.index);
            let mut cur = index.parent_of(o).ok().flatten();
            // Un calendario usa la famiglia di cui fa parte.
            if let Some(f) = cals.family_of(o) {
                return std::iter::once(f).chain(cals.families.iter().filter(|x| x.fundamental != f.fundamental)).collect();
            }
            chain.push(Some(o));
            for _ in 0..256 {
                let Some(p) = cur else { break };
                chain.push(Some(p));
                cur = index.parent_of(p).ok().flatten();
            }
        }
        chain.push(None);
        let mut out: Vec<&Family> = Vec::new();
        for scope in &chain {
            out.extend(cals.families.iter().filter(|f| &f.scope == scope));
        }
        if object.is_none() {
            out.extend(cals.families.iter().filter(|f| f.scope.is_some()));
        }
        out
    }

    /// The family that applies to an element (the closest one: the first of `families_for`),
    /// if any.
    pub fn default_family<'a>(&self, cals: &'a SpaceCalendars, object: Uuid) -> Option<&'a Family> {
        self.families_for(cals, Some(object)).into_iter().next()
    }

    /// Reads a hand-written story date for the element `object`, in the calendar `calendar`
    /// (`None`: the fundamental closest to the element). The value always carries the
    /// calendar: moving the element does not change the meaning of the date.
    ///
    /// Empty text returns `Ok(None)`. Returns a `CoreError::Invalid` with a localized
    /// message when the calendar is unknown, no calendar applies to the element, or the text
    /// does not parse.
    pub fn parse_story_date(&self, space: Uuid, object: Option<Uuid>, calendar: Option<Uuid>, text: &str) -> Result<Option<Value>> {
        if text.trim().is_empty() {
            return Ok(None);
        }
        let cals = self.calendars(space)?;
        let fam = match calendar {
            Some(c) => cals.family_of(c).ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-calendario-sconosciuto")))?,
            None => self.families_for(&cals, object).into_iter().next().ok_or_else(|| {
                CoreError::Invalid(cs_i18n::tr!("core-qui-non-c-ancora-calendario"))
            })?,
        };
        fam.calendars.parse(calendar.or(Some(fam.fundamental)), text).map_err(CoreError::Invalid)
    }

    /// How a date value of the element `object` reads: shown in the family that applies to
    /// the element, or `None` when the calendars cannot be read or the date cannot be shown.
    pub fn story_date_text(&self, space: Uuid, object: Uuid, v: &Value) -> Option<String> {
        let cals = self.calendars(space).ok()?;
        let default = self.default_family(&cals, object);
        cals.show_value(v, default)
    }

    /// The paragraph dates of an element: one `(block id, date value, date as it reads)` per
    /// dated paragraph, in any order.
    ///
    /// An element without paragraph dates returns an empty vector; a date that cannot be
    /// shown in a family falls back to its plain value.
    pub fn block_dates(&self, actor: &Actor, space: Uuid, object: Uuid) -> Result<Vec<(Uuid, Value, String)>> {
        let o = self.get_object(actor, space, object)?.object;
        let cals = self.calendars(space)?;
        let default = self.default_family(&cals, object);
        let Some(Value::Object(map)) = o.fields.get(BLOCK_DATES_FIELD) else { return Ok(Vec::new()) };
        Ok(map
            .iter()
            .filter_map(|(b, v)| {
                let id: Uuid = b.parse().ok()?;
                let text = cals.show_value(v, default).unwrap_or_else(|| cs_schema::show_value(&FieldKind::StoryDate, v).text);
                Some((id, v.clone(), text))
            })
            .collect())
    }

    /// Normalizes and checks a story date value against the calendars of the element: `None`
    /// stays `None`.
    ///
    /// The value is normalized through the schema and validated against the family that
    /// applies to the element; on error it returns a `CoreError::Invalid` with the localized
    /// message.
    fn checked_date(&self, space: Uuid, object: Uuid, value: Option<Value>) -> Result<Option<Value>> {
        match value {
            Some(v) => {
                let v = cs_schema::normalize_value(&FieldKind::StoryDate, &v).map_err(CoreError::Invalid)?;
                if let Some(v) = &v {
                    let cals = self.calendars(space)?;
                    cals.check_value(v, self.default_family(&cals, object)).map_err(CoreError::Invalid)?;
                }
                Ok(v)
            }
            None => Ok(None),
        }
    }

    /// The date of the whole element (the «Quando» field, `OBJECT_DATE_FIELD`): the value
    /// and the date as it reads.
    ///
    /// `Ok(None)` when the element has no date; an unreadable date falls back to its plain
    /// value for the text.
    pub fn object_date(&self, actor: &Actor, space: Uuid, object: Uuid) -> Result<Option<(Value, String)>> {
        let o = self.get_object(actor, space, object)?.object;
        let Some(v) = o.fields.get(OBJECT_DATE_FIELD) else { return Ok(None) };
        let text = self.story_date_text(space, object, v).unwrap_or_else(|| cs_schema::show_value(&FieldKind::StoryDate, v).text);
        Ok(Some((v.clone(), text)))
    }

    /// Sets (or removes, with `None`) the date of the whole element, in the «Quando» field
    /// (`quando`).
    ///
    /// Requires `ObjectEdit` on the element. If the element's type declares `quando` with a
    /// kind other than `StoryDate` it is an error; the value is normalized and checked
    /// against the element's calendars. A no-op (the same date already set) writes nothing.
    pub fn set_object_date(&self, actor: &Actor, space: Uuid, object: Uuid, value: Option<Value>) -> Result<()> {
        self.authorize_on(actor, space, Some(object), Permission::ObjectEdit)?;
        let o = self.load(space, object)?;
        let schema = self.schema_for(space);
        if let Some(f) = schema.type_def(&o.type_key).and_then(|t| t.field(OBJECT_DATE_FIELD)) {
            if f.kind != FieldKind::StoryDate {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-campo-questo-tipo-non-data", v0 = f.label)));
            }
        }
        let value = self.checked_date(space, object, value)?;
        if o.fields.get(OBJECT_DATE_FIELD) == value.as_ref() {
            return Ok(());
        }
        self.apply_ops(actor, space, object, vec![Op::SetField { field: OBJECT_DATE_FIELD.into(), value }])?;
        Ok(())
    }

    /// Sets (or removes, with `None`) the date of a paragraph of an element, in the internal
    /// `date_paragrafi` field.
    ///
    /// Requires `ObjectEdit` on the element and a `block` that exists in its body (else
    /// `NotFound`). Dates of paragraphs that no longer exist are dropped from the field, and
    /// a fully empty field is removed.
    pub fn set_block_date(&self, actor: &Actor, space: Uuid, object: Uuid, block: Uuid, value: Option<Value>) -> Result<()> {
        self.authorize_on(actor, space, Some(object), Permission::ObjectEdit)?;
        let o = self.load(space, object)?;
        if find_block(o.body.as_deref().unwrap_or_default(), block).is_none() {
            return Err(CoreError::NotFound(cs_i18n::tr!("core-paragrafo", block = block)));
        }
        let value = self.checked_date(space, object, value)?;
        let mut map = match o.fields.get(BLOCK_DATES_FIELD) {
            Some(Value::Object(m)) => m.clone(),
            _ => serde_json::Map::new(),
        };
        // Le date di paragrafi che non ci sono più si tolgono.
        let body = o.body.as_deref().unwrap_or_default();
        map.retain(|k, _| k.parse::<Uuid>().ok().is_some_and(|b| find_block(body, b).is_some()));
        match value {
            Some(v) => {
                map.insert(block.to_string(), v);
            }
            None => {
                map.remove(&block.to_string());
            }
        }
        let value = (!map.is_empty()).then_some(Value::Object(map));
        if o.fields.get(BLOCK_DATES_FIELD) == value.as_ref() {
            return Ok(());
        }
        self.apply_ops(actor, space, object, vec![Op::SetField { field: BLOCK_DATES_FIELD.into(), value }])?;
        Ok(())
    }

    /// The timeline of a family of calendars. `family` is the id of the fundamental; without
    /// it, the one that applies to `near`, or the first of the space.
    ///
    /// The timeline lists the elements with a story date (in the fields, «Quando» included)
    /// and the paragraphs with a date, in order on the axis of the fundamental. Each entry
    /// has the date in the fundamental (the main line) and in every additional calendar that
    /// covers that point (the parallel lines); the start and end of the additional calendars
    /// are reported as `marks`, and the dates with no place as `problems`.
    pub fn timeline(&self, actor: &Actor, space: Uuid, family: Option<Uuid>, near: Option<Uuid>) -> Result<Timeline> {
        let objects = self.list_objects(actor, space)?;
        let values = self.field_values(actor, space, None)?;
        let cals = self.calendars(space)?;
        let schema = self.schema_for(space);
        let fam = match family {
            Some(f) => cals.family_of(f),
            None => match near {
                Some(n) => self.families_for(&cals, Some(n)).into_iter().next(),
                None => cals.families.first(),
            },
        };
        let families: Vec<FamilyInfo> = cals
            .families
            .iter()
            .map(|f| FamilyInfo { id: f.fundamental, name: f.name(), scope: f.scope, scope_title: f.scope_title.clone() })
            .collect();
        let Some(fam) = fam else {
            return Ok(Timeline { families, family: None, calendars: Vec::new(), items: Vec::new(), marks: Vec::new(), problems: Vec::new() });
        };
        let calendars = &fam.calendars;
        let fund = calendars.fundamental().cloned();
        let others: Vec<&Calendar> = calendars.list.iter().filter(|c| !c.fundamental).collect();
        let mut items = Vec::new();
        let mut problems = Vec::new();
        for o in &objects {
            let Some(vals) = values.get(&o.id) else { continue };
            let ty = schema.type_def(&o.type_key);
            let mut dated: Vec<(String, Option<Uuid>, Value)> = Vec::new();
            for (k, v) in vals {
                if let Some(label) = story_date_label(ty, k) {
                    dated.push((label, None, v.clone()));
                } else if k == BLOCK_DATES_FIELD {
                    if let Value::Object(m) = v {
                        for (b, d) in m {
                            if let Ok(b) = b.parse() {
                                dated.push((cs_i18n::tr!("core-data-paragrafo"), Some(b), d.clone()));
                            }
                        }
                    }
                }
            }
            if dated.is_empty() {
                continue;
            }
            // Solo le date di questa famiglia (quelle senza calendario: della famiglia
            // dell'elemento).
            let default = self.default_family(&cals, o.id);
            let dated: Vec<_> = dated
                .into_iter()
                .filter_map(|(f, b, v)| {
                    let d = StoryDate::from_value(&v);
                    match &d {
                        Some(d) if cals.resolve(d, default).is_some_and(|x| x.fundamental == fam.fundamental) => Some((f, b, d.clone())),
                        Some(d) if d.calendar.is_some() && cals.family_of(d.calendar.unwrap_or_default()).is_none() => {
                            problems.push(TimelineProblem { object: o.id, block: b, title: o.title.clone(), problem: cs_i18n::tr!("core-calendario-questa-data-non-c") });
                            None
                        }
                        Some(_) => None,
                        None => {
                            if default.is_some_and(|x| x.fundamental == fam.fundamental) {
                                problems.push(TimelineProblem { object: o.id, block: b, title: o.title.clone(), problem: cs_i18n::tr!("core-data-non-valida") });
                            }
                            None
                        }
                    }
                })
                .collect();
            if dated.is_empty() {
                continue;
            }
            let body = self.load(space, o.id).ok().and_then(|x| x.body).unwrap_or_default();
            for (field, block, d) in dated {
                let d = StoryDate { calendar: d.calendar.or(Some(fam.fundamental)), ..d };
                let excerpt = match block {
                    Some(b) => match find_block(&body, b) {
                        Some(bl) => first_lines(std::slice::from_ref(bl), 2),
                        None => continue, // paragrafo tolto
                    },
                    None => first_lines(&body, 2),
                };
                match calendars.position(&d) {
                    Ok(pos) => {
                        let Some(own) = calendars.get(d.calendar) else { continue };
                        let (main, year) = match &fund {
                            Some(f) if f.id == own.id => (own.show(&d), own.year_text(d.year)),
                            Some(f) => calendars.date_in(f, pos).map(|x| read_as(f, &x, &d)).unwrap_or_default(),
                            None => (String::new(), String::new()),
                        };
                        let parallel = others
                            .iter()
                            .filter_map(|c| {
                                if c.id == own.id {
                                    return Some(ParallelDate { calendar: c.id, date: own.show(&d), year: own.year_text(d.year), own: true });
                                }
                                let x = calendars.date_in(c, pos)?;
                                let (date, year) = read_as(c, &x, &d);
                                Some(ParallelDate { calendar: c.id, date, year, own: false })
                            })
                            .collect();
                        items.push(TimelineItem {
                            object: o.id,
                            block,
                            title: o.title.clone(),
                            type_key: o.type_key.clone(),
                            type_label: schema.type_label(&o.type_key).to_owned(),
                            field,
                            date: own.show(&d),
                            calendar: own.name.clone(),
                            calendar_id: own.id,
                            main,
                            year,
                            parallel,
                            pos,
                            excerpt,
                        });
                    }
                    Err(problem) => problems.push(TimelineProblem { object: o.id, block, title: o.title.clone(), problem }),
                }
            }
        }
        items.sort_by(|a, b| a.pos.total_cmp(&b.pos).then_with(|| a.title.cmp(&b.title)));
        // Inizio e fine degli aggiuntivi, dove li si conosce.
        let mut marks = Vec::new();
        if let Some(f) = &fund {
            for c in &others {
                let start = calendars.origin(c);
                let mut add = |kind: &'static str, pos: f64, own: Option<StoryDate>| {
                    let Some(m) = calendars.date_in(f, pos) else { return };
                    let year_only = StoryDate { month: None, day: None, hour: None, ..m.clone() };
                    marks.push(TimelineMark {
                        calendar: c.id,
                        name: c.name.clone(),
                        kind,
                        pos,
                        main: f.show(&year_only),
                        year: f.year_text(m.year),
                        date: own.map(|x| c.show(&StoryDate { month: None, day: None, hour: None, ..x })).unwrap_or_default(),
                    });
                };
                add("start", start, Some(c.date_at(0.0)));
                if let Some(e) = c.end {
                    let last = e.saturating_add(1).saturating_sub(f.first_year).saturating_mul(f.year_len()) as f64;
                    add("end", last - 1.0, calendars.date_in(c, last - 1.0));
                }
            }
        }
        marks.sort_by(|a, b| a.pos.total_cmp(&b.pos));
        let info = calendars
            .list
            .iter()
            .map(|c| CalendarInfo {
                id: c.id,
                name: c.name.clone(),
                fundamental: c.fundamental,
                parent: c.parent,
                span: match (&fund, c.fundamental) {
                    (_, true) => match c.last_year {
                        Some(l) => cs_i18n::tr!("core-dall-anno", v0 = c.year_text(c.first_year), v1 = c.year_text(l)),
                        None => cs_i18n::tr!("core-dall-anno-2", v0 = c.year_text(c.first_year)),
                    },
                    (Some(f), false) => match c.end {
                        Some(e) => cs_i18n::tr!("core-dal", v0 = c.start.unwrap_or(f.first_year), e = e, v2 = f.name),
                        None => cs_i18n::tr!("core-dal-2", v0 = c.start.unwrap_or(f.first_year), v1 = f.name),
                    },
                    (None, false) => String::new(),
                },
                warnings: c.warnings.clone(),
            })
            .collect();
        Ok(Timeline { families, family: Some(fam.fundamental), calendars: info, items, marks, problems })
    }
}

/// A (full) date `x` of the calendar `c`, read as precisely as the written date `d`: with the
/// year only if `d` has the year only.
///
/// The text of the date (as it reads in `c`) and its year: how a point of the axis is shown
/// in a calendar starting from a written date that may be less precise.
fn read_as(c: &Calendar, x: &StoryDate, d: &StoryDate) -> (String, String) {
    let x = StoryDate {
        month: d.month.and(x.month),
        day: d.day.and(x.day),
        hour: d.hour.and(x.hour),
        ..x.clone()
    };
    (c.show(&x), c.year_text(x.year))
}

/// The label of a field that carries a story date: the label of a field declared
/// `story_date` in the type, or «Quando» for the `quando` field even if the type does not
/// declare it.
///
/// `None` for any other field (also for a declared field of another kind).
pub fn story_date_label(ty: Option<&cs_schema::TypeDef>, key: &str) -> Option<String> {
    match ty.and_then(|t| t.field(key)) {
        Some(d) if d.kind == FieldKind::StoryDate => Some(d.label.clone()),
        Some(_) => None,
        None if key == OBJECT_DATE_FIELD => Some(cs_i18n::tr!("field-when")),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a calendar from JSON fields for a test.
    fn cal(fields: Value, fundamental: bool) -> Calendar {
        let f: BTreeMap<String, Value> = serde_json::from_value(fields).unwrap();
        calendar_from(Uuid::now_v7(), "C".into(), &f, None, fundamental)
    }

    /// Test: months and eras parse, show, and round-trip on the axis.
    #[test]
    fn mesi_ere_e_lettura() {
        let c = cal(json!({ "mesi": "Brumaio 30\nGelo 20\nFiore 40", "ere": "Prima Era 0\nSeconda Era 1000", "ore": 20 }), true);
        assert_eq!(c.year_len(), 90);
        let d = c.parse("3 Brumaio 312 della Seconda Era, ore 18").unwrap();
        assert_eq!((d.year, d.month, d.day, d.hour), (1311, Some(1), Some(3), Some(18.0)));
        assert_eq!(c.show(&d), "3 Brumaio 312 (Seconda Era), ore 18");
        assert_eq!(c.parse("Gelo 5").unwrap().month, Some(2));
        assert_eq!(c.parse("1200").unwrap().year, 1200);
        assert_eq!(c.show(&c.parse("1200").unwrap()), "201 (Seconda Era)");
        assert_eq!(c.parse("2/3/700").unwrap().day, Some(2));
        assert!(c.parse("31 Gelo 700").is_err(), "Gelo ha 20 giorni");
        assert!(c.parse("3 Brumaio 700 ore 21").is_err(), "il giorno ha 20 ore");
        assert!(c.parse("pioggia").is_err());
        // L'ultimo istante prima dell'ora dopo non diventa «:60».
        let quasi = StoryDate { hour: Some(18.999), ..c.parse("3 Brumaio 312").unwrap() };
        assert!(c.show(&quasi).ends_with("18:59"), "{}", c.show(&quasi));
        // Andata e ritorno sull'asse.
        let d = c.parse("10 Fiore 5").unwrap();
        assert_eq!(c.date_at(c.days(&d)), d);
    }

    /// Test: an additional calendar aligned to the fundamental (period covered, round-trip on
    /// the axis, values for the file).
    #[test]
    fn calendario_aggiuntivo_allineato_al_fondamentale() {
        let f = cal(json!({ "ultimo_anno": 10000 }), true);
        let mut b = cal(json!({ "mesi": "Uno 100\nDue 100", "inizio": 1000, "fine": 3000 }), false);
        b.first_year = 1;
        let cs = Calendars { list: vec![f.clone(), b.clone()] };
        // Il primo giorno di B è il primo giorno dell'anno 1000 del fondamentale.
        let start = cs.position(&StoryDate { calendar: Some(b.id), year: 1, month: Some(1), day: Some(1), hour: None }).unwrap();
        assert_eq!(start, 1000.0 * 365.0);
        assert_eq!(cs.date_in(&f, start).unwrap().year, 1000);
        // Un anno di B dura 200 giorni: l'anno 3 di B comincia 400 giorni dopo.
        let y3 = cs.position(&StoryDate { calendar: Some(b.id), year: 3, month: None, day: None, hour: None }).unwrap();
        assert_eq!(y3 - start, 400.0);
        let back = cs.date_in(&b, y3).unwrap();
        assert_eq!((back.year, back.month, back.day), (3, Some(1), Some(1)));
        // Fuori dal periodo coperto da B, o prima del suo inizio: niente.
        assert!(cs.position(&StoryDate { calendar: Some(b.id), year: 5000, month: None, day: None, hour: None }).is_err());
        assert!(cs.date_in(&b, 10.0).is_none());
        // Il fondamentale finisce nel 10000.
        assert!(cs.position(&StoryDate { calendar: None, year: 10001, month: None, day: None, hour: None }).is_err());
        // Valori per il file: senza calendario per il fondamentale.
        assert_eq!(cs.parse(None, "3 marzo 1500").unwrap().unwrap(), json!({ "calendario": f.id.to_string(), "anno": 1500, "mese": 3, "giorno": 3 }));
        let v = cs.parse(Some(b.id), "5 Due 7").unwrap().unwrap();
        assert_eq!(v["calendario"], json!(b.id.to_string()));
        assert!(cs.parse(None, "30 febbraio 1500").is_err());
    }
}
