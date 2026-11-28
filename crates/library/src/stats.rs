//! Estatísticas de escuta: porta de `play_stats::report` do TidalFast, sobre
//! as linhas da tabela `listens` (todas as escutas contam no tempo ouvido;
//! só os streams contam como plays).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp, ZonedDateTime};

use crate::Listen;

/// Que escutas uma consulta cobre, no fuso do computador.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatsRange {
    #[default]
    AllTime,
    Today,
    /// Desde a segunda-feira.
    ThisWeek,
    ThisMonth,
    ThisYear,
    /// Os últimos `n` dias, hoje incluso.
    LastDays(u32),
    /// Unix ms, fim exclusivo.
    Between {
        from_ms: i64,
        to_ms: i64,
    },
}

/// O tamanho dos baldes de tempo de um relatório.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Granularity {
    #[default]
    Day,
    /// Semanas começando na segunda.
    Week,
    Month,
    Year,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatsQuery {
    pub range: StatsRange,
    pub granularity: Granularity,
    /// Quantas entradas cada lista de top tem.
    pub top: usize,
}

impl Default for StatsQuery {
    fn default() -> Self {
        Self {
            range: StatsRange::AllTime,
            granularity: Granularity::Month,
            top: 50,
        }
    }
}

/// Tempo ouvido e streams de um trecho.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub listened_ms: u64,
    pub streams: u64,
    /// Toda escuta, stream ou não.
    pub listens: u64,
    /// Escutas largadas antes do fim.
    pub skips: u64,
}

/// Um balde de tempo; `start` é o primeiro dia dele.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeriodTotals {
    pub start: Date,
    pub totals: Totals,
}

/// Uma faixa, artista ou álbum de uma lista de top.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TopEntry {
    /// `tidal:track:<id>`, `tidal:artist:<id>`, `tidal:album:<id>`; vazio
    /// quando o id é desconhecido.
    pub uri: String,
    pub name: String,
    /// Os artistas, para faixas e álbuns.
    pub subtitle: String,
    /// Streams.
    pub plays: u64,
    pub listened_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatsReport {
    /// A que o intervalo resolveu, Unix ms; `None` para todo o tempo.
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
    pub totals: Totals,
    /// Por [`StatsQuery::granularity`], do mais velho, só baldes com escutas.
    pub periods: Vec<PeriodTotals>,
    pub top_tracks_by_plays: Vec<TopEntry>,
    pub top_tracks_by_time: Vec<TopEntry>,
    pub top_artists_by_plays: Vec<TopEntry>,
    pub top_artists_by_time: Vec<TopEntry>,
    pub top_albums_by_plays: Vec<TopEntry>,
    pub top_albums_by_time: Vec<TopEntry>,
    /// Por hora local do dia, 0 a 23.
    pub hours: [Totals; 24],
    /// Por dia da semana, segunda primeiro.
    pub weekdays: [Totals; 7],
    /// Dias seguidos com ao menos um stream, terminando hoje ou ontem. Todo
    /// o tempo, seja qual for o intervalo.
    pub current_streak_days: u32,
    pub longest_streak_days: u32,
    /// Dias distintos com um stream no intervalo.
    pub active_days: u32,
}

fn local(ms: i64, tz: &TimeZone) -> Option<ZonedDateTime> {
    Some(
        Timestamp::from_millisecond(ms)
            .ok()?
            .to_zoned_datetime(tz.clone()),
    )
}

fn start_of(date: Date, granularity: Granularity) -> Date {
    match granularity {
        Granularity::Day => date,
        Granularity::Week => {
            let back = i64::from(date.weekday().to_monday_zero_offset());
            date.checked_sub(Span::new().days(back)).unwrap_or(date)
        }
        Granularity::Month => date.first_of_month(),
        Granularity::Year => Date::new(date.year(), 1, 1).unwrap_or(date),
    }
}

fn day_start_ms(date: Date, tz: &TimeZone) -> Option<i64> {
    Some(
        date.to_zoned_datetime(tz.clone())
            .ok()?
            .timestamp()
            .as_millisecond(),
    )
}

/// O intervalo em Unix ms, fim exclusivo.
fn resolve(range: StatsRange, now_ms: i64, tz: &TimeZone) -> (Option<i64>, Option<i64>) {
    let Some(today) = local(now_ms, tz).map(|now| now.date()) else {
        return (None, None);
    };
    let since = |date: Date| (day_start_ms(date, tz), None);
    match range {
        StatsRange::AllTime => (None, None),
        StatsRange::Today => since(today),
        StatsRange::ThisWeek => since(start_of(today, Granularity::Week)),
        StatsRange::ThisMonth => since(start_of(today, Granularity::Month)),
        StatsRange::ThisYear => since(start_of(today, Granularity::Year)),
        StatsRange::LastDays(days) => since(
            today
                .checked_sub(Span::new().days(i64::from(days.max(1)) - 1))
                .unwrap_or(today),
        ),
        StatsRange::Between { from_ms, to_ms } => (Some(from_ms), Some(to_ms)),
    }
}

impl Totals {
    fn add(&mut self, record: &Listen) {
        self.listened_ms += record.listened_ms;
        self.listens += 1;
        self.streams += u64::from(record.is_stream());
        self.skips += u64::from(!record.completed);
    }
}

#[derive(Default)]
struct Tally {
    name: String,
    subtitle: String,
    plays: u64,
    listened_ms: u64,
}

fn tally(
    map: &mut HashMap<String, Tally>,
    key: String,
    name: &str,
    subtitle: &str,
    record: &Listen,
) {
    let entry = map.entry(key).or_default();
    if entry.name.is_empty() {
        entry.name = name.to_string();
        entry.subtitle = subtitle.to_string();
    }
    entry.plays += u64::from(record.is_stream());
    entry.listened_ms += record.listened_ms;
}

/// Chaves que começam com `#` são nomes sem id (uri vazia).
fn ranked(map: &HashMap<String, Tally>, top: usize, by_time: bool) -> Vec<TopEntry> {
    let mut entries: Vec<TopEntry> = map
        .iter()
        .filter(|(_, tally)| tally.listened_ms > 0 || tally.plays > 0)
        .map(|(key, tally)| TopEntry {
            uri: key
                .strip_prefix('#')
                .map_or_else(|| key.clone(), |_| String::new()),
            name: tally.name.clone(),
            subtitle: tally.subtitle.clone(),
            plays: tally.plays,
            listened_ms: tally.listened_ms,
        })
        .collect();
    entries.sort_by(|a, b| {
        let (first, second) = if by_time {
            ((a.listened_ms, a.plays), (b.listened_ms, b.plays))
        } else {
            ((a.plays, a.listened_ms), (b.plays, b.listened_ms))
        };
        second
            .cmp(&first)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.uri.cmp(&b.uri))
    });
    entries.truncate(top);
    entries
}

/// `(atual, maior)` das sequências de `days` (ordenados, distintos).
fn streaks(days: &[Date], today: Date) -> (u32, u32) {
    let mut longest = 0;
    let mut run = 0;
    let mut previous: Option<Date> = None;
    for &day in days {
        run = match previous {
            Some(before) if before.tomorrow().ok() == Some(day) => run + 1,
            _ => 1,
        };
        longest = longest.max(run);
        previous = Some(day);
    }
    let current = match previous {
        Some(last) if last == today || last.tomorrow().ok() == Some(today) => run,
        _ => 0,
    };
    (current, longest)
}

/// Monta o relatório de `records` como em `now_ms` no fuso `tz`.
pub fn report(records: &[Listen], query: &StatsQuery, now_ms: i64, tz: &TimeZone) -> StatsReport {
    let (from_ms, to_ms) = resolve(query.range, now_ms, tz);
    let mut report = StatsReport {
        from_ms,
        to_ms,
        ..StatsReport::default()
    };
    let mut periods: BTreeMap<Date, Totals> = BTreeMap::new();
    let mut tracks = HashMap::new();
    let mut artists = HashMap::new();
    let mut albums = HashMap::new();
    let mut stream_days = BTreeSet::new();
    let mut range_days = BTreeSet::new();
    for record in records {
        let Some(when) = local(record.started_ms, tz) else {
            continue;
        };
        if record.is_stream() {
            stream_days.insert(when.date());
        }
        let inside = from_ms.is_none_or(|from| record.started_ms >= from)
            && to_ms.is_none_or(|to| record.started_ms < to);
        if !inside {
            continue;
        }
        if record.is_stream() {
            range_days.insert(when.date());
        }
        report.totals.add(record);
        periods
            .entry(start_of(when.date(), query.granularity))
            .or_default()
            .add(record);
        if let Ok(hour) = usize::try_from(when.hour()) {
            report.hours[hour.min(23)].add(record);
        }
        if let Ok(day) = usize::try_from(when.weekday().to_monday_zero_offset()) {
            report.weekdays[day.min(6)].add(record);
        }
        let artist_names = record
            .artists
            .iter()
            .map(|(_, name)| name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let track_key = if record.track_id.is_empty() {
            format!("#{}", record.title)
        } else {
            format!("tidal:track:{}", record.track_id)
        };
        tally(&mut tracks, track_key, &record.title, &artist_names, record);
        for (id, name) in &record.artists {
            let key = if id.is_empty() {
                format!("#{name}")
            } else {
                format!("tidal:artist:{id}")
            };
            tally(&mut artists, key, name, "", record);
        }
        if !record.album_id.is_empty() || !record.album_title.is_empty() {
            let key = if record.album_id.is_empty() {
                let first = record.artists.first().map_or("", |(_, name)| name.as_str());
                format!("#{}\u{1f}{first}", record.album_title)
            } else {
                format!("tidal:album:{}", record.album_id)
            };
            tally(&mut albums, key, &record.album_title, &artist_names, record);
        }
    }
    report.periods = periods
        .into_iter()
        .map(|(start, totals)| PeriodTotals { start, totals })
        .collect();
    report.top_tracks_by_plays = ranked(&tracks, query.top, false);
    report.top_tracks_by_time = ranked(&tracks, query.top, true);
    report.top_artists_by_plays = ranked(&artists, query.top, false);
    report.top_artists_by_time = ranked(&artists, query.top, true);
    report.top_albums_by_plays = ranked(&albums, query.top, false);
    report.top_albums_by_time = ranked(&albums, query.top, true);
    let days: Vec<Date> = stream_days.into_iter().collect();
    if let Some(today) = local(now_ms, tz).map(|now| now.date()) {
        (report.current_streak_days, report.longest_streak_days) = streaks(&days, today);
    }
    report.active_days = u32::try_from(range_days.len()).unwrap_or(u32::MAX);
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ListenOrigin, is_stream};

    const DAY: i64 = 24 * 60 * 60 * 1000;
    /// 2026-10-12 00:00 UTC, uma segunda-feira.
    const MONDAY: i64 = 1_791_763_200_000;

    fn listen(start_ms: i64, track: &str, listened_s: u64, artist: (&str, &str)) -> Listen {
        Listen {
            id: 0,
            account_id: "1".into(),
            track_id: track.into(),
            title: format!("Song {track}"),
            artists: vec![(artist.0.into(), artist.1.into())],
            album_id: "9".into(),
            album_title: "Album".into(),
            quality: None,
            duration_ms: 200_000,
            listened_ms: listened_s * 1000,
            completed: listened_s >= 200,
            started_ms: start_ms,
            ended_ms: start_ms + (listened_s * 1000) as i64,
            origin: ListenOrigin::Local,
            context: "tidal:album:9".into(),
        }
    }

    #[test]
    fn report_totals_tops_buckets_hours_and_streaks() {
        // O relógio do teste é uma segunda-feira, como no TidalFast.
        let date = jiff::Timestamp::from_millisecond(MONDAY)
            .unwrap()
            .to_zoned_datetime(TimeZone::UTC)
            .date();
        assert_eq!(date.to_string(), "2026-10-12");
        assert_eq!(date.weekday(), jiff::civil::Weekday::Monday);

        let records = vec![
            listen(MONDAY + 9 * 3_600_000, "1", 200, ("10", "A")),
            listen(MONDAY + 9 * 3_600_000 + 300_000, "1", 200, ("10", "A")),
            listen(MONDAY + DAY + 20 * 3_600_000, "2", 20, ("11", "B")),
            listen(MONDAY + DAY + 21 * 3_600_000, "3", 150, ("11", "B")),
            listen(MONDAY - 40 * DAY, "4", 60, ("12", "C")),
        ];
        assert!(!is_stream(20_000, 200_000));
        let now = MONDAY + DAY + 22 * 3_600_000;
        let week = report(
            &records,
            &StatsQuery {
                range: StatsRange::ThisWeek,
                granularity: Granularity::Day,
                top: 10,
            },
            now,
            &TimeZone::UTC,
        );
        assert_eq!(week.from_ms, Some(MONDAY));
        assert_eq!(week.totals.listens, 4);
        assert_eq!(week.totals.streams, 3);
        assert_eq!(week.totals.skips, 2);
        assert_eq!(week.totals.listened_ms, 570_000);
        assert_eq!(week.periods.len(), 2);
        assert_eq!(week.periods[0].start.to_string(), "2026-10-12");
        assert_eq!(week.periods[1].totals.listened_ms, 170_000);
        assert_eq!(week.top_tracks_by_plays[0].uri, "tidal:track:1");
        assert_eq!(week.top_tracks_by_plays[0].plays, 2);
        assert_eq!(week.top_tracks_by_plays[0].subtitle, "A");
        assert_eq!(week.top_artists_by_time[0].uri, "tidal:artist:10");
        assert_eq!(week.top_artists_by_time[1].listened_ms, 170_000);
        assert_eq!(week.top_artists_by_plays[1].plays, 1);
        assert_eq!(week.top_albums_by_plays[0].uri, "tidal:album:9");
        assert_eq!(week.hours[9].streams, 2);
        assert_eq!(week.hours[20].streams, 0);
        assert_eq!(week.hours[20].listens, 1);
        assert_eq!(week.weekdays[0].listens, 2);
        assert_eq!(week.weekdays[1].listens, 2);
        assert_eq!(week.current_streak_days, 2);
        assert_eq!(week.longest_streak_days, 2);
        assert_eq!(week.active_days, 2);

        let all = report(&records, &StatsQuery::default(), now, &TimeZone::UTC);
        assert_eq!(all.totals.listens, 5);
        assert_eq!(all.periods.len(), 2);
        assert_eq!(all.periods[0].start.to_string(), "2026-09-01");
        let weeks = report(
            &records,
            &StatsQuery {
                granularity: Granularity::Week,
                ..StatsQuery::default()
            },
            now,
            &TimeZone::UTC,
        );
        assert_eq!(
            weeks.periods.last().unwrap().start.to_string(),
            "2026-10-12"
        );

        // Sequências: dias seguidos até ontem; um buraco zera a atual.
        let streak = |offsets: &[i64], today: i64| {
            let rows: Vec<Listen> = offsets
                .iter()
                .map(|o| listen(MONDAY + o * DAY + 3_600_000, "1", 60, ("10", "A")))
                .collect();
            let r = report(
                &rows,
                &StatsQuery::default(),
                MONDAY + today * DAY,
                &TimeZone::UTC,
            );
            (r.current_streak_days, r.longest_streak_days)
        };
        assert_eq!(streak(&[0, 1, 2, 5, 6], 7), (2, 3));
        assert_eq!(streak(&[0, 1, 2, 5, 6], 6), (2, 3));
        assert_eq!(streak(&[0, 1, 2, 5, 6], 8), (0, 3));
        assert_eq!(streak(&[], 0), (0, 0));
    }
}
