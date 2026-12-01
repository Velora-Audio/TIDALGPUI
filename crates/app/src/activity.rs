//! O My Activity: o que se leu do TIDAL (os meses e os relatórios deles) e
//! os textos que saem do calendário e dos números.
//!
//! O que é lido vale para uma conta num dia (o TIDAL atualiza uma vez por
//! dia). Cada troca abre outra geração, e a resposta pedida antes dela é
//! descartada. A tela ([`crate::shell::pages::activity`]) faz os pedidos.

use std::collections::HashMap;
use std::rc::Rc;

use jiff::civil::Date;
use tidalgpui_model as model;

use crate::messages;

/// O estado de uma leitura.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Load<T> {
    #[default]
    Idle,
    Loading,
    Ready(T),
    Failed(String),
}

impl<T> Load<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            _ => None,
        }
    }

    /// Passa de `Idle` a `Loading`: quem recebe `true` faz o pedido.
    fn ask(&mut self) -> bool {
        let idle = matches!(self, Self::Idle);
        if idle {
            *self = Self::Loading;
        }
        idle
    }

    fn retry(&mut self) {
        if matches!(self, Self::Failed(_)) {
            *self = Self::Idle;
        }
    }
}

pub type Report = Load<Rc<model::ActivityReport>>;

/// O que o TIDAL disse à conta hoje.
#[derive(Debug, Default)]
pub struct ActivityData {
    owner: Option<(String, Date)>,
    era: u64,
    timeline: Load<Vec<model::ActivityMonth>>,
    reports: HashMap<model::ActivityMonth, Report>,
    /// A aba de "Your Top Artists"; `None` é This Month.
    selected: Option<model::ActivityMonth>,
}

impl ActivityData {
    /// A geração em que os pedidos de agora são feitos.
    pub fn era(&self) -> u64 {
        self.era
    }

    /// Esquece o que é de outra conta ou de outro dia.
    pub fn keep_for(&mut self, account: &str, today: Date) {
        let same_account = self.owner.as_ref().is_some_and(|(of, _)| of == account);
        if same_account && self.owner.as_ref().is_some_and(|(_, day)| *day == today) {
            return;
        }
        let selected = self.selected.filter(|_| same_account);
        self.forget();
        self.owner = Some((account.to_string(), today));
        self.selected = selected;
    }

    /// A saída da conta: nada dela fica.
    pub fn forget(&mut self) {
        *self = Self {
            era: self.era.wrapping_add(1),
            ..Self::default()
        };
    }

    pub fn timeline(&self) -> &Load<Vec<model::ActivityMonth>> {
        &self.timeline
    }

    pub fn report(&self, month: model::ActivityMonth) -> &Report {
        const IDLE: &Report = &Load::Idle;
        self.reports.get(&month).unwrap_or(IDLE)
    }

    pub fn selected(&self) -> Option<model::ActivityMonth> {
        self.selected
    }

    /// Mostra `month` em "Your Top Artists"; só um mês passado, o resto é
    /// This Month.
    pub fn select(&mut self, month: Option<model::ActivityMonth>, today: Date) {
        self.selected = month.filter(|month| *month < month_of(today));
    }

    /// Os meses passados com relatório, do mais novo ao mais velho.
    pub fn past_months(&self, today: Date) -> Vec<model::ActivityMonth> {
        let current = month_of(today);
        self.timeline
            .ready()
            .into_iter()
            .flatten()
            .copied()
            .filter(|month| *month < current)
            .collect()
    }

    pub fn ask_timeline(&mut self) -> bool {
        self.timeline.ask()
    }

    pub fn ask_report(&mut self, month: model::ActivityMonth) -> bool {
        self.reports.entry(month).or_default().ask()
    }

    pub fn receive_timeline(
        &mut self,
        era: u64,
        result: Result<Vec<model::ActivityMonth>, String>,
    ) {
        if era != self.era {
            return;
        }
        match result {
            Ok(months) => self.timeline = Load::Ready(months),
            // A cópia que veio num relatório vale mais que a falha.
            Err(_) if self.timeline.ready().is_some() => {}
            Err(notice) => self.timeline = Load::Failed(notice),
        }
    }

    pub fn receive_report(
        &mut self,
        era: u64,
        month: model::ActivityMonth,
        result: Result<model::ActivityReport, String>,
    ) {
        if era != self.era {
            return;
        }
        let loaded = match result {
            Ok(report) => {
                // Sem a linha do tempo, a que o relatório traz serve.
                if !report.timeline.is_empty() && self.timeline.ready().is_none() {
                    self.timeline = Load::Ready(report.timeline.clone());
                }
                Load::Ready(Rc::new(report))
            }
            Err(notice) => Load::Failed(notice),
        };
        self.reports.insert(month, loaded);
    }

    /// O que falhou volta a ser pedido.
    pub fn retry(&mut self) {
        self.timeline.retry();
        self.reports.values_mut().for_each(Load::retry);
    }
}

pub fn month_of(date: Date) -> model::ActivityMonth {
    model::ActivityMonth {
        year: i32::from(date.year()),
        month: u32::from(date.month().unsigned_abs()),
    }
}

/// Os dias que faltam depois de hoje e quanto do mês passou, de 0 a 1.
pub fn month_progress(today: Date) -> (u32, f32) {
    let days = u32::from(today.days_in_month().unsigned_abs()).max(1);
    let day = u32::from(today.day().unsigned_abs()).min(days);
    (days - day, day as f32 / days as f32)
}

pub fn month_name(month: u32) -> &'static str {
    const NAMES: [messages::Message; 12] = [
        messages::MONTH_JANUARY,
        messages::MONTH_FEBRUARY,
        messages::MONTH_MARCH,
        messages::MONTH_APRIL,
        messages::MONTH_MAY,
        messages::MONTH_JUNE,
        messages::MONTH_JULY,
        messages::MONTH_AUGUST,
        messages::MONTH_SEPTEMBER,
        messages::MONTH_OCTOBER,
        messages::MONTH_NOVEMBER,
        messages::MONTH_DECEMBER,
    ];
    NAMES[(month.clamp(1, 12) - 1) as usize].text()
}

/// A aba de um mês passado: "September ’26" (em pt-BR, "Setembro
/// ’26": a 1.ª letra vai maiúscula, sem mexer na chave usada no "{day}
/// de {month}").
pub fn tab_label(month: model::ActivityMonth) -> String {
    let year = format!("{:02}", month.year.rem_euclid(100));
    let label =
        messages::ACTIVITY_TAB.fill(&[("month", &month_name(month.month)), ("year", &year)]);
    let mut chars = label.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => label,
    }
}

pub fn streams(count: u64) -> String {
    messages::STREAMS.fill(count, &[])
}

/// A frase sob os líderes do mês que corre.
pub fn current_sentence(artists: &[model::ActivityArtist]) -> String {
    match artists {
        [first, second, ..] => messages::ACTIVITY_CURRENT_TWO.fill(&[
            ("first", &first.name),
            ("second", &second.name),
            ("first_streams", &streams(first.streams)),
            ("second_streams", &streams(second.streams)),
        ]),
        [only] => messages::ACTIVITY_CURRENT_ONE
            .fill(&[("artist", &only.name), ("streams", &streams(only.streams))]),
        [] => messages::ACTIVITY_NO_STREAMS.text().into(),
    }
}

/// A frase do líder de um mês que fechou.
pub fn past_sentence(artist: &model::ActivityArtist, month: model::ActivityMonth) -> String {
    messages::ACTIVITY_PAST.fill(&[
        ("artist", &artist.name),
        ("month", &month_name(month.month)),
        ("streams", &streams(artist.streams)),
    ])
}

/// "12 h 5 min".
pub fn listening_time(listened_ms: u64) -> String {
    let minutes = listened_ms / 60_000;
    messages::ACTIVITY_LOCAL_TIME.fill(&[("hours", &(minutes / 60)), ("minutes", &(minutes % 60))])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> Date {
        text.parse().expect("data")
    }

    fn month(year: i32, month: u32) -> model::ActivityMonth {
        model::ActivityMonth { year, month }
    }

    #[test]
    fn answers_asked_before_the_account_or_day_changed_are_dropped() {
        let today = day("2026-10-14");
        let mut data = ActivityData::default();
        data.keep_for("1", today);
        assert!(data.ask_timeline());
        assert!(!data.ask_timeline(), "um pedido só enquanto não responde");
        assert!(data.ask_report(month(2026, 10)));
        let old = data.era();

        data.keep_for("2", today);
        assert!(data.ask_timeline());
        data.receive_timeline(old, Ok(vec![month(2026, 9)]));
        data.receive_report(old, month(2026, 10), Err("tarde".into()));
        assert_eq!(*data.timeline(), Load::Loading);
        assert_eq!(*data.report(month(2026, 10)), Load::Idle);

        let yesterday = data.era();
        data.keep_for("2", day("2026-10-15"));
        data.receive_timeline(yesterday, Ok(vec![month(2026, 9)]));
        assert_eq!(*data.timeline(), Load::Idle);
    }

    #[test]
    fn tabs_select_past_months_and_retry_asks_again() {
        let today = day("2026-10-14");
        let mut data = ActivityData::default();
        data.keep_for("1", today);
        data.select(Some(month(2026, 11)), today);
        assert_eq!(data.selected(), None, "This Month");
        data.select(Some(month(2026, 5)), today);
        assert_eq!(data.selected(), Some(month(2026, 5)));

        data.ask_timeline();
        data.receive_timeline(data.era(), Err("404".into()));
        assert!(data.ask_report(month(2026, 5)));
        let report = model::ActivityReport {
            timeline: vec![month(2026, 10), month(2026, 5)],
            ..Default::default()
        };
        data.receive_report(data.era(), month(2026, 5), Ok(report));
        assert_eq!(data.past_months(today), [month(2026, 5)], "a do relatório");

        data.ask_report(month(2026, 10));
        data.receive_report(data.era(), month(2026, 10), Err("x".into()));
        data.retry();
        assert!(data.ask_report(month(2026, 10)));
        assert!(!data.ask_report(month(2026, 5)), "o que veio fica");
    }

    #[test]
    fn days_left_follow_the_calendar() {
        assert_eq!(month_progress(day("2026-10-14")).0, 17);
        let (left, progress) = month_progress(day("2026-02-28"));
        assert_eq!(left, 0);
        assert!((progress - 1.0).abs() < f32::EPSILON);
    }

    /// A aba do mês capitaliza a 1.ª letra (em pt-BR, "setembro" vira
    /// "Setembro ’26"; em inglês segue "September ’26").
    #[test]
    fn activity_month_tab_is_capitalized() {
        let before = crate::i18n::current();
        crate::i18n::set_current(crate::i18n::Locale::PortugueseBrazil);
        let label = tab_label(month(2026, 9));
        assert!(
            label.starts_with('S'),
            "a aba de setembro começa maiúscula: {label}"
        );
        assert!(label.contains("26"), "o ano segue na aba: {label}");
        crate::i18n::set_current(crate::i18n::Locale::English);
        assert_eq!(tab_label(month(2026, 9)), "September ’26");
        crate::i18n::set_current(before);
    }
}
