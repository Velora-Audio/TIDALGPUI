//! A preferência pela GPU dedicada: o ambiente a aplicar antes do init
//! do GPUI e o medidor de quadros que registra a média no log.
//!
//! O `DRI_PRIME=1` (Mesa, no Linux) é lido pelo carregador antes de a
//! janela existir, então ele é definido no `main` antes de o GPUI iniciar
//! — mudar depois não vale. A ordem dentro do wgpu (discreta antes da
//! integrada, com teste de superfície por adaptador) já mora no toolkit;
//! aqui só entra o ambiente e o log.

use std::time::{Duration, Instant};

/// A variável que escolhe a discreta no Mesa (só Linux).
pub const DRI_PRIME_VAR: &str = "DRI_PRIME";

/// O valor que pede a discreta no Mesa.
pub const DRI_PRIME_DISCRETE: &str = "1";

/// A janela da média de quadros registrada no log.
pub const FPS_LOG_INTERVAL: Duration = Duration::from_secs(10);

/// Monta o ajuste de ambiente da preferência pela dedicada a partir das
/// configurações e do ambiente atual, sem tocar no processo (pura, para
/// teste): com a preferência ligada e sem `DRI_PRIME` do usuário, pede a
/// discreta; senão, nada muda (o `DRI_PRIME` do usuário nunca é
/// sobrescrito).
pub fn discrete_gpu_env(
    prefer_discrete: bool,
    current_dri_prime: Option<&str>,
) -> Option<(&'static str, &'static str)> {
    (prefer_discrete && current_dri_prime.is_none()).then_some((DRI_PRIME_VAR, DRI_PRIME_DISCRETE))
}

/// Aplica a preferência no processo, antes do init do GPUI: no Linux,
/// define `DRI_PRIME=1` quando o usuário não definiu; nas demais
/// plataformas, nada há a definir (a ordem do wgpu já prefere a discreta).
/// Devolve se definiu.
pub fn apply_discrete_gpu_env(prefer_discrete: bool) -> bool {
    #[cfg(target_os = "linux")]
    {
        if discrete_gpu_env(
            prefer_discrete,
            std::env::var(DRI_PRIME_VAR).ok().as_deref(),
        )
        .is_some()
        {
            // SAFETY: corre antes de qualquer thread do app existir.
            unsafe { std::env::set_var(DRI_PRIME_VAR, DRI_PRIME_DISCRETE) };
            return true;
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = prefer_discrete;
    }
    false
}

/// O medidor de quadros: conta os quadros e, a cada janela de
/// [`FPS_LOG_INTERVAL`], devolve a média e recomeça.
#[derive(Default)]
pub struct FpsMeter {
    frames: u64,
    window_start: Option<Instant>,
}

impl FpsMeter {
    /// Um medidor zerado.
    pub fn new() -> Self {
        Self::default()
    }

    /// Regista um quadro em `now`: dentro da janela devolve `None`; ao
    /// fechar a janela, devolve a média de quadros por segundo e recomeça.
    pub fn tick(&mut self, now: Instant) -> Option<f64> {
        let start = *self.window_start.get_or_insert(now);
        self.frames += 1;
        if now.duration_since(start) >= FPS_LOG_INTERVAL {
            let average = self.frames as f64 / now.duration_since(start).as_secs_f64();
            self.window_start = Some(now);
            self.frames = 0;
            Some(average)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Com a preferência ligada e sem `DRI_PRIME` do usuário, pede a
    /// discreta antes do init.
    #[test]
    fn gpu_pref_aplica_env_antes_do_init() {
        assert_eq!(
            discrete_gpu_env(true, None),
            Some((DRI_PRIME_VAR, DRI_PRIME_DISCRETE))
        );
    }

    /// O `DRI_PRIME` do usuário nunca é sobrescrito, nem para desligar.
    #[test]
    fn desligar_gpu_dedicada_nao_define_env() {
        assert_eq!(discrete_gpu_env(true, Some("0")), None);
        assert_eq!(discrete_gpu_env(false, None), None);
        assert_eq!(discrete_gpu_env(false, Some("1")), None);
    }

    /// A média sai ao fechar a janela de 10 s e o medidor recomeça.
    #[test]
    fn fps_logger_calcula_media() {
        let mut meter = FpsMeter::new();
        let start = Instant::now();
        for step in 0..100 {
            let ticked = meter.tick(start + Duration::from_millis(step * 100));
            assert_eq!(ticked, None, "dentro da janela não há média");
        }
        let average = meter.tick(start + FPS_LOG_INTERVAL);
        let average = average.expect("a janela de 10 s fecha com média");
        assert!(
            (average - 10.1).abs() < 0.01,
            "101 quadros em 10 s dão 10,1 fps, saiu {average}"
        );
        assert_eq!(
            meter.tick(start + FPS_LOG_INTERVAL),
            None,
            "depois da média o medidor recomeça"
        );
    }
}
